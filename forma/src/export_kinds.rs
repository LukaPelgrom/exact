//! The DTCG export's kinds besides colour (LLP 1121 D14, stage 6 G): each
//! token's value per context as DTCG 2025.10 writes its type, what the
//! export loses kept in `$extensions.exact`, and the way back from an
//! incoming value to the text a design writes.
//!
//! - a length: `dimension`, px or `rem`; an `em`, a text style or the
//!   hairline as px at the default root size (16), marked `lossy` with its
//!   source;
//! - a number: `number`;
//! - a family: `fontFamily`, its members without their quotes;
//! - a type: `typography`, every property written: what the token leaves
//!   unsaid (the style's weight, its leading, the family) as the default the
//!   web column draws, named in `unsaid`;
//! - a shadow: `shadow`, a text shadow marked so; a length over a base name
//!   as a length's, the shadow's source `lossy`;
//! - a duration: `duration` in ms;
//! - an easing: `cubicBezier`; a keyword as its curve, a `steps()`, a
//!   `linear()` or a spring as `linear`'s, marked `lossy`.

use crate::{Length, Value, Vocab};
use serde_json::{json, Map, Value as Json};

/// A token's incoming name, value and its source tuple.
type Incoming = (String, Json, Json);

/// The root size the export writes a relative length at, CSS's `medium`.
pub(crate) const ROOT_PX: f64 = 16.0;

/// A value as the export writes it in a context: its `$type`, its `$value`,
/// and what `$extensions.exact` keeps of it.
pub(crate) struct Written {
    pub ty: &'static str,
    pub value: Json,
    pub exact: Map<String, Json>,
}

fn dimension(px: f64, unit: &str) -> Json {
    json!({ "value": px, "unit": unit })
}

/// A named length's px at the default root size, by the vocabulary.
fn named_px(name: &str, vocab: &Vocab) -> Option<f64> {
    vocab
        .sizes
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .and_then(|(_, px)| px.parse().ok())
}

/// A length as a DTCG dimension, and the source it loses, if any.
fn length(l: &Length, vocab: &Vocab) -> (Json, Option<String>) {
    match l {
        Length::Px(n) => (dimension(*n, "px"), None),
        Length::Rem(n) => (dimension(*n, "rem"), None),
        Length::Em(n) => (dimension(n * ROOT_PX, "px"), Some(l.css())),
        Length::Named(name) => (
            dimension(named_px(name, vocab).unwrap_or(1.0), "px"),
            Some(name.clone()),
        ),
        // Over base names (stage 12 B2): folded with each base's px, as a
        // bare one is.
        Length::Base(r) => (
            dimension(r.fold(&|n| named_px(n, vocab)).unwrap_or(1.0), "px"),
            Some(r.css()),
        ),
    }
}

/// A shadow list as DTCG's `shadow` (one object, or several).
fn shadows(s: &crate::Shadows, dark: bool, vocab: &Vocab) -> Option<Json> {
    let mut list = Vec::new();
    for one in &s.list {
        let color = match &one.color {
            Some(c) => crate::export::colour_side(c, dark, vocab)?,
            // `currentcolor`: black, marked by the token's `currentcolor`.
            None => json!({ "colorSpace": "srgb", "components": [0, 0, 0], "hex": "#000000" }),
        };
        // A length over base names (stage 12 B3) folded with each base's
        // px, as a length token's is.
        let at = |i: usize| {
            one.lengths
                .get(i)
                .map_or(Some(0.0), |l| l.px(&|n| named_px(n, vocab)))
                .unwrap_or(1.0)
        };
        let mut obj = Map::new();
        obj.insert("color".into(), color);
        obj.insert("offsetX".into(), dimension(at(0), "px"));
        obj.insert("offsetY".into(), dimension(at(1), "px"));
        obj.insert("blur".into(), dimension(at(2), "px"));
        obj.insert("spread".into(), dimension(at(3), "px"));
        if one.inset {
            obj.insert("inset".into(), json!(true));
        }
        list.push(Json::Object(obj));
    }
    Some(match list.len() {
        1 => list.remove(0),
        _ => Json::Array(list),
    })
}

pub(crate) const LINEAR: [f64; 4] = [0.0, 0.0, 1.0, 1.0];

/// The curve an easing keyword is, CSS's.
fn keyword_curve(e: &str) -> Option<[f64; 4]> {
    Some(match e {
        "linear" => LINEAR,
        "ease" => [0.25, 0.1, 0.25, 1.0],
        "ease-in" => [0.42, 0.0, 1.0, 1.0],
        "ease-out" => [0.0, 0.0, 0.58, 1.0],
        "ease-in-out" => [0.42, 0.0, 0.58, 1.0],
        _ => return None,
    })
}

/// Forma keeps the original spelling of CSS function names.
pub(crate) fn bezier_call(e: &str) -> Option<(&str, &str)> {
    let (name, rest) = e.trim().split_once('(')?;
    let inner = rest.strip_suffix(')')?;
    name.eq_ignore_ascii_case("cubic-bezier")
        .then_some((name, inner))
}

pub(crate) fn bezier(e: &str) -> Option<[f64; 4]> {
    let (_, inner) = bezier_call(e)?;
    let mut parts = inner.split(',');
    let mut next = || exact_num::css_f64(parts.next()?.trim());
    let points = [next()?, next()?, next()?, next()?];
    parts.next().is_none().then_some(points)
}

/// `members` as one string or a list, as DTCG's `fontFamily` takes them.
fn family_json(stack: &str) -> Json {
    let (mut first, mut rest, mut start, mut quote): (
        Option<String>,
        Vec<Json>,
        usize,
        Option<char>,
    ) = (None, Vec::new(), 0, None);
    let mut push = |seg: &str| {
        let s = seg.trim().trim_matches(['"', '\'']).to_string();
        if let Some(prev) = first.take() {
            rest.push(Json::String(prev));
            rest.push(Json::String(s));
        } else if rest.is_empty() {
            first = Some(s);
        } else {
            rest.push(Json::String(s));
        }
    };
    for (i, c) in stack.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, ',') => {
                push(&stack[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    push(&stack[start..]);
    match first {
        Some(one) => Json::String(one),
        None => Json::Array(rest),
    }
}

/// A value of a kind besides colour as the export writes it in a context
/// on side `dark`; `None` for a colour, or one with no side the export
/// reads (a shadow's role with no fallback).
pub(crate) fn written(v: &Value, dark: bool, vocab: &Vocab) -> Option<Written> {
    let mut exact = Map::new();
    let (ty, value) = match v {
        Value::Color(_) | Value::Inherited(_) => return None,
        Value::Length(l) => {
            let (value, lost) = length(l, vocab);
            if let Some(source) = lost {
                exact.insert("lossy".into(), json!(source));
            }
            ("dimension", value)
        }
        Value::Number(n) => ("number", json!(n)),
        Value::Family(f) => ("fontFamily", family_json(f)),
        Value::Type(t) => {
            let mut unsaid = Vec::new();
            let (size, lost) = length(&t.size, vocab);
            if let Some(source) = lost {
                exact.insert("lossy".into(), json!(source));
            }
            let weight = t.weight.unwrap_or_else(|| {
                unsaid.push("fontWeight");
                400
            });
            let line = match t.leading.as_deref() {
                Some(l) => match exact_num::parse_f64(l) {
                    Ok(n) => json!(n),
                    // A length or `normal`: no number DTCG's `lineHeight`
                    // takes; its source kept.
                    Err(_) => {
                        exact.insert("leading".into(), json!(l));
                        json!(1.2)
                    }
                },
                None => {
                    unsaid.push("lineHeight");
                    json!(1.2)
                }
            };
            let family = match &t.family {
                Some(f) => family_json(f),
                None => {
                    unsaid.push("fontFamily");
                    json!("system-ui")
                }
            };
            if t.style.is_some() {
                exact.insert("fontStyle".into(), json!(t.style));
            }
            if !unsaid.is_empty() {
                exact.insert("unsaid".into(), json!(unsaid));
            }
            (
                "typography",
                json!({
                    "fontFamily": family,
                    "fontSize": size,
                    "fontWeight": weight,
                    "letterSpacing": dimension(0.0, "px"),
                    "lineHeight": line,
                }),
            )
        }
        Value::Shadow(s) => {
            if s.text {
                exact.insert("kind".into(), json!("text-shadow"));
            }
            if s.list.iter().any(|one| one.color.is_none()) {
                exact.insert("currentcolor".into(), json!(true));
            }
            if s.list.is_empty() {
                exact.insert("lossy".into(), json!("none"));
            }
            // Over base names: its source, as a length's (stage 12 B3).
            if s.list.iter().any(|one| {
                one.lengths
                    .iter()
                    .any(|l| matches!(l, crate::ShadowLength::Base(_)))
            }) {
                exact.insert("lossy".into(), json!(s.css()));
            }
            ("shadow", shadows(s, dark, vocab)?)
        }
        Value::Duration(ms) => ("duration", json!({ "value": ms, "unit": "ms" })),
        Value::Easing(e) => {
            let curve = keyword_curve(e).or_else(|| bezier(e)).unwrap_or_else(|| {
                exact.insert("lossy".into(), json!(e));
                LINEAR
            });
            ("cubicBezier", json!(curve))
        }
    };
    Some(Written { ty, value, exact })
}

/// A number as a design writes it.
fn num(n: f64) -> String {
    crate::measure::num(n)
}

/// A DTCG dimension as a design writes a length.
fn read_dimension(v: &Json) -> Option<String> {
    let value = v["value"].as_f64()?;
    let unit = match v["unit"].as_str()? {
        "px" => "px",
        "rem" => "rem",
        _ => return None,
    };
    let mut s = num(value);
    s.push_str(unit);
    Some(s)
}

fn push_member_text(out: &mut String, m: &str) {
    let bare = !m.is_empty()
        && m.split_whitespace().all(|w| {
            w.chars()
                .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
                && !w.starts_with(|c: char| c.is_ascii_digit())
        });
    if bare {
        out.push_str(m);
    } else {
        out.push('"');
        out.push_str(m);
        out.push('"');
    }
}

fn read_family(v: &Json) -> Option<String> {
    let bad = |m: &str| m.chars().any(|c| c == '"' || c == '\\' || c.is_control());
    match v {
        Json::String(s) => {
            if bad(s) {
                return None;
            }
            let mut out = String::with_capacity(s.len() + 2);
            push_member_text(&mut out, s);
            Some(out)
        }
        Json::Array(a) => {
            let mut out = String::with_capacity(a.len() * 16);
            for (i, item) in a.iter().enumerate() {
                let m = item.as_str()?;
                if bad(m) {
                    return None;
                }
                if i > 0 {
                    out.push_str(", ");
                }
                push_member_text(&mut out, m);
            }
            Some(out)
        }
        _ => None,
    }
}

fn as_list(value: &Json) -> &[Json] {
    match value {
        Json::Array(items) => items,
        one => std::slice::from_ref(one),
    }
}

/// Forma exports these dimensions as zero because the token cannot store them.
fn check_placeholder(ty: &str, value: &Json, exact: &Json) -> Result<(), String> {
    let (field, token) = match ty {
        "typography" => ("letterSpacing", "type token"),
        "shadow" if exact["kind"] == "text-shadow" => ("spread", "text shadow"),
        _ => return Ok(()),
    };
    let unheld = |part: &Json| part["value"].as_f64() != Some(0.0);
    if as_list(value)
        .iter()
        .filter_map(|v| v.get(field))
        .any(unheld)
    {
        return Err(format!(
            "A {token} cannot store `{field}`. Set it to 0px and import again."
        ));
    }
    Ok(())
}

/// Read a DTCG value as Forma source. The baseline and its extensions
/// restore details the export lost, such as an unchanged text style.
fn read(ty: &str, v: &Json, base: &Json, exact: &Json) -> Option<String> {
    match ty {
        "dimension" => read_dimension(v),
        "number" => Some(num(v.as_f64()?)),
        "fontFamily" => read_family(v),
        "duration" => {
            let value = v["value"].as_f64()?;
            let ms = match v["unit"].as_str()? {
                "ms" => value,
                "s" => value * 1000.0,
                _ => return None,
            };
            let mut s = num(ms);
            s.push_str("ms");
            Some(s)
        }
        "cubicBezier" => {
            let [a, b, c, d] = v.as_array()?.as_slice() else {
                return None;
            };
            Some(format!(
                "cubic-bezier({}, {}, {}, {})",
                num(a.as_f64()?),
                num(b.as_f64()?),
                num(c.as_f64()?),
                num(d.as_f64()?)
            ))
        }
        "typography" => {
            let unsaid_arr = exact["unsaid"].as_array();
            // Unsaid in the export, unless the file moved it: then it is said.
            let said = |p: &str| {
                !unsaid_arr.is_some_and(|a| a.iter().any(|x| x.as_str() == Some(p)))
                    || !alike(&v[p], &base[p])
            };
            let mut out = String::with_capacity(48);
            if let Some(style) = exact["fontStyle"].as_str() {
                out.push_str(style);
            }
            if said("fontWeight") {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(&num(v["fontWeight"].as_f64()?));
            }
            if !out.is_empty() {
                out.push(' ');
            }
            // A source the export lost (a text style, a leading in a unit)
            // where the file did not move its placeholder; its own value
            // where it did.
            match exact["lossy"].as_str() {
                Some(source) if alike(&v["fontSize"], &base["fontSize"]) => out.push_str(source),
                _ => out.push_str(&read_dimension(&v["fontSize"])?),
            }
            if said("lineHeight") {
                out.push('/');
                match exact["leading"].as_str() {
                    Some(source) if alike(&v["lineHeight"], &base["lineHeight"]) => {
                        out.push_str(source)
                    }
                    _ => out.push_str(&num(v["lineHeight"].as_f64()?)),
                }
            }
            if said("fontFamily") {
                out.push(' ');
                out.push_str(&read_family(&v["fontFamily"])?);
            }
            Some(out)
        }
        "shadow" => {
            let text = exact["kind"] == "text-shadow";
            let bases = as_list(base);
            let items = as_list(v);
            let mut out = String::with_capacity(items.len() * 36);
            for (i, s) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                let px = |k: &str| s[k]["value"].as_f64().filter(|_| s[k]["unit"] == "px");
                if s["inset"] == true {
                    out.push_str("inset ");
                }
                let lengths = [px("offsetX")?, px("offsetY")?, px("blur")?, px("spread")?];
                let keep = if text { 3 } else { 4 };
                for (j, &n) in lengths[..keep].iter().enumerate() {
                    if j > 0 {
                        out.push(' ');
                    }
                    out.push_str(&num(n));
                    out.push_str("px");
                }
                // `currentcolor` stays, unless the file gave the shadow a colour.
                let current = exact["currentcolor"] == true
                    && bases
                        .get(i)
                        .is_some_and(|b| alike(&b["color"], &s["color"]));
                if !current {
                    out.push(' ');
                    out.push_str(&crate::import::dtcg::colour(&s["color"])?);
                }
            }
            Some(out)
        }
        _ => None,
    }
}

/// A tuple: every axis and its value.
type Modes = Vec<(String, String)>;

/// What re-importing a token of a kind besides colour proposes: each
/// changed tuple's incoming value as the design writes it (one value in
/// light and dark: a length has no scheme), on the line that wins there
/// when every tuple it wins in moved to that value, else on a `when`
/// naming the tuple's axes (none under scheme=dark, which only a colour
/// varies by). Checked by applying and folding: every tuple must export as
/// the file has it. A refusal names the context and why.
#[allow(clippy::too_many_arguments)]
pub(crate) fn reimport_ops(
    decl: &crate::Token,
    written: &str,
    tuples: &[(Modes, [String; 2])],
    under: &[&str],
    changed: &dyn Fn(&str) -> bool,
    incoming: &dyn Fn(&str) -> Option<Incoming>,
    baseline: &dyn Fn(&str) -> (Json, Json),
    branch: &dyn Fn(&Modes) -> Option<usize>,
    taken: Option<(&crate::Folding, bool, &crate::Folding, usize)>,
    vocab: &Vocab,
) -> Result<Vec<crate::Op>, (String, String)> {
    let kind = |s: &str| {
        (
            s.to_string(),
            format!(
                "a value this importer reads no {} from",
                decl.kind.as_deref().unwrap_or("token")
            ),
        )
    };
    // Each tuple's wanted text, or none where it did not change.
    let mut wants: Vec<(usize, String)> = Vec::new();
    for (i, (_, sides)) in tuples.iter().enumerate() {
        if !changed(&sides[0]) && !changed(&sides[1]) {
            continue;
        }
        let (Some((ty, light, theirs)), Some((_, dark, _))) =
            (incoming(&sides[0]), incoming(&sides[1]))
        else {
            return Err(kind(&sides[0]));
        };
        // What the export kept beside the value: the file's where a tool
        // kept `$extensions` (a style deleted there is gone), else the
        // baseline's.
        let (base, kept) = baseline(&sides[0]);
        let exact = if theirs.is_object() { theirs } else { kept };
        // Check each side before combining them so the report names the edited context.
        for (side, value) in sides.iter().zip([&light, &dark]) {
            check_placeholder(&ty, value, &exact).map_err(|why| (side.clone(), why))?;
        }
        let text = if alike(&light, &dark) {
            read(&ty, &light, &base, &exact)
        } else if ty == "shadow" {
            // A shadow's colour may differ by scheme: one value, its colours
            // `light-dark()` pairs.
            shadow_sides(&light, &dark, &exact)
        } else {
            return Err((
                sides[1].clone(),
                "a token of this kind has one value in light and dark".into(),
            ));
        };
        let text = text.ok_or_else(|| kind(&sides[0]))?;
        wants.push((i, text));
    }
    let want = |i: usize| wants.iter().find(|(j, _)| *j == i).map(|(_, t)| t);
    let mut ops: Vec<crate::Op> = Vec::new();
    let mut set = |when: Modes, value: String| {
        if !ops
            .iter()
            .any(|op| matches!(op, crate::Op::SetToken { when: w, .. } if *w == when))
        {
            ops.push(crate::Op::SetToken {
                name: written.to_string(),
                when,
                value,
                at: None,
                comment: None,
            });
        }
    };
    let mut lines: Vec<(Option<usize>, Vec<usize>)> = Vec::new();
    for (i, (modes, _)) in tuples.iter().enumerate() {
        let b = branch(modes);
        match lines.iter_mut().find(|(x, _)| *x == b) {
            Some((_, all)) => all.push(i),
            None => lines.push((b, vec![i])),
        }
    }
    for (b, members) in &lines {
        let moved: Vec<&String> = members.iter().filter_map(|&i| want(i)).collect();
        if moved.is_empty() {
            continue;
        }
        if moved.len() == members.len() && moved.iter().all(|t| *t == moved[0]) {
            set(
                b.map_or(Vec::new(), |w| decl.whens[w].conds.clone()),
                moved[0].clone(),
            );
            continue;
        }
        for &i in members {
            if let Some(text) = want(i) {
                let when: Modes = tuples[i]
                    .0
                    .iter()
                    .filter(|(a, _)| !under.contains(&a.as_str()))
                    .cloned()
                    .collect();
                set(when, text.clone());
            }
        }
    }
    // As the design takes them: every changed tuple reads back as the file
    // has it (by its text, so `0.2s` is `200ms`); one the file left alone
    // keeps what the design has now. Already the design's: nothing to do.
    let refused = |m: String| (String::new(), m);
    // Planned only, or read from the whole proposal's folding (the batch's,
    // which a refusal never reaches: `export_batch` reports it), whether its
    // lines came out as they were, the design as it is, and the token's place
    // in both (an edit adds and removes no token).
    let Some((folding, unchanged, before, index)) = taken else {
        return Ok(ops);
    };
    let checked = folding
        .tokens
        .get(index)
        .ok_or_else(|| refused("the token is not in the design any more".into()))?;
    if unchanged {
        return Ok(Vec::new());
    }
    // A tuple the file left alone keeps the design's value: a line the
    // edit needs that reaches it too (an axis under scheme=dark, which a
    // `when` of this kind cannot name) is no edit this design takes.
    let was = |pins: &[(&str, &str)]| {
        let t = before.tokens.get(index)?;
        t.values.get(before.tuple(pins)?).map(Value::css)
    };
    let mut pins: Vec<(&str, &str)> = Vec::new();
    for (i, (modes, sides)) in tuples.iter().enumerate() {
        pins.clear();
        pins.extend(modes.iter().map(|(a, v)| (a.as_str(), v.as_str())));
        let Some(value) = folding.tuple(&pins).and_then(|t| checked.values.get(t)) else {
            continue;
        };
        let target = match want(i) {
            Some(want) => canonical(want, value, vocab),
            None => match was(&pins) {
                Some(css) => css,
                None => continue,
            },
        };
        if value.css() != target {
            return Err((
                sides[0].clone(),
                "no lines this design takes give every context its value (a token of this kind varies by no axis under scheme=dark)".into(),
            ));
        }
    }
    Ok(ops)
}

/// Two DTCG values alike: numbers by their value (`6` is `6.0`), the rest
/// exactly.
pub(crate) fn alike(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Number(x), Json::Number(y)) => x.as_f64() == y.as_f64(),
        (Json::Array(x), Json::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| alike(p, q))
        }
        (Json::Object(x), Json::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| alike(v, w)))
        }
        _ => a == b,
    }
}

/// Text `want` folded as `like`'s kind, as the design would hold it (`0.2s`
/// is `200ms`); `want` itself where it does not fold alone (it names a
/// token, which the design's fold resolves).
fn canonical(want: &str, like: &Value, vocab: &Vocab) -> String {
    let src = format!("forma w\n\ntheme\n  w: {} = {want}\n", like.kind().name());
    crate::check(&src, vocab)
        .ok()
        .and_then(|f| {
            f.tokens
                .first()
                .and_then(|t| t.values.first())
                .map(Value::css)
        })
        .unwrap_or_else(|| want.to_string())
}

/// A shadow whose light and dark sides differ only in their colours, as
/// one value with each colour a `light-dark()` pair; `None` otherwise.
fn shadow_sides(light: &Json, dark: &Json, exact: &Json) -> Option<String> {
    let (l, d) = (as_list(light), as_list(dark));
    if l.len() != d.len() || exact["currentcolor"] == true {
        return None;
    }
    let text = exact["kind"] == "text-shadow";
    let mut out = String::with_capacity(l.len() * 48);
    for (i, (a, b)) in l.iter().zip(d).enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        if a["inset"] != b["inset"] {
            return None;
        }
        if a["inset"] == true {
            out.push_str("inset ");
        }
        let keys: &[&str] = if text {
            &["offsetX", "offsetY", "blur"]
        } else {
            &["offsetX", "offsetY", "blur", "spread"]
        };
        for (j, k) in keys.iter().enumerate() {
            if !alike(&a[*k], &b[*k]) || a[*k]["unit"] != "px" {
                return None;
            }
            if j > 0 {
                out.push(' ');
            }
            out.push_str(&num(a[*k]["value"].as_f64()?));
            out.push_str("px");
        }
        let cl = crate::import::dtcg::colour(&a["color"])?;
        let cd = crate::import::dtcg::colour(&b["color"])?;
        out.push(' ');
        if cl == cd {
            out.push_str(&cl);
        } else {
            out.push_str("light-dark(");
            out.push_str(&cl);
            out.push_str(", ");
            out.push_str(&cd);
            out.push(')');
        }
    }
    Some(out)
}
