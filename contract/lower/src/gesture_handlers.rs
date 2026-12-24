//! An element's gesture handlers, checked against each other and against its `gesture` declaration.

use super::*;

impl Lowerer<'_> {
    pub(super) fn check_gesture_handlers(
        &mut self,
        expanded: &[Attr],
        span: &Span,
        handlers: &[(EventKind, exact_plan::ActionsId, Vec<Code>)],
    ) {
        // @ref LLP 1057.003 C6 — a transform drag needs both halves:
        // the page's geometry and the release. A handle with one is
        // never admitted by any host, so it would sit inert, unsaid.
        // @ref LLP 1215.003 D1 — `gesture="photo-transform(...)"` supplies
        // transform geometry directly, so `transformrelease` pairs with it alone.
        let parsed_gesture = expanded.iter().find(|a| a.name == "gesture").and_then(|a| {
            if let contract_syntax::Expr::Str(spec, _) = &a.value {
                exact_motion::gesture::parse_gesture_dsl(spec).ok()
            } else {
                None
            }
        });
        let has_photo_transform = parsed_gesture.as_ref().is_some_and(|dsl| {
            dsl.clauses.iter().any(|c| {
                matches!(
                    c,
                    exact_motion::gesture::GestureClause::Program(
                        exact_motion::gesture::GestureProgram::TransformPair(_)
                    )
                )
            })
        });
        let has = |k: EventKind| handlers.iter().any(|(kind, ..)| *kind == k);
        let (geometry, release) = (
            has(EventKind::Transformgeometry),
            has(EventKind::Transformrelease),
        );
        if geometry != release && !(release && !geometry && has_photo_transform) {
            let (present, missing) = if geometry {
                ("transformgeometry", "transformrelease")
            } else {
                ("transformrelease", "transformgeometry")
            };
            let span = expanded
                .iter()
                .find(|a| a.name == present)
                .map_or(*span, |a| a.span);
            self.errors.extend(
                err::<()>(
                    "lower-transform-drag-handlers",
                    format!("`{present}` without `{missing}`: a transform drag needs both (the page's geometry and the release), or it never starts; add `{missing}=`"),
                    span,
                )
                .err(),
            );
        }
        // @ref LLP 1215.003 D1 — validate literal `gesture="..."` against commit handlers.
        if let Some(dsl) = &parsed_gesture {
            use exact_motion::gesture::{
                CommitDirection, GestureClause, GestureProgram, GestureSpec, ReleaseRule,
            };
            use exact_motion::Property;
            let (mut sw_r, mut sw_l, mut det_t, mut det_h, mut xform) =
                (false, false, false, false, false);
            let (mut dbl, mut lp, mut pan_rec) = (false, false, false);
            for c in &dsl.clauses {
                match c {
                    GestureClause::Program(GestureProgram::Single(p)) => {
                        match (&p.release, p.property) {
                            (
                                ReleaseRule::CommitThreshold {
                                    direction: CommitDirection::Positive,
                                    ..
                                },
                                Property::Translate,
                            ) => sw_r = true,
                            (
                                ReleaseRule::CommitThreshold {
                                    direction: CommitDirection::Negative,
                                    ..
                                },
                                Property::Translate,
                            ) => sw_l = true,
                            (
                                ReleaseRule::CommitThreshold {
                                    direction: CommitDirection::Either,
                                    ..
                                },
                                Property::Translate,
                            ) => {
                                sw_r = true;
                                sw_l = true;
                            }
                            (ReleaseRule::SnapDetents { .. }, Property::Translate) => det_t = true,
                            (
                                ReleaseRule::SnapDetents { .. } | ReleaseRule::ReturnToRest,
                                Property::Height,
                            ) => det_h = true,
                            _ => {}
                        }
                    }
                    GestureClause::Program(GestureProgram::TransformPair(_)) => xform = true,
                    GestureClause::Recognizer { spec, .. } => match spec {
                        GestureSpec::Tap { required_taps, .. } if *required_taps >= 2 => dbl = true,
                        GestureSpec::LongPress { .. } => lp = true,
                        GestureSpec::Pan { .. } => pan_rec = true,
                        _ => {}
                    },
                }
            }
            let check_pair = |present: bool,
                              supported: bool,
                              attr: &str,
                              expect: &str,
                              errs: &mut Vec<_>| {
                if present && !supported {
                    let s = expanded
                        .iter()
                        .find(|a| a.name == attr)
                        .map_or(*span, |a| a.span);
                    errs.extend(
                        err::<()>(
                            "lower-gesture-handler",
                            format!("`{attr}` does not match this element's `gesture` declaration (requires `{expect}`)"),
                            s,
                        )
                        .err(),
                    );
                }
            };
            check_pair(
                has(EventKind::Swiperight),
                sw_r,
                "swiperight",
                "swipe(right|both, ...)",
                &mut self.errors,
            );
            check_pair(
                has(EventKind::Swipeleft),
                sw_l,
                "swipeleft",
                "swipe(left|both, ...)",
                &mut self.errors,
            );
            check_pair(
                has(EventKind::Detentrelease),
                det_t,
                "detentrelease",
                "detents(translate, ...)",
                &mut self.errors,
            );
            check_pair(
                has(EventKind::Heightrelease),
                det_h,
                "heightrelease",
                "detents(height, ...) or height-drag(...)",
                &mut self.errors,
            );
            check_pair(
                release && !geometry,
                xform,
                "transformrelease",
                "photo-transform(...)",
                &mut self.errors,
            );
            check_pair(
                has(EventKind::Dblclick),
                dbl,
                "dblclick",
                "tap(taps=2)",
                &mut self.errors,
            );
            check_pair(
                has(EventKind::Longpress),
                lp,
                "longpress",
                "long-press(...)",
                &mut self.errors,
            );
            check_pair(
                has(EventKind::Panrelease) && !has(EventKind::Pan),
                pan_rec,
                "panrelease",
                "pan(...)",
                &mut self.errors,
            );
            if has(EventKind::Pan) && det_t {
                let s = expanded
                    .iter()
                    .find(|a| a.name == "pan")
                    .map_or(*span, |a| a.span);
                self.errors.extend(
                    err::<()>(
                        "lower-gesture-handler",
                        "`pan` cannot be combined with `gesture=\"detents(...)\"` on the same element; use `detentrelease=` instead",
                        s,
                    )
                    .err(),
                );
            }
        }
    }
}
