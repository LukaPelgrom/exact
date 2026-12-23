//! Payload-bearing `enum` declarations, opaque `Id<T[, carrier]>` types,
//! `parseId<T[, carrier]>(v)` ingress expressions, and the cases of a `match`
//! (LLP 1196 D2).

use super::*;

impl Parser<'_> {
    /// `Id<Entity>`, `Id<Entity, string>`, or `Id<Entity, number>`.
    pub(super) fn id_type(&mut self, span: Span) -> R<TypeExpr> {
        let (entity, carrier) = self.id_type_args()?;
        Ok(TypeExpr::Id(entity, carrier, span))
    }

    /// `parseId<Entity[, string|number]>(expr)`.
    pub(super) fn parse_id_expr(&mut self, span: Span) -> R<Expr> {
        let (entity, carrier) = self.id_type_args()?;
        self.expect_punct("(")?;
        let expr = self.expr()?;
        let below = self.last;
        self.expect_punct(")")?;
        self.built(below, span)?;
        Ok(Expr::ParseId {
            entity,
            carrier,
            expr: Box::new(expr),
            span,
        })
    }

    /// `<Entity>` or `<Entity, string|number>`.
    fn id_type_args(&mut self) -> R<(String, IdCarrier)> {
        self.expect_punct("<")?;
        let (entity, _) = self.ident()?;
        let carrier = if self.eat_punct(",") {
            let (word, at) = self.ident()?;
            match word.as_str() {
                "string" => IdCarrier::String,
                "number" => IdCarrier::Number,
                _ => {
                    return Err(SyntaxError {
                        id: "syntax-id-carrier",
                        message: format!(
                            "`Id` carrier must be `string` or `number`, found `{word}`"
                        ),
                        span: at,
                    });
                }
            }
        } else {
            IdCarrier::String
        };
        self.expect_punct(">")?;
        Ok((entity, carrier))
    }

    /// One case of an indented `match`: `[case] pattern`, and where it starts.
    pub(super) fn match_case(&mut self, owner: Span) -> R<(MatchPattern, Span)> {
        let span = self.peek().span;
        if self.at_ident("case") {
            self.next();
        }
        Ok((self.parse_match_pattern(span, owner)?, span))
    }

    /// Parse a single multi-arm match pattern after `case` has been consumed:
    /// `_`, `some(x)`, `none`, `"a" | "b"`, or `[Enum.]Variant[(a, b)]`. `owner` is the
    /// `match`, which holds the place of the name `some(x)` binds.
    fn parse_match_pattern(&mut self, arm_span: Span, owner: Span) -> R<MatchPattern> {
        if self.at_ident("_") {
            self.next();
            return Ok(MatchPattern::Wildcard);
        }
        if matches!(self.peek_kind(), TokenKind::Str(_)) {
            let mut lits = Vec::new();
            loop {
                let tok = self.next();
                let TokenKind::Str(s) = tok.kind else {
                    return self.err(
                        "syntax-enum-match",
                        format!(
                            "expected a string literal pattern, found {}",
                            describe(&tok.kind)
                        ),
                    );
                };
                if lits.contains(&s) {
                    return duplicate("match pattern", &s, tok.span, arm_span);
                }
                lits.push(s);
                if !self.eat_punct("|") {
                    break;
                }
            }
            return Ok(MatchPattern::StrLits(lits));
        }
        if self.at_ident("some") {
            self.next();
            self.expect_punct("(")?;
            let var = self.named_ident(owner)?;
            self.expect_punct(")")?;
            return Ok(option_pattern("some", vec![var]));
        }
        if self.at_ident("none") {
            self.next();
            return Ok(option_pattern("none", Vec::new()));
        }
        if !matches!(self.peek_kind(), TokenKind::Ident(word) if !names::is_reserved(word)) {
            return self.err(
                "syntax-expected",
                expected_case(&describe(self.peek_kind())),
            );
        }
        let (first, first_span) = self.ident()?;
        let (qualifier, variant) = if self.eat_punct(".") {
            let (v, _) = self.ident()?;
            (Some(first), v)
        } else {
            (None, first)
        };
        if !variant.starts_with(|c: char| c.is_ascii_uppercase()) {
            return Err(SyntaxError {
                id: "syntax-enum-match",
                message: expected_case(&format!("`{variant}`")),
                span: first_span,
            });
        }
        let mut bindings = Vec::new();
        if self.eat_punct("(") {
            while !self.at_punct(")") {
                let (bname, bspan) = self.ident()?;
                if bname != "_" && bindings.iter().any(|existing: &String| existing == &bname) {
                    return duplicate("match binding", &bname, bspan, arm_span);
                }
                bindings.push(bname);
                if !self.eat_punct(",") {
                    break;
                }
            }
            self.expect_punct(")")?;
        }
        Ok(MatchPattern::Variant {
            qualifier,
            variant,
            bindings,
        })
    }

    fn braced_match_pattern(&mut self, owner: Span) -> R<(MatchPattern, Span)> {
        if self.at_ident("else") {
            let span = self.next().span;
            self.retired.push(SyntaxError {
                id: "syntax-match-default",
                message: "write `case _ =>` for the default match arm".into(),
                span,
            });
            self.edits
                .push(crate::migrate::Edit::new(span, span, "case _"));
            return Ok((MatchPattern::Wildcard, span));
        }
        let span = self.expect_word("case")?;
        Ok((self.parse_match_pattern(span, owner)?, span))
    }

    /// Parse `{ case <pattern> => expr, … }` after `{` has been consumed.
    pub(super) fn braced_match_expr(
        &mut self,
        subject: Expr,
        mut below: usize,
        span: Span,
    ) -> R<Expr> {
        let mut arms = Vec::new();
        loop {
            while matches!(
                self.peek_kind(),
                TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent
            ) {
                self.next();
            }
            if self.eat_punct("}") {
                break;
            }
            if self.at_slashdash() {
                let sm = self.mark();
                self.next();
                let _ = self.discarding(|p| {
                    p.braced_match_pattern(span)?;
                    p.expect_punct("=>")?;
                    p.skip_newlines();
                    let _ = p.expr()?;
                    p.skip_newlines();
                    p.eat_punct(",");
                    Ok(())
                })?;
                self.finish(sm, crate::cst::SyntaxKind::SlashdashItem);
                continue;
            }
            let (pattern, arm_span) = self.braced_match_pattern(span)?;
            self.expect_punct("=>")?;
            self.skip_newlines();
            let body = self.expr()?;
            below = below.max(self.last);
            arms.push((pattern, body, arm_span));
            self.skip_newlines();
            let comma = self.eat_punct(",");
            while matches!(
                self.peek_kind(),
                TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent
            ) {
                self.next();
            }
            if !comma
                && !self.at_punct("}")
                && !self.at_ident("case")
                && !self.at_ident("else")
                && !self.at_slashdash()
            {
                return self.err(
                    "syntax-expected",
                    format!(
                        "expected `,` or `}}` after a `match` case, found {}",
                        describe(self.peek_kind())
                    ),
                );
            }
        }
        self.built(below, span)?;
        Self::match_value(subject, arms, span)
    }

    /// Tell an option's cases from the others. An option's two come in any order, and `_`
    /// stands for the one not written. `without_none` is the body where `none` may be left out.
    pub(super) fn match_cases<T>(
        written: Vec<Case<T>>,
        without_none: Option<T>,
        span: Span,
    ) -> R<Cases<T>> {
        let refuse = |id, message: String, span| Err(SyntaxError { id, message, span });
        if written.is_empty() {
            return refuse(
                "syntax-enum-match",
                "`match` must have at least one case".into(),
                span,
            );
        }
        let of_option =
            |(pattern, ..): &Case<T>| matches!(pattern.variant_name(), Some("some" | "none"));
        if !written.iter().any(of_option) {
            return Ok(Cases::Listed(written));
        }
        let (mut some, mut none, mut rest) = (None, None, false);
        for (pattern, body, at) in written {
            if rest {
                return refuse(
                    "type-match-unreachable",
                    "match arm is unreachable after wildcard `_`".into(),
                    at,
                );
            }
            match pattern {
                MatchPattern::Variant {
                    variant,
                    mut bindings,
                    ..
                } if variant == "some" => {
                    if let Some((first, _)) = some {
                        return duplicate("match arm", "some", at, first);
                    }
                    let var = bindings.pop().expect("some(x) binds one name");
                    some = Some((at, (var, body)));
                }
                MatchPattern::Variant { variant, .. } if variant == "none" => {
                    if let Some((first, _)) = none {
                        return duplicate("match arm", "none", at, first);
                    }
                    none = Some((at, body));
                }
                MatchPattern::Wildcard => {
                    rest = true;
                    if some.is_none() {
                        // Keep this name out of source scope and distinct from
                        // OPT_BINDER so a following `?.` reads the whole match.
                        some = Some((at, ("@_".into(), body)));
                    } else if none.is_none() {
                        none = Some((at, body));
                    } else {
                        return refuse(
                            "type-match-unreachable",
                            "`some(x)` and `none` are every case of an option, so `_` never runs"
                                .into(),
                            at,
                        );
                    }
                }
                other => {
                    return refuse(
                        "syntax-expected",
                        format!("this `match` reads an option, whose cases are `some(x)`, `none` and `_`, found `{other}`"),
                        at,
                    );
                }
            }
        }
        let missing = |case| SyntaxError {
            id: "contract-match-arms",
            message: format!("`match` on an option needs `case {case}`, or `case _` for the rest"),
            span,
        };
        let (_, some) = some.ok_or_else(|| missing("some(x)"))?;
        let none = none
            .map(|(_, body)| body)
            .or(without_none)
            .ok_or_else(|| missing("none"))?;
        Ok(Cases::Option(some, none))
    }

    /// Build the same expression for braced and indented cases.
    pub(super) fn match_value(subject: Expr, written: Vec<Case<Expr>>, span: Span) -> R<Expr> {
        let subject = Box::new(subject);
        Ok(match Self::match_cases(written, None, span)? {
            Cases::Option((var, some), none) => Expr::Match {
                subject,
                var,
                some: Box::new(some),
                none: Box::new(none),
                span,
            },
            Cases::Listed(cases) => Expr::EnumMatch {
                subject,
                outcome: None,
                arms: cases
                    .into_iter()
                    .map(|(pattern, body, span)| EnumMatchArm {
                        pattern,
                        body,
                        span,
                    })
                    .collect(),
                span,
            },
        })
    }
}

fn option_pattern(variant: &str, bindings: Vec<String>) -> MatchPattern {
    MatchPattern::Variant {
        qualifier: None,
        variant: variant.into(),
        bindings,
    }
}

fn expected_case(found: &str) -> String {
    format!(
        "expected a `match` case, found {found}: write `some(x)` or `none` for an option, a name for an enum or a resource, a quoted string, or `_`; compare any other value with `==`"
    )
}

/// One case as written: its pattern, its body and where it starts.
pub(super) type Case<T> = (MatchPattern, T, Span);

/// The cases of one `match`.
pub(super) enum Cases<T> {
    /// `some(x)` and its body, then `none`'s.
    Option((String, T), T),
    /// An enum's, a string's or a resource's cases, as written.
    Listed(Vec<Case<T>>),
}
