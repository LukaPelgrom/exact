//! The view arms live in separate frames from the recursive dispatcher.

use super::enums::{Case, Cases};
use super::*;

type IfBranch = (Span, Expr, Vec<Node>);

struct ElementHead {
    positional: Vec<Expr>,
    attrs: Vec<Attr>,
    paren_touching: bool,
    indented: bool,
}

impl Parser<'_> {
    #[inline(never)]
    pub(super) fn record_extent(&mut self, span: Span) {
        self.names
            .extents
            .insert(span, self.last_content_span.unwrap_or(span));
    }

    pub(super) fn view_block(&mut self) -> R<Vec<Node>> {
        if matches!(self.peek_kind(), TokenKind::Indent) {
            self.bump();
            self.view_rest()
        } else {
            Ok(Vec::new())
        }
    }

    pub(super) fn view_rest(&mut self) -> R<Vec<Node>> {
        let mut out = Vec::new();
        // Push into the destination directly to keep a large Node result off
        // each recursive frame.
        while self.block_more() {
            if self.at_slashdash() {
                self.skip_slashdash_node(false)?;
                continue;
            }
            if self.at_ident("let") && matches!(self.peek2(), TokenKind::Ident(_)) {
                self.view_rest_let(&mut out)?;
                break;
            }
            self.node(&mut out)?;
        }
        Ok(out)
    }

    fn required_view(&mut self, span: Span, construct: &str) -> R<Vec<Node>> {
        let body = self.view_block()?;
        if body.is_empty() {
            return Err(SyntaxError {
                id: "syntax-empty-block",
                message: format!("`{construct}` needs a non-empty indented body"),
                span,
            });
        }
        Ok(body)
    }

    #[inline(never)]
    pub(super) fn node_children(&mut self, span: Span, out: &mut Vec<Node>) -> R<()> {
        self.bump();
        self.newline()?;
        self.record_extent(span);
        out.push(Node::Children { span });
        Ok(())
    }

    /// `if cond:` / `elif cond:` / `else:` (`LLP 1248` D1).
    #[inline(never)]
    pub(super) fn node_if(&mut self, mut span: Span, out: &mut Vec<Node>) -> R<()> {
        let mut earlier = Vec::new();
        loop {
            let cond = self.node_if_head()?;
            let then = self.required_view(span, "if")?;
            if !self.at_ident("elif") {
                let otherwise = if self.at_ident("else") {
                    self.node_if_else(span)?
                } else {
                    Vec::new()
                };
                self.finish_node_if(earlier, (span, cond, then), otherwise, out);
                return Ok(());
            }
            earlier.push((span, cond, then));
            self.enter_view_site()?;
            span = self.peek().span;
        }
    }

    // Keep Node construction off the stack while parsing nested bodies.
    #[inline(never)]
    fn finish_node_if(
        &mut self,
        mut earlier: Vec<IfBranch>,
        mut branch: IfBranch,
        mut otherwise: Vec<Node>,
        out: &mut Vec<Node>,
    ) {
        loop {
            let (span, cond, then) = branch;
            self.record_extent(span);
            let node = Node::When {
                tag: 0,
                cond,
                then,
                otherwise,
                span,
            };
            let Some(previous) = earlier.pop() else {
                out.push(node);
                return;
            };
            otherwise = vec![node];
            branch = previous;
        }
    }

    #[inline(never)]
    fn node_if_head(&mut self) -> R<Expr> {
        self.bump();
        let cond = self.expr()?;
        if self.at_punct("{") {
            return self.err(
                "syntax-legacy-brace-block",
                "braced `if ... { ... }` was retired in Contract Slate v1 (LLP 1248): write `if cond:` with an indented body",
            );
        }
        self.eat_block_colon_newline()?;
        Ok(cond)
    }

    #[inline(never)]
    fn node_if_else(&mut self, span: Span) -> R<Vec<Node>> {
        let else_span = self.bump();
        if self.at_ident("if") {
            return self.err(
                "syntax-legacy-else-if",
                "`else if` was retired in Contract Slate v1 (LLP 1248): write `elif <cond>:`",
            );
        }
        if self.at_ident("when") {
            let mut otherwise = Vec::new();
            let first = self.retired.len();
            let first_edit = self.edits.len();
            let when_span = self.peek().span;
            self.node(&mut otherwise)?;
            self.retired[first].id = "syntax-else-keyword";
            self.edits[first_edit] = crate::migrate::Edit::new(else_span, when_span, "elif");
            return Ok(otherwise);
        }
        if self.at_punct("{") {
            return self.err(
                "syntax-legacy-brace-block",
                "braced `else { ... }` was retired in Contract Slate v1 (LLP 1248): write `else:` with an indented body",
            );
        }
        self.eat_block_colon();
        self.after_else("if")?;
        self.required_view(span, "else")
    }
    fn view_key(&mut self) -> R<Option<Expr>> {
        if !self.at_ident(crate::grammar_table::VIEW_KEY) {
            return Ok(None);
        }
        self.bump();
        self.expect_punct("=")?;
        self.expr().map(Some)
    }

    /// `for x in xs key=…`, or `for x, i in xs key=…` (@ref LLP 1116.015 D1).
    #[inline(never)]
    pub(super) fn node_for(&mut self, span: Span, out: &mut Vec<Node>) -> R<()> {
        self.bump();
        let var = self.named_ident(span)?;
        let index = if self.at_punct(",") {
            self.bump();
            let var_span = self.names.name(span);
            let index = self.named_ident(span)?;
            self.names.names.insert(self.names.name(span), var_span);
            Some(index)
        } else {
            None
        };
        self.expect_word("in")?;
        let list = self.expr()?;
        // @ref LLP 1116.014 D1 — the edit, with the variable the author named. The
        // parser knows no item type, so the field is described, not named.
        let key = if let Some(key) = self.view_key()? {
            key
        } else if let Some(key) = self.implicit_collection_key(&list, &var, span) {
            key
        } else {
            return self.err(
                "syntax-expected",
                format!(
                    "add `key={var}.<its id field>`, a field no two items share: a `for` keeps \
                     each row's state by its key"
                ),
            );
        };
        if self.at_punct("{") {
            return self.err(
                "syntax-legacy-brace-block",
                "braced `for ... { ... }` was retired in Contract Slate v1 (LLP 1248): write `for ...:` with an indented body",
            );
        }
        self.eat_block_colon_newline()?;
        let body = self.view_block()?;
        let each_node = Node::Each {
            tag: 0,
            var,
            index,
            list: list.clone(),
            key,
            body,
            span,
        };
        let has_empty_clause = self.at_ident("empty")
            && ((matches!(self.peek2(), TokenKind::Punct(":"))
                && matches!(
                    self.tokens.get(self.pos + 2).map(|t| &t.kind),
                    Some(TokenKind::Newline)
                )
                && matches!(
                    self.tokens.get(self.pos + 3).map(|t| &t.kind),
                    Some(TokenKind::Indent)
                ))
                || (matches!(self.peek2(), TokenKind::Newline)
                    && matches!(
                        self.tokens.get(self.pos + 2).map(|t| &t.kind),
                        Some(TokenKind::Indent)
                    )));
        if has_empty_clause {
            self.bump();
            self.eat_block_colon_newline()?;
            let empty_body = self.view_block()?;
            self.record_extent(span);
            out.push(self.wrap_for_empty(list, each_node, empty_body, span));
        } else {
            self.record_extent(span);
            out.push(each_node);
        }
        Ok(())
    }
    #[inline(never)]
    pub(super) fn node_match(&mut self, span: Span, out: &mut Vec<Node>) -> R<()> {
        let mut subject = Some(self.node_match_head()?);
        let mut cases = Vec::new();
        if matches!(self.peek_kind(), TokenKind::Indent) {
            let block = self.mark();
            self.bump();
            while self.block_more() {
                if self.at_slashdash() {
                    self.skip_slashdash_case(span)?;
                    continue;
                }
                self.node_match_case(span, &mut cases)?;
                let body = self.view_block()?;
                cases.last_mut().expect("the case just read").1 = body;
            }
            self.finish(block, crate::cst::SyntaxKind::IndentBlock);
        }
        self.finish_node_match(&mut subject, cases, span, out)
    }

    #[inline(never)]
    fn node_match_head(&mut self) -> R<Expr> {
        self.bump();
        let subject = self.expr()?;
        if self.at_punct("{") {
            return self.err(
                "syntax-legacy-brace-block",
                "braced `match ... { ... }` view blocks were retired in Contract Slate v1 (LLP 1248): write `match expr:` with indented arms",
            );
        }
        self.eat_block_colon_newline()?;
        Ok(subject)
    }

    /// Read a case up to its body, which the caller reads and fills in.
    #[inline(never)]
    fn node_match_case(&mut self, span: Span, cases: &mut Vec<Case<Vec<Node>>>) -> R<()> {
        let (pattern, at) = self.match_case(span)?;
        self.case_end(&pattern, "elements")?;
        cases.push((pattern, Vec::new(), at));
        Ok(())
    }

    #[inline(never)]
    fn skip_slashdash_case(&mut self, span: Span) -> R<()> {
        let sm = self.mark();
        self.next(); // `/-`
        self.discarding(|p| {
            p.node_match_case(span, &mut Vec::new())?;
            p.view_block()
        })?;
        self.finish(sm, crate::cst::SyntaxKind::SlashdashItem);
        Ok(())
    }

    #[inline(never)]
    fn finish_node_match(
        &mut self,
        subject: &mut Option<Expr>,
        cases: Vec<Case<Vec<Node>>>,
        span: Span,
        out: &mut Vec<Node>,
    ) -> R<()> {
        let cases = Self::match_cases(cases, Some(Vec::new()), span)?;
        let subject = subject.take().expect("match subject");
        self.record_extent(span);
        out.push(match cases {
            Cases::Option(some, none) => Node::Match {
                tag: 0,
                subject,
                some,
                none,
                span,
            },
            Cases::Listed(cases) => Node::MatchArms {
                tag: 0,
                subject,
                outcome: None,
                arms: cases
                    .into_iter()
                    .map(|(pattern, body, span)| ViewMatchArm {
                        pattern,
                        body,
                        span,
                    })
                    .collect(),
                span,
            },
        });
        Ok(())
    }

    /// The end of a block `match`'s `case pattern` line, whose arm (`what` it
    /// holds) is the indented lines under it. `=>` is the inline `match`'s, so
    /// it is named with the form to write.
    pub(super) fn case_end(&mut self, pattern: &MatchPattern, what: &str) -> R<()> {
        if self.at_punct("{") {
            return self.err(
                "syntax-legacy-brace-block",
                "braced `{ ... }` match arms were retired in Contract Slate v1 (LLP 1248): write `Pattern:` with an indented body",
            );
        }
        self.eat_block_colon();
        if !self.at_punct("=>") {
            return self.newline();
        }
        let inline = if what == "statements" {
            "`x = match subject { case some(v) => v, case none => 0 }`"
        } else {
            "`text (match subject { case some(v) => v, case none => \"\" })`"
        };
        self.err(
            "syntax-case-arrow",
            format!(
                "a block `match` takes no `=>`: end the line at `case {pattern}` and write its {what} on \
                 the indented lines under it; `=>` is the inline `match`'s, which is a value: {inline}"
            ),
        )
    }
    #[inline(never)]
    pub(super) fn node_use(&mut self, word: String, span: Span, out: &mut Vec<Node>) -> R<()> {
        self.bump();
        self.expect_punct("(")?;
        let args = self.parse_component_call_args()?;
        let key = self.view_key()?;
        if self.at_punct("{") {
            return self.err(
                "syntax-legacy-brace-block",
                "braced `{ ... }` component children were retired in Contract Slate v1 (LLP 1248): use a trailing `:` and indented children",
            );
        }
        self.eat_block_colon_newline()?;
        let children = self.view_block()?;
        self.record_extent(span);
        let call = Node::Use {
            name: word,
            args,
            children,
            span,
        };
        out.push(match key {
            None => call,
            Some(key) => Node::Each {
                tag: 0,
                var: Node::USE_BINDER.into(),
                index: None,
                list: Expr::List(vec![Expr::Bool(true, span)], span),
                key,
                body: vec![call],
                span,
            },
        });
        Ok(())
    }
    // Finish parsing attributes before the next element needs a stack frame.
    #[inline(never)]
    fn element_head(&mut self, word: &str, span: Span) -> R<ElementHead> {
        self.bump();
        let mut positional = Vec::new();
        let mut attrs = Vec::new();
        let head_span = self.eat_tag_hash_id(span, &mut attrs)?;
        let paren_touching = self.at_punct("(")
            && self.peek().span.line == head_span.line
            && self.peek().span.col == head_span.end_col;
        if paren_touching {
            self.parse_paren_element_args(word, &mut positional, &mut attrs)?;
        } else if !self.at_punct(":") {
            self.attr_line(&mut positional, &mut attrs, false, Some((word, span)))?;
        }
        if self.at_punct("{") {
            return self.err(
                "syntax-legacy-brace-block",
                "braced `{ ... }` element bodies were retired in Contract Slate v1 (LLP 1248): use a trailing `:` and indented children",
            );
        }
        self.eat_block_colon_newline()?;
        let indented = matches!(self.peek_kind(), TokenKind::Indent);
        if indented {
            self.bump();
            while self.at_continuation() || self.at_part() || self.at_state() || self.at_media() {
                if self.at_media() {
                    self.names.vnext_mut().element_media = true;
                    self.parse_media_style_block(&format!("`{word}`"), true, true, &mut attrs)?;
                    if matches!(self.peek_kind(), TokenKind::Newline) {
                        self.next();
                    }
                    continue;
                }
                if self.at_part() {
                    self.part(&format!("`{word}`"), false, &mut attrs)?;
                    continue;
                }
                if self.at_state() {
                    self.state_part(&format!("`{word}`"), false, &mut attrs)?;
                    continue;
                }
                self.attr_line(&mut positional, &mut attrs, true, Some((word, span)))?;
                self.newline()?;
            }
        }
        Ok(ElementHead {
            positional,
            attrs,
            paren_touching,
            indented,
        })
    }

    #[inline(never)]
    pub(super) fn node_element(&mut self, word: String, span: Span, out: &mut Vec<Node>) -> R<()> {
        let head = self.element_head(&word, span)?;
        let mut children = if head.indented {
            self.view_rest()?
        } else {
            Vec::new()
        };
        self.finalize_element(
            word,
            head.paren_touching,
            span,
            head.positional,
            head.attrs,
            &mut children,
            out,
        )
    }
}

/// LLP 1116.017 D1: HTML's heading elements are headings, the level in the
/// name; every host then sees the one form, `text role="heading"`. Apart from
/// `node_element`, whose frame every nested view node costs.
#[inline(never)]
pub(super) fn heading_tag(word: String, span: Span, attrs: &mut Vec<Attr>) -> R<String> {
    let level = match word.as_str() {
        "h1" => 1.0,
        "h2" => 2.0,
        "h3" => 3.0,
        "h4" => 4.0,
        "h5" => 5.0,
        "h6" => 6.0,
        _ => return Ok(word),
    };
    if let Some(a) = attrs
        .iter()
        .find(|a| matches!(a.name.as_str(), "role" | "aria-level"))
    {
        return Err(SyntaxError {
            id: "syntax-heading-level",
            message: format!(
                "an `{word}` is a heading of level {level}: drop its `{}`, or write `text … role=\"heading\" aria-level=…` for a level the app computes",
                a.name
            ),
            span: a.span,
        });
    }
    for (name, value) in [
        ("role", Expr::Str("heading".into(), span)),
        ("aria-level", Expr::Number(level, span)),
    ] {
        attrs.push(Attr {
            name: name.into(),
            value,
            span,
            written: true,
        });
    }
    Ok("text".into())
}
