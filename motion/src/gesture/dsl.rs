//! Declarative `gesture="..."` DSL parser and compile-time validator (`LLP 1215.002` D1).
//!
//! Parses concise gesture declarations authored in Contract views and validates
//! every program bound, detent order, scroll policy, and combinator DAG before
//! any host sees the plan (`P13`).

use crate::gesture::arena::GestureArena;
use crate::gesture::program::{CommitDirection, GestureProgram};
use crate::gesture::types::{
    EdgeYield, GestureError, GestureId, GestureSpec, PanAxes, Relation, ScrollPolicy, SequenceMode,
};
use crate::gesture::{SLOP, SWIPE_EDGE, SWIPE_KNEE, SWIPE_RESISTANCE};
use crate::property::Property;
use std::f64::consts::FRAC_PI_4;

/// A validated gesture clause parsed from a `gesture="..."` attribute.
#[derive(Debug, Clone, PartialEq)]
pub enum GestureClause {
    /// A full main-thread [`GestureProgram`] (with its scroll policy).
    Program(GestureProgram),
    /// A standalone recognizer spec + scroll policy.
    Recognizer {
        /// Recognizer specification.
        spec: GestureSpec,
        /// Scroll-view arbitration policy.
        scroll: ScrollPolicy,
    },
}

/// A combinator edge between clause indices (`0`-based) inside a parsed [`GestureDsl`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DslRelation {
    /// Both clauses may recognize concurrently.
    Simultaneous(usize, usize),
    /// `winner` preempts `loser`.
    Exclusive {
        /// Winning clause index.
        winner: usize,
        /// Losing clause index.
        loser: usize,
    },
    /// `second` unlocks after `first`.
    Sequence {
        /// First clause index.
        first: usize,
        /// Second clause index.
        second: usize,
        /// Handoff mode.
        mode: SequenceMode,
    },
    /// `waiter` waits until `dependency` fails.
    RequireFailure {
        /// Waiting clause index.
        waiter: usize,
        /// Dependency clause index.
        dependency: usize,
    },
}

/// Validated output of [`parse_gesture_dsl`].
#[derive(Debug, Clone, PartialEq)]
pub struct GestureDsl {
    /// Ordered gesture clauses (programs and/or standalone recognizers).
    pub clauses: Vec<GestureClause>,
    /// Validated combinator relations referencing `clauses` by 0-based index.
    pub relations: Vec<DslRelation>,
}

/// Parses and validates a declarative `gesture="..."` string (`LLP 1215.002` D1).
///
/// Clauses are separated by `;` (or top-level commas outside parentheses).
/// Supported clause forms:
/// - `swipe(right|left|both [, knee=64] [, resistance=0.2] [, commit=200] [, scroll=...])`
/// - `detents(translate|height, d0, d1, ... [, resistance=0.2] [, scroll=...])`
/// - `height-drag(min=100, max=500, detents=120 300 480 [, scroll=...])`
/// - `photo-transform([min-scale=1] [, max-scale=4] [, cx=0] [, cy=0] [, scroll=...])`
/// - `tap([taps=1] [, slop=4] [, max-duration=0.35] [, scroll=...])`
/// - `long-press([duration=0.4] [, slop=10] [, scroll=...])`
/// - `pan([x|y|any] [, slop=4] [, pointers=1..2] [, scroll=...])`
/// - `pinch([min-delta=0.05] [, scroll=...])`
/// - `rotate([min-deg=5] [, scroll=...])`
/// - Combinators: `simultaneous(i, j)`, `exclusive(i, j)`, `sequence(i, j [, gap=0.25])`,
///   `require-failure(i, j)`.
pub fn parse_gesture_dsl<'a>(input: &'a str) -> Result<GestureDsl, GestureError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(GestureError::InvalidSpec(
            "gesture declaration must not be empty",
        ));
    }
    let mut clauses = Vec::new();
    let mut relations = Vec::new();
    let mut args: Vec<&'a str> = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    let mut parse_item = |raw: &'a str| -> Result<(), GestureError> {
        let item = raw.trim();
        if item.is_empty() {
            return Err(GestureError::InvalidSpec(
                "empty clause in gesture declaration",
            ));
        }
        let name = split_call_into(item, &mut args)?;
        match name {
            "swipe" => clauses.push(GestureClause::Program(parse_swipe(&args)?)),
            "detents" => clauses.push(GestureClause::Program(parse_detents(&args)?)),
            "height-drag" => clauses.push(GestureClause::Program(parse_height_drag(&args)?)),
            "photo-transform" => {
                clauses.push(GestureClause::Program(parse_photo_transform(&args)?))
            }
            "tap" => clauses.push(parse_tap(&args)?),
            "long-press" => clauses.push(parse_long_press(&args)?),
            "pan" => clauses.push(parse_pan(&args)?),
            "pinch" => clauses.push(parse_pinch(&args)?),
            "rotate" => clauses.push(parse_rotate(&args)?),
            "simultaneous" => relations.push(parse_rel_pair(&args, |a, b| {
                DslRelation::Simultaneous(a, b)
            })?),
            "exclusive" => relations.push(parse_rel_pair(&args, |winner, loser| {
                DslRelation::Exclusive { winner, loser }
            })?),
            "sequence" => relations.push(parse_sequence(&args)?),
            "require-failure" => relations.push(parse_rel_pair(&args, |waiter, dependency| {
                DslRelation::RequireFailure { waiter, dependency }
            })?),
            _ => {
                return Err(GestureError::InvalidSpec(
                    "unknown gesture clause (expected swipe, detents, height-drag, photo-transform, tap, long-press, pan, pinch, rotate, or combinator)",
                ));
            }
        }
        Ok(())
    };
    for (idx, ch) in trimmed.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return Err(GestureError::InvalidSpec(
                        "unmatched ')' in gesture declaration",
                    ));
                }
            }
            ';' | ',' if depth == 0 => {
                parse_item(&trimmed[start..idx])?;
                start = idx + 1;
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err(GestureError::InvalidSpec(
            "unclosed '(' in gesture declaration",
        ));
    }
    parse_item(&trimmed[start..])?;

    if clauses.is_empty() {
        return Err(GestureError::InvalidSpec(
            "gesture declaration must contain at least one recognizer or program",
        ));
    }
    if clauses.len() > crate::gesture::types::MAX_RECOGNIZERS {
        return Err(GestureError::RecognizerLimitExceeded);
    }

    if relations.is_empty() {
        for clause in &clauses {
            match clause {
                GestureClause::Program(prog) => prog.validate()?,
                GestureClause::Recognizer { spec, .. } => spec.validate()?,
            }
        }
        return Ok(GestureDsl { clauses, relations });
    }

    // Dry-run validate every program and build a temporary GestureArena to enforce
    // all spec limits, scroll policies, and DAG cycle/depth invariants fail-closed!
    let mut arena = GestureArena::new();
    let mut clause_gids: Vec<GestureId> = Vec::with_capacity(clauses.len());
    for clause in &clauses {
        match clause {
            GestureClause::Program(prog) => {
                prog.validate()?;
                let gid = match prog {
                    GestureProgram::Single(s) => arena.register(
                        1,
                        GestureSpec::pan(match s.channel {
                            crate::gesture::program::InputChannel::PanX => PanAxes::Horizontal,
                            crate::gesture::program::InputChannel::PanY => PanAxes::Vertical,
                            _ => PanAxes::Any,
                        }),
                        s.scroll,
                    )?,
                    GestureProgram::TransformPair(t) => {
                        arena.register(1, GestureSpec::pinch(), t.scroll)?
                    }
                };
                clause_gids.push(gid);
            }
            GestureClause::Recognizer { spec, scroll } => {
                let gid = arena.register(1, spec.clone(), *scroll)?;
                clause_gids.push(gid);
            }
        }
    }
    add_relations(&mut arena, &relations, &clause_gids)?;
    Ok(GestureDsl { clauses, relations })
}

pub(super) fn add_relations(
    arena: &mut GestureArena,
    relations: &[DslRelation],
    clause_gids: &[GestureId],
) -> Result<(), GestureError> {
    for rel in relations {
        let lookup = |idx: usize| -> Result<GestureId, GestureError> {
            clause_gids
                .get(idx)
                .copied()
                .ok_or(GestureError::InvalidSpec(
                    "combinator clause index out of bounds",
                ))
        };
        let arena_rel = match *rel {
            DslRelation::Simultaneous(a, b) => Relation::Simultaneous(lookup(a)?, lookup(b)?),
            DslRelation::Exclusive { winner, loser } => Relation::Exclusive {
                winner: lookup(winner)?,
                loser: lookup(loser)?,
            },
            DslRelation::Sequence {
                first,
                second,
                mode,
            } => Relation::Sequence {
                first: lookup(first)?,
                second: lookup(second)?,
                mode,
            },
            DslRelation::RequireFailure { waiter, dependency } => Relation::RequireFailure {
                waiter: lookup(waiter)?,
                dependency: lookup(dependency)?,
            },
        };
        arena.add_relation(arena_rel)?;
    }

    Ok(())
}

fn split_call_into<'a>(item: &'a str, args: &mut Vec<&'a str>) -> Result<&'a str, GestureError> {
    args.clear();
    if let Some(open) = item.find('(') {
        if !item.ends_with(')') {
            return Err(GestureError::InvalidSpec(
                "gesture clause arguments must end with ')'",
            ));
        }
        let name = item[..open].trim();
        let inner = item[open + 1..item.len() - 1].trim();
        if !inner.is_empty() {
            args.extend(inner.split(',').map(str::trim));
        }
        Ok(name)
    } else {
        Ok(item.trim())
    }
}

fn parse_f64(raw: &str) -> Result<f64, GestureError> {
    let v = raw
        .parse::<f64>()
        .map_err(|_| GestureError::InvalidSpec("expected finite numeric parameter"))?;
    if !v.is_finite() {
        return Err(GestureError::InvalidSpec(
            "numeric parameter must be finite",
        ));
    }
    Ok(v)
}

fn parse_usize(raw: &str) -> Result<usize, GestureError> {
    raw.parse::<usize>()
        .map_err(|_| GestureError::InvalidSpec("expected non-negative integer index"))
}

fn parse_scroll(raw: &str) -> Result<ScrollPolicy, GestureError> {
    match raw {
        "yield" => Ok(ScrollPolicy::YieldToScroll),
        "block" => Ok(ScrollPolicy::BlockScroll),
        "simultaneous" => Ok(ScrollPolicy::SimultaneousWithScroll),
        "directional" => Ok(ScrollPolicy::DirectionalLock),
        "handoff" => Ok(ScrollPolicy::HandoffScroll),
        _ => Err(GestureError::InvalidSpec(
            "scroll policy must be yield, block, simultaneous, directional, or handoff",
        )),
    }
}

fn for_each_kv(
    args: &[&str],
    expect: &'static str,
    mut f: impl FnMut(&str, &str) -> Result<(), GestureError>,
) -> Result<(), GestureError> {
    for &arg in args {
        let Some((k, v)) = arg.split_once('=') else {
            return Err(GestureError::InvalidSpec(expect));
        };
        f(k.trim(), v.trim())?;
    }
    Ok(())
}

fn with_scroll(mut prog: GestureProgram, scroll: ScrollPolicy) -> GestureProgram {
    match &mut prog {
        GestureProgram::Single(s) => s.scroll = scroll,
        GestureProgram::TransformPair(t) => t.scroll = scroll,
    }
    prog
}

fn parse_swipe(args: &[&str]) -> Result<GestureProgram, GestureError> {
    let mut dir = CommitDirection::Positive;
    let mut knee = SWIPE_KNEE;
    let mut resistance = SWIPE_RESISTANCE;
    let mut committed_target = None;
    let mut scroll = ScrollPolicy::DirectionalLock;

    for (idx, &arg) in args.iter().enumerate() {
        if let Some((k, v)) = arg.split_once('=') {
            match k.trim() {
                "knee" => knee = parse_f64(v.trim())?,
                "resistance" => resistance = parse_f64(v.trim())?,
                "commit" => committed_target = Some(parse_f64(v.trim())?),
                "scroll" => scroll = parse_scroll(v.trim())?,
                _ => return Err(GestureError::InvalidSpec("unknown swipe parameter")),
            }
        } else if idx == 0 {
            dir = match arg {
                "right" | "positive" => CommitDirection::Positive,
                "left" | "negative" => CommitDirection::Negative,
                "both" | "either" => CommitDirection::Either,
                _ => {
                    return Err(GestureError::InvalidSpec(
                        "swipe direction must be right, left, or both",
                    ))
                }
            };
        } else {
            return Err(GestureError::InvalidSpec(
                "unexpected positional argument in swipe()",
            ));
        }
    }
    Ok(with_scroll(
        GestureProgram::swipe(0, dir, knee, resistance, committed_target),
        scroll,
    ))
}

fn parse_detents(args: &[&str]) -> Result<GestureProgram, GestureError> {
    if args.is_empty() {
        return Err(GestureError::InvalidSpec(
            "detents() requires property and at least one detent",
        ));
    }
    let mut prop = Property::Translate;
    let mut detents = Vec::new();
    let mut resistance = SWIPE_RESISTANCE;
    let mut scroll = ScrollPolicy::DirectionalLock;
    let mut start_idx = 0usize;
    match args.first().copied() {
        Some("translate") => start_idx = 1,
        Some("height") => {
            prop = Property::Height;
            start_idx = 1;
        }
        _ => {}
    }
    for &arg in &args[start_idx..] {
        if let Some((k, v)) = arg.split_once('=') {
            match k.trim() {
                "resistance" => resistance = parse_f64(v.trim())?,
                "scroll" => scroll = parse_scroll(v.trim())?,
                _ => return Err(GestureError::InvalidSpec("unknown detents parameter")),
            }
        } else {
            detents.push(parse_f64(arg)?);
        }
    }
    Ok(with_scroll(
        GestureProgram::sheet_detents(0, prop, detents, resistance),
        scroll,
    ))
}

fn parse_height_drag(args: &[&str]) -> Result<GestureProgram, GestureError> {
    let (mut min_h, mut max_h, mut detents, mut scroll) =
        (0.0, 600.0, Vec::new(), ScrollPolicy::BlockScroll);
    for_each_kv(args, "height-drag() expects key=value arguments", |k, v| {
        match k {
            "min" => min_h = parse_f64(v)?,
            "max" => max_h = parse_f64(v)?,
            "detents" => {
                for tok in v.split_whitespace() {
                    detents.push(parse_f64(tok)?);
                }
            }
            "scroll" => scroll = parse_scroll(v)?,
            _ => return Err(GestureError::InvalidSpec("unknown height-drag parameter")),
        }
        Ok(())
    })?;
    Ok(with_scroll(
        GestureProgram::height_drag(0, min_h, max_h, detents),
        scroll,
    ))
}

fn parse_photo_transform(args: &[&str]) -> Result<GestureProgram, GestureError> {
    let (mut min_scale, mut max_scale, mut cx, mut cy, mut scroll) =
        (1.0, 4.0, 0.0, 0.0, ScrollPolicy::BlockScroll);
    for_each_kv(
        args,
        "photo-transform() expects key=value arguments",
        |k, v| {
            match k {
                "min-scale" => min_scale = parse_f64(v)?,
                "max-scale" => max_scale = parse_f64(v)?,
                "cx" => cx = parse_f64(v)?,
                "cy" => cy = parse_f64(v)?,
                "scroll" => scroll = parse_scroll(v)?,
                _ => {
                    return Err(GestureError::InvalidSpec(
                        "unknown photo-transform parameter",
                    ))
                }
            }
            Ok(())
        },
    )?;
    Ok(with_scroll(
        GestureProgram::photo_transform(0, [cx, cy], min_scale, max_scale),
        scroll,
    ))
}

fn parse_tap(args: &[&str]) -> Result<GestureClause, GestureError> {
    let (mut required_taps, mut max_slop, mut max_duration_s, mut max_tap_gap_s, mut scroll) =
        (1u8, SLOP, 0.35, 0.30, ScrollPolicy::DirectionalLock);
    for_each_kv(args, "tap() expects key=value arguments", |k, v| {
        match k {
            "taps" => {
                required_taps = v
                    .parse::<u8>()
                    .map_err(|_| GestureError::InvalidSpec("taps must be an integer 1..=5"))?;
            }
            "slop" => max_slop = parse_f64(v)?,
            "max-duration" => max_duration_s = parse_f64(v)?,
            "gap" => max_tap_gap_s = parse_f64(v)?,
            "scroll" => scroll = parse_scroll(v)?,
            _ => return Err(GestureError::InvalidSpec("unknown tap parameter")),
        }
        Ok(())
    })?;
    Ok(GestureClause::Recognizer {
        spec: GestureSpec::Tap {
            max_slop,
            max_duration_s,
            required_taps,
            max_tap_gap_s,
            max_tap_distance: 40.0,
        },
        scroll,
    })
}

fn parse_long_press(args: &[&str]) -> Result<GestureClause, GestureError> {
    let (mut min_duration_s, mut max_slop, mut scroll) = (0.40, 10.0, ScrollPolicy::BlockScroll);
    for_each_kv(args, "long-press() expects key=value arguments", |k, v| {
        match k {
            "duration" => min_duration_s = parse_f64(v)?,
            "slop" => max_slop = parse_f64(v)?,
            "scroll" => scroll = parse_scroll(v)?,
            _ => return Err(GestureError::InvalidSpec("unknown long-press parameter")),
        }
        Ok(())
    })?;
    Ok(GestureClause::Recognizer {
        spec: GestureSpec::LongPress {
            min_duration_s,
            max_slop,
        },
        scroll,
    })
}

fn parse_pan(args: &[&str]) -> Result<GestureClause, GestureError> {
    let mut axes = PanAxes::Any;
    let mut min_distance = SLOP;
    let mut min_pointers = 1u8;
    let mut max_pointers = 1u8;
    let mut scroll = ScrollPolicy::DirectionalLock;
    for (idx, &arg) in args.iter().enumerate() {
        if let Some((k, v)) = arg.split_once('=') {
            match k.trim() {
                "slop" => min_distance = parse_f64(v.trim())?,
                "pointers" => {
                    if let Some((a, b)) = v.trim().split_once("..") {
                        min_pointers = a
                            .parse::<u8>()
                            .map_err(|_| GestureError::InvalidSpec("invalid min pointers"))?;
                        max_pointers = b
                            .parse::<u8>()
                            .map_err(|_| GestureError::InvalidSpec("invalid max pointers"))?;
                    } else {
                        let p = v
                            .trim()
                            .parse::<u8>()
                            .map_err(|_| GestureError::InvalidSpec("invalid pointer count"))?;
                        min_pointers = p;
                        max_pointers = p;
                    }
                }
                "scroll" => scroll = parse_scroll(v.trim())?,
                _ => return Err(GestureError::InvalidSpec("unknown pan parameter")),
            }
        } else if idx == 0 {
            axes = match arg {
                "x" | "horizontal" => PanAxes::Horizontal,
                "y" | "vertical" => PanAxes::Vertical,
                "any" => PanAxes::Any,
                _ => return Err(GestureError::InvalidSpec("pan axis must be x, y, or any")),
            };
        } else {
            return Err(GestureError::InvalidSpec(
                "unexpected positional argument in pan()",
            ));
        }
    }
    let edge_yield = if axes == PanAxes::Horizontal {
        EdgeYield::Leading { inset: SWIPE_EDGE }
    } else {
        EdgeYield::None
    };
    Ok(GestureClause::Recognizer {
        spec: GestureSpec::Pan {
            axes,
            min_distance,
            min_pointers,
            max_pointers,
            lock_angle_rad: FRAC_PI_4,
            edge_yield,
        },
        scroll,
    })
}

fn parse_pinch(args: &[&str]) -> Result<GestureClause, GestureError> {
    let (mut min_scale_delta, mut scroll) = (0.05, ScrollPolicy::BlockScroll);
    for_each_kv(args, "pinch() expects key=value arguments", |k, v| {
        match k {
            "min-delta" => min_scale_delta = parse_f64(v)?,
            "scroll" => scroll = parse_scroll(v)?,
            _ => return Err(GestureError::InvalidSpec("unknown pinch parameter")),
        }
        Ok(())
    })?;
    Ok(GestureClause::Recognizer {
        spec: GestureSpec::Pinch { min_scale_delta },
        scroll,
    })
}

fn parse_rotate(args: &[&str]) -> Result<GestureClause, GestureError> {
    let (mut min_angle_rad, mut scroll) = (5.0_f64.to_radians(), ScrollPolicy::BlockScroll);
    for_each_kv(args, "rotate() expects key=value arguments", |k, v| {
        match k {
            "min-deg" => min_angle_rad = parse_f64(v)?.to_radians(),
            "scroll" => scroll = parse_scroll(v)?,
            _ => return Err(GestureError::InvalidSpec("unknown rotate parameter")),
        }
        Ok(())
    })?;
    Ok(GestureClause::Recognizer {
        spec: GestureSpec::Rotate { min_angle_rad },
        scroll,
    })
}

fn parse_rel_pair(
    args: &[&str],
    build: impl FnOnce(usize, usize) -> DslRelation,
) -> Result<DslRelation, GestureError> {
    if args.len() != 2 {
        return Err(GestureError::InvalidSpec(
            "combinator requires exactly 2 clause indices",
        ));
    }
    Ok(build(parse_usize(args[0])?, parse_usize(args[1])?))
}

fn parse_sequence(args: &[&str]) -> Result<DslRelation, GestureError> {
    if args.len() < 2 || args.len() > 3 {
        return Err(GestureError::InvalidSpec(
            "sequence() requires 2 clause indices and optional gap=<seconds>",
        ));
    }
    let first = parse_usize(args[0])?;
    let second = parse_usize(args[1])?;
    let mode = if let Some(&opt) = args.get(2) {
        let Some((k, v)) = opt.split_once('=') else {
            return Err(GestureError::InvalidSpec(
                "sequence() 3rd argument must be gap=<seconds>",
            ));
        };
        if k.trim() != "gap" {
            return Err(GestureError::InvalidSpec(
                "sequence() 3rd argument must be gap=<seconds>",
            ));
        }
        SequenceMode::OnFirstEnded {
            max_gap_s: parse_f64(v.trim())?,
        }
    } else {
        SequenceMode::OnFirstBegan
    };
    Ok(DslRelation::Sequence {
        first,
        second,
        mode,
    })
}
