//! Contract Slate v1 parser helpers (`LLP 1248` D1–D2).
//!
//! Adds first-class Slate v1 surface forms directly inside `contract-syntax` over the
//! single `grammar_table.rs` vocabulary and shared `contract_syntax::File` AST:
//! - `type Name = { field: Type, ... }` (single-line or multi-line, optional commas/newlines)
//! - `enum Name = Variant | Variant(a: T, ...)` (inline or multi-line `|` arms)
//! - `fn name(...) -> Ret = ...` and `fn name(...) -> Ret:` indented bodies
//! - trailing `:` on indented block headers (`component`, `view`, `routes`, `style`, `source`,
//!   `api`, `action`, `if`, `elif`, `else`, `for`, `empty`, `match`, `provide`, `inject`, `props`,
//!   `chrome`, `fragment`, `task`, `sequence`, `collection`, `test`, `always`/`after`/`never`,
//!   `preview`, `assert`, `theme`, `keyframes`, `font`, `decoration`, `atom`, `params`, `parts`,
//!   `:state`, `::placeholder`, `with style(...)`, `@section`, elements, and component uses)
//! - `elif cond:` branches in views and actions
//! - `Pattern:` arms in indented `match` blocks (`some(x):`, `none:`, `Variant(a):`, `"lit":`, `_:`)
//!   and indented `match expr:` expression blocks (`Pattern: expr`)
//! - `tag#id(...)` shorthand lowering to `id="id"`
//! - `when env.reducedMotion:` inside `style:` blocks

use super::*;

impl Parser<'_> {
    /// Consume an optional Slate trailing `:` that immediately precedes a newline/indent block.
    #[inline]
    pub(super) fn eat_block_colon(&mut self) -> bool {
        if self.at_punct(":") && matches!(self.peek2(), TokenKind::Newline | TokenKind::Eof) {
            self.next();
            true
        } else {
            false
        }
    }

    /// Consume an optional Slate trailing `:` followed by `Newline` (for indented-only blocks).
    #[inline]
    pub(super) fn eat_block_colon_newline(&mut self) -> R<()> {
        self.eat_block_colon();
        self.newline()
    }

    fn field_default(&mut self, ty: &TypeExpr) -> R<FieldDefault> {
        let span = self.peek().span;
        let (scalar, optional) = match ty {
            TypeExpr::Option(inner, _) => (inner.as_ref(), true),
            _ => (ty, false),
        };
        let refuse = |message: &str| SyntaxError {
            id: "syntax-expected",
            message: message.into(),
            span,
        };
        let expected = "use a bool, finite number or string literal of the field's type";
        let negative = self.eat_punct("-");
        let token = self.next();
        let (name, literal) = match token.kind {
            TokenKind::Number(n) => {
                let digits = self.number_spelling(token.span);
                let (value, text) = if negative {
                    (-n, format!("-{digits}"))
                } else {
                    (n, digits.to_owned())
                };
                ("number", FieldLiteral::Number(value, text))
            }
            _ if negative => return Err(refuse(expected)),
            TokenKind::Ident(t) if t == "true" || t == "false" => {
                ("bool", FieldLiteral::Bool(t == "true"))
            }
            TokenKind::Str(s) => ("string", FieldLiteral::String(s)),
            TokenKind::Ident(t) if t == "none" && optional => {
                return Err(refuse(
                    "`none` defaults are reserved for a later release. Omit the default.",
                ));
            }
            TokenKind::Punct("[")
                if self.at_punct("]")
                    && matches!(scalar, TypeExpr::List(..) | TypeExpr::BoundedList(..)) =>
            {
                return Err(refuse(
                    "`[]` defaults are reserved for a later release. Omit the default.",
                ));
            }
            _ => return Err(refuse(expected)),
        };
        if !matches!(
            self.peek_kind(),
            TokenKind::Punct("," | ";" | "}") | TokenKind::Newline
        ) {
            return Err(refuse(expected));
        }
        match scalar {
            TypeExpr::Named(t, _) if t == name => {}
            TypeExpr::Named(t, _) => {
                return Err(refuse(&format!(
                    "expected a `{t}` default, found a `{name}` literal"
                )))
            }
            _ => return Err(refuse(expected)),
        }
        Ok(FieldDefault {
            literal,
            optional,
            span,
        })
    }

    /// Parse Slate `type Name = { field: T [where ...], ... }` into `ShapeDecl` (`LLP 1248` D1).
    pub(super) fn slate_type_decl(&mut self) -> R<ShapeDecl> {
        let span = self.expect_word("type")?;
        let name = self.named_ident(span)?;
        let shape_name = name.clone();
        self.expect_punct("=")?;
        let bm = self.mark();
        self.expect_punct("{")?;
        let mut fields = Vec::new();
        loop {
            while matches!(
                self.peek_kind(),
                TokenKind::Newline | TokenKind::Punct("," | ";")
            ) {
                self.next();
            }
            if self.at_punct("}") || matches!(self.peek_kind(), TokenKind::Eof) {
                break;
            }
            if self.at_slashdash() {
                let sm = self.mark();
                self.next();
                let _ = self.discarding(|p| {
                    let _ = p.field_name()?;
                    p.expect_punct(":")?;
                    let ty = p.type_expr()?;
                    let _ = p.parse_optional_refinement(
                        crate::ast::vnext::RefinementTarget::ShapeField {
                            shape: shape_name.clone(),
                            field: String::new(),
                        },
                    )?;
                    if p.eat_punct("=") {
                        p.field_default(&ty)?;
                    }
                    Ok(())
                })?;
                self.finish(sm, crate::cst::SyntaxKind::SlashdashItem);
                continue;
            }
            let (fname, fspan) = self.field_name()?;
            self.expect_punct(":")?;
            let ty = self.type_expr()?;
            self.parse_optional_refinement(crate::ast::vnext::RefinementTarget::ShapeField {
                shape: shape_name.clone(),
                field: fname.clone(),
            })?;
            if self.eat_punct("=") {
                let def = self.field_default(&ty)?;
                self.names
                    .vnext_mut()
                    .field_defaults
                    .insert((shape_name.clone(), fname.clone()), def);
            }
            fields.push(Field {
                name: fname,
                ty,
                span: fspan,
            });
            if !self.eat_punct(",")
                && !self.eat_punct(";")
                && !matches!(self.peek_kind(), TokenKind::Newline | TokenKind::Punct("}"))
            {
                return self.err(
                    "syntax-expected",
                    format!(
                        "expected `,`, newline, or `}}` after field in `type {shape_name}`, found {}",
                        describe(self.peek_kind())
                    ),
                );
            }
        }
        self.expect_punct("}")?;
        self.finish(bm, crate::cst::SyntaxKind::BraceBlock);
        self.newline()?;
        for (index, field) in fields.iter().enumerate() {
            if let Some(first) = fields[..index]
                .iter()
                .find(|prior| prior.name == field.name)
            {
                return duplicate("shape field", &field.name, field.span, first.span);
            }
        }
        Ok(ShapeDecl { name, fields, span })
    }

    /// Whether `enum Name = ...` ahead is a Slate payload/unit enum (`Variant | ...`)
    /// rather than a string-vocabulary enum (`enum Sort = *"a" | "b"`).
    pub(super) fn is_slate_enum_eq_ahead(&self) -> bool {
        // `self.pos` is at `enum`; `+1` is name; `+2` is `=`.
        let mut i = self.pos + 3;
        while matches!(
            self.tokens.get(i).map(|t| &t.kind),
            Some(TokenKind::Newline | TokenKind::Indent | TokenKind::Punct("|"))
        ) {
            i += 1;
        }
        matches!(
            self.tokens.get(i).map(|t| &t.kind),
            Some(TokenKind::Ident(w)) if w.starts_with(|c: char| c.is_ascii_uppercase())
        )
    }

    /// Each member reads its own leading `|` because a variant can have `/-` before it.
    pub(super) fn enum_members(&mut self, mut member: impl FnMut(&mut Self) -> R<()>) -> R<()> {
        self.expect_punct("=")?;
        if matches!(self.peek_kind(), TokenKind::Newline)
            && matches!(self.peek2(), TokenKind::Indent)
        {
            self.bump();
            self.bump();
            while self.block_more() {
                member(self)?;
                self.newline()?;
            }
        } else {
            member(self)?;
            while self.at_punct("|") {
                member(self)?;
            }
            self.newline()?;
        }
        Ok(())
    }

    /// Parse Slate `enum Name = Variant | Variant(field: T, ...)`.
    pub(super) fn slate_enum_eq_decl(&mut self) -> R<EnumDecl> {
        let span = self.expect_word("enum")?;
        let name = self.named_ident(span)?;
        let mut variants = Vec::new();
        self.enum_members(|p| {
            if p.at_slashdash() {
                let sm = p.mark();
                p.bump();
                p.discarding(Self::parse_one_enum_variant)?;
                p.finish(sm, crate::cst::SyntaxKind::SlashdashItem);
            } else {
                variants.push(p.parse_one_enum_variant()?);
            }
            Ok(())
        })?;
        if variants.is_empty() {
            return Err(SyntaxError {
                id: "syntax-enum-empty",
                message: format!("`enum {name}` must declare at least one variant"),
                span,
            });
        }
        for (index, variant) in variants.iter().enumerate() {
            if let Some(first) = variants[..index]
                .iter()
                .find(|prior| prior.name == variant.name)
            {
                return duplicate("enum variant", &variant.name, variant.span, first.span);
            }
        }
        Ok(EnumDecl {
            name,
            variants,
            span,
        })
    }

    fn parse_one_enum_variant(&mut self) -> R<VariantDecl> {
        self.eat_punct("|");
        let (vname, vspan) = self.ident()?;
        if !vname.starts_with(|c: char| c.is_ascii_uppercase()) {
            return Err(SyntaxError {
                id: "syntax-enum-variant",
                message: format!("enum variant `{vname}` must start with an uppercase letter"),
                span: vspan,
            });
        }
        let mut fields = Vec::new();
        if self.eat_punct("(") {
            while !self.at_punct(")") && !matches!(self.peek_kind(), TokenKind::Eof) {
                let (fname, fspan) = self.field_name()?;
                if let Some(first) = fields.iter().find(|f: &&Field| f.name == fname) {
                    return duplicate("variant field", &fname, fspan, first.span);
                }
                self.expect_punct(":")?;
                let ty = self.type_expr()?;
                fields.push(Field {
                    name: fname,
                    ty,
                    span: fspan,
                });
                if !self.eat_punct(",") {
                    break;
                }
            }
            self.expect_punct(")")?;
        }
        Ok(VariantDecl {
            name: vname,
            fields,
            span: vspan,
        })
    }

    /// Parse optional Slate `#id` immediately following a view tag (`button#save(...)`).
    pub(super) fn eat_tag_hash_id(&mut self, tag_span: Span, attrs: &mut Vec<Attr>) -> R<Span> {
        if self.at_punct("#")
            && self.peek().span.line == tag_span.line
            && self.peek().span.col == tag_span.end_col
        {
            let hash_span = self.next().span;
            let (id_name, id_span) = self.ident()?;
            let full_span = Span {
                end_col: id_span.end_col,
                ..hash_span
            };
            attrs.push(Attr {
                name: "id".into(),
                value: Expr::Str(id_name, id_span),
                span: full_span,
                written: true,
            });
            return Ok(full_span);
        }
        Ok(tag_span)
    }

    /// Parse Slate `when env.reducedMotion:` inside a `style:` block (`LLP 1248` D1).
    pub(super) fn parse_slate_style_when(
        &mut self,
        owner: &str,
        allow_expr: bool,
        out: &mut Vec<Attr>,
    ) -> R<()> {
        let mm = self.mark();
        let wspan = self.expect_word("when")?;
        let (root, _) = self.ident()?;
        self.expect_punct(".")?;
        let (field, fspan) = self.ident()?;
        if root != "env" || field != "reducedMotion" {
            return Err(SyntaxError {
                id: "syntax-media-unsupported",
                message: format!(
                    "`when {root}.{field}:` is not admitted in `style`; use `when env.reducedMotion:` (or `light-dark(...)` for color-scheme)"
                ),
                span: fspan,
            });
        }
        if self.at_punct("{") {
            return self.err(
                "syntax-legacy-brace-block",
                "braced `when env.reducedMotion { ... }` was retired in Contract Slate v1 (LLP 1248): write `when env.reducedMotion:` with indented rows",
            );
        }
        self.eat_block_colon_newline()?;
        self.media_rows(owner, allow_expr, None, wspan, out)?;
        self.finish(mm, crate::cst::SyntaxKind::MediaBlock);
        Ok(())
    }

    /// Parse Slate indented `match expr:` expression block (`Pattern: expr` arms) (`LLP 1248` D1).
    pub(super) fn slate_indented_match_expr(
        &mut self,
        subject: Expr,
        mut below: usize,
        span: Span,
    ) -> R<Expr> {
        self.expect_punct(":")?;
        self.newline()?;
        if !matches!(self.peek_kind(), TokenKind::Indent) {
            return self.err(
                "syntax-empty-block",
                "`match` expression needs an indented block of `Pattern: expr` arms",
            );
        }
        self.next(); // Indent

        let read_case = |p: &mut Self| -> R<_> {
            let (pattern, at) = p.match_case(span)?;
            if !p.eat_punct(":") {
                p.expect_punct("=>")?;
            }
            let body = p.expr()?;
            p.newline()?;
            Ok((pattern, body, at))
        };
        let mut arms = Vec::new();
        while self.block_more() {
            if self.at_slashdash() {
                let sm = self.mark();
                self.next();
                self.discarding(read_case)?;
                self.finish(sm, crate::cst::SyntaxKind::SlashdashItem);
                continue;
            }
            arms.push(read_case(self)?);
            below = below.max(self.last);
        }
        self.built(below, span)?;
        Self::match_value(subject, arms, span)
    }
}
