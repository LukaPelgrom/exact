//! Pure-scalar infix formula parser for flat JSONL `Sandboxed` widgets (`LLP 1210.000` D4.2).
//!
//! Admits both `&&`/`||`/`!` and `and`/`or`/`not`, ternary `? :`, comparisons, arithmetic,
//! pure math calls (`abs`, `min`, `max`, `clamp`, `floor`, `ceil`, `round`, `pow`, `sqrt`,
//! `log`, `exp`, `mod`), `fmt(x, "USD")`, `count(tbl, col == val)`, `tbl[idx].col`, and
//! template interpolation `"...{expr}..."`. Runs strictly on the server; clients receive
//! parserless binary `FormulaExpr` DAGs.

use exact_sdui_wire::{
    BinaryOp, FormulaExpr, InterpPart, MathFn, NumFmt, ScalarValue, StaticTable, UnaryOp,
    MAX_EXPR_DEPTH,
};
use std::borrow::Cow;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError(pub String);

pub struct ParseCtx<'a> {
    pub cells: &'a BTreeMap<String, u16>,
    pub calcs: &'a BTreeMap<String, u16>,
    pub tables: &'a [StaticTable],
    pub loop_var: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok<'a> {
    Num(f64),
    Str(Cow<'a, str>),
    Ident(&'a str),
    Plus,
    Minus,
    Star,
    Slash,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Dot,
    Comma,
    Question,
    Colon,
    Bang,
    EqEq,
    BangEq,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Eof,
}

struct Lexer<'a> {
    input: &'a str,
    pos: usize,
}

impl<'a> Lexer<'a> {
    fn new(input: &'a str) -> Self {
        Self { input, pos: 0 }
    }

    fn next_token(&mut self) -> Result<Tok<'a>, ParseError> {
        let b = self.input.as_bytes();
        let mut i = self.pos;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            self.pos = i;
            return Ok(Tok::Eof);
        }
        let tok = match b[i] {
            b'+' => {
                i += 1;
                Tok::Plus
            }
            b'-' => {
                i += 1;
                Tok::Minus
            }
            b'*' => {
                i += 1;
                Tok::Star
            }
            b'/' => {
                i += 1;
                Tok::Slash
            }
            b'(' => {
                i += 1;
                Tok::LParen
            }
            b')' => {
                i += 1;
                Tok::RParen
            }
            b'[' => {
                i += 1;
                Tok::LBracket
            }
            b']' => {
                i += 1;
                Tok::RBracket
            }
            b'.' => {
                i += 1;
                Tok::Dot
            }
            b',' => {
                i += 1;
                Tok::Comma
            }
            b'?' => {
                i += 1;
                Tok::Question
            }
            b':' => {
                i += 1;
                Tok::Colon
            }
            b'=' if b.get(i + 1) == Some(&b'=') => {
                i += 2;
                Tok::EqEq
            }
            b'!' if b.get(i + 1) == Some(&b'=') => {
                i += 2;
                Tok::BangEq
            }
            b'!' => {
                i += 1;
                Tok::Bang
            }
            b'<' if b.get(i + 1) == Some(&b'=') => {
                i += 2;
                Tok::Le
            }
            b'<' => {
                i += 1;
                Tok::Lt
            }
            b'>' if b.get(i + 1) == Some(&b'=') => {
                i += 2;
                Tok::Ge
            }
            b'>' => {
                i += 1;
                Tok::Gt
            }
            b'&' if b.get(i + 1) == Some(&b'&') => {
                i += 2;
                Tok::AndAnd
            }
            b'|' if b.get(i + 1) == Some(&b'|') => {
                i += 2;
                Tok::OrOr
            }
            b'"' | b'\'' => {
                let quote = b[i];
                i += 1;
                let content_start = i;
                let mut escaped: Option<String> = None;
                while i < b.len() && b[i] != quote {
                    if b[i] == b'\\' && i + 1 < b.len() {
                        let s =
                            escaped.get_or_insert_with(|| self.input[content_start..i].to_owned());
                        i += 1;
                        let ch = self.input[i..].chars().next().unwrap();
                        match ch {
                            'n' => s.push('\n'),
                            't' => s.push('\t'),
                            other => s.push(other),
                        }
                        i += ch.len_utf8();
                    } else if let Some(s) = escaped.as_mut() {
                        let ch = self.input[i..].chars().next().unwrap();
                        s.push(ch);
                        i += ch.len_utf8();
                    } else {
                        i += 1;
                    }
                }
                if i >= b.len() {
                    return Err(ParseError("unterminated string literal".into()));
                }
                let value = match escaped {
                    Some(s) => Cow::Owned(s),
                    None => Cow::Borrowed(&self.input[content_start..i]),
                };
                i += 1;
                Tok::Str(value)
            }
            c if c.is_ascii_digit() => {
                let start = i;
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                    i += 1;
                }
                if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
                    i += 1;
                    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
                        i += 1;
                    }
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                let n: f64 = self.input[start..i].parse().map_err(|_| {
                    ParseError(format!("invalid number `{}`", &self.input[start..i]))
                })?;
                if !n.is_finite() {
                    return Err(ParseError("non-finite number literal".into()));
                }
                Tok::Num(n)
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                let word = &self.input[start..i];
                match word {
                    "and" => Tok::AndAnd,
                    "or" => Tok::OrOr,
                    "not" => Tok::Bang,
                    _ => Tok::Ident(word),
                }
            }
            _ => {
                let ch = self.input[i..].chars().next().unwrap();
                return Err(ParseError(format!("unexpected character `{ch}`")));
            }
        };
        self.pos = i;
        Ok(tok)
    }
}

pub fn parse_formula(input: &str, ctx: &ParseCtx<'_>) -> Result<FormulaExpr, ParseError> {
    checked_formula(input, ctx).map_err(ParseError::from)
}

/// Parses a template text string with `{expr}` interpolation spans into a `FormulaExpr`.
pub fn parse_interp(template: &str, ctx: &ParseCtx<'_>) -> Result<FormulaExpr, ParseError> {
    checked_interp(template, ctx).map_err(ParseError::from)
}

pub(crate) enum FormulaError {
    Syntax(ParseError),
    Depth,
    Nesting,
}

impl From<ParseError> for FormulaError {
    fn from(error: ParseError) -> Self {
        Self::Syntax(error)
    }
}

impl From<FormulaError> for ParseError {
    fn from(error: FormulaError) -> Self {
        match error {
            FormulaError::Syntax(e) => e,
            FormulaError::Depth => {
                ParseError(format!("formula exceeds max depth {MAX_EXPR_DEPTH}"))
            }
            FormulaError::Nesting => ParseError("formula nests too deeply".into()),
        }
    }
}

// Measure each subtree while building it. A loop can otherwise build a chain
// too deep to traverse or even drop before the wire checks its depth.
struct Tree {
    expr: FormulaExpr,
    depth: usize,
}

impl Tree {
    fn leaf(expr: FormulaExpr) -> Self {
        Self { expr, depth: 0 }
    }

    fn parent_depth(&self) -> Result<usize, FormulaError> {
        if self.depth >= MAX_EXPR_DEPTH {
            return Err(FormulaError::Depth);
        }
        Ok(self.depth + 1)
    }

    fn binary(self, op: BinaryOp, rhs: Self) -> Result<Self, FormulaError> {
        Ok(Self {
            depth: self.parent_depth()?.max(rhs.parent_depth()?),
            expr: FormulaExpr::Binary(op, Box::new(self.expr), Box::new(rhs.expr)),
        })
    }
}

pub(crate) fn checked_formula(
    input: &str,
    ctx: &ParseCtx<'_>,
) -> Result<FormulaExpr, FormulaError> {
    Ok(parse_tree(input, ctx)?.expr)
}

// Interpolation and formatting wrap the parsed expression in one more node.
pub(crate) fn child_formula(input: &str, ctx: &ParseCtx<'_>) -> Result<FormulaExpr, FormulaError> {
    let tree = parse_tree(input, ctx)?;
    tree.parent_depth()?;
    Ok(tree.expr)
}

fn parse_tree(input: &str, ctx: &ParseCtx<'_>) -> Result<Tree, FormulaError> {
    let mut lexer = Lexer::new(input);
    let current = lexer.next_token()?;
    let mut p = Parser {
        lexer,
        current,
        ctx,
    };
    let error = match p.ternary(0) {
        Ok(expr) if *p.peek() == Tok::Eof => return Ok(expr),
        Ok(_) => ParseError(format!("trailing token {:?}", p.peek())).into(),
        Err(error) => error,
    };
    // A lexical error anywhere in the formula takes precedence over a parse error.
    while p.lexer.next_token()? != Tok::Eof {}
    Err(error)
}

pub(crate) fn checked_interp(
    template: &str,
    ctx: &ParseCtx<'_>,
) -> Result<FormulaExpr, FormulaError> {
    if !template.contains('{') {
        return Ok(FormulaExpr::Lit(ScalarValue::Str(template.to_owned())));
    }
    let mut parts = Vec::new();
    let mut i = 0usize;
    let bytes = template.as_bytes();
    let mut lit_start = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if i > lit_start {
                parts.push(InterpPart::Literal(template[lit_start..i].to_owned()));
            }
            let close = template[i + 1..]
                .find('}')
                .map(|r| i + 1 + r)
                .ok_or_else(|| ParseError("unclosed `{` in template".into()))?;
            let expr = child_formula(&template[i + 1..close], ctx)?;
            parts.push(InterpPart::Expr(expr));
            i = close + 1;
            lit_start = i;
        } else {
            i += 1;
        }
    }
    if lit_start < bytes.len() {
        parts.push(InterpPart::Literal(template[lit_start..].to_owned()));
    }
    Ok(FormulaExpr::Interp(parts))
}

struct Parser<'a> {
    lexer: Lexer<'a>,
    current: Tok<'a>,
    ctx: &'a ParseCtx<'a>,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &Tok<'a> {
        &self.current
    }
    fn next(&mut self) -> Result<Tok<'a>, ParseError> {
        let next = self.lexer.next_token()?;
        Ok(std::mem::replace(&mut self.current, next))
    }
    fn expect(&mut self, expected: &Tok<'_>) -> Result<(), ParseError> {
        if self.peek() == expected {
            self.next()?;
            Ok(())
        } else {
            Err(ParseError(format!(
                "expected {expected:?}, found {:?}",
                self.peek()
            )))
        }
    }
    // Bound recursive calls separately so every wire level can also have parentheses.
    fn check_nesting(depth: usize) -> Result<(), FormulaError> {
        if depth > 2 * MAX_EXPR_DEPTH {
            Err(FormulaError::Nesting)
        } else {
            Ok(())
        }
    }

    fn ternary(&mut self, depth: usize) -> Result<Tree, FormulaError> {
        Self::check_nesting(depth)?;
        let cond = self.or_expr(depth)?;
        if *self.peek() == Tok::Question {
            self.next()?;
            let t = self.ternary(depth + 1)?;
            self.expect(&Tok::Colon)?;
            let f = self.ternary(depth + 1)?;
            Ok(Tree {
                depth: cond
                    .parent_depth()?
                    .max(t.parent_depth()?)
                    .max(f.parent_depth()?),
                expr: FormulaExpr::Ternary(Box::new(cond.expr), Box::new(t.expr), Box::new(f.expr)),
            })
        } else {
            Ok(cond)
        }
    }

    fn or_expr(&mut self, depth: usize) -> Result<Tree, FormulaError> {
        let mut lhs = self.and_expr(depth)?;
        while *self.peek() == Tok::OrOr {
            self.next()?;
            let rhs = self.and_expr(depth)?;
            lhs = lhs.binary(BinaryOp::Or, rhs)?;
        }
        Ok(lhs)
    }

    fn and_expr(&mut self, depth: usize) -> Result<Tree, FormulaError> {
        let mut lhs = self.eq_expr(depth)?;
        while *self.peek() == Tok::AndAnd {
            self.next()?;
            let rhs = self.eq_expr(depth)?;
            lhs = lhs.binary(BinaryOp::And, rhs)?;
        }
        Ok(lhs)
    }

    fn eq_expr(&mut self, depth: usize) -> Result<Tree, FormulaError> {
        let mut lhs = self.cmp_expr(depth)?;
        loop {
            let op = match self.peek() {
                Tok::EqEq => BinaryOp::Eq,
                Tok::BangEq => BinaryOp::Ne,
                _ => break,
            };
            self.next()?;
            let rhs = self.cmp_expr(depth)?;
            lhs = lhs.binary(op, rhs)?;
        }
        Ok(lhs)
    }

    fn cmp_expr(&mut self, depth: usize) -> Result<Tree, FormulaError> {
        let mut lhs = self.add_expr(depth)?;
        loop {
            let op = match self.peek() {
                Tok::Lt => BinaryOp::Lt,
                Tok::Le => BinaryOp::Le,
                Tok::Gt => BinaryOp::Gt,
                Tok::Ge => BinaryOp::Ge,
                _ => break,
            };
            self.next()?;
            let rhs = self.add_expr(depth)?;
            lhs = lhs.binary(op, rhs)?;
        }
        Ok(lhs)
    }

    fn add_expr(&mut self, depth: usize) -> Result<Tree, FormulaError> {
        let mut lhs = self.mul_expr(depth)?;
        loop {
            let op = match self.peek() {
                Tok::Plus => BinaryOp::Add,
                Tok::Minus => BinaryOp::Sub,
                _ => break,
            };
            self.next()?;
            let rhs = self.mul_expr(depth)?;
            lhs = lhs.binary(op, rhs)?;
        }
        Ok(lhs)
    }

    fn mul_expr(&mut self, depth: usize) -> Result<Tree, FormulaError> {
        let mut lhs = self.unary_expr(depth)?;
        loop {
            let op = match self.peek() {
                Tok::Star => BinaryOp::Mul,
                Tok::Slash => BinaryOp::Div,
                _ => break,
            };
            self.next()?;
            let rhs = self.unary_expr(depth)?;
            lhs = lhs.binary(op, rhs)?;
        }
        Ok(lhs)
    }

    fn unary_expr(&mut self, depth: usize) -> Result<Tree, FormulaError> {
        Self::check_nesting(depth)?;
        let op = match self.peek() {
            Tok::Minus => UnaryOp::Neg,
            Tok::Bang => UnaryOp::Not,
            _ => return self.primary(depth),
        };
        self.next()?;
        let arg = self.unary_expr(depth + 1)?;
        Ok(Tree {
            depth: arg.parent_depth()?,
            expr: FormulaExpr::Unary(op, Box::new(arg.expr)),
        })
    }

    fn primary(&mut self, depth: usize) -> Result<Tree, FormulaError> {
        match self.next()? {
            Tok::Num(n) => Ok(Tree::leaf(FormulaExpr::Lit(ScalarValue::Number(n)))),
            Tok::Str(s) => Ok(Tree::leaf(FormulaExpr::Lit(ScalarValue::Str(
                s.into_owned(),
            )))),
            Tok::LParen => {
                let inner = self.ternary(depth + 1)?;
                self.expect(&Tok::RParen)?;
                Ok(inner)
            }
            Tok::Ident(name) => {
                if name == "true" {
                    return Ok(Tree::leaf(FormulaExpr::Lit(ScalarValue::Bool(true))));
                }
                if name == "false" {
                    return Ok(Tree::leaf(FormulaExpr::Lit(ScalarValue::Bool(false))));
                }
                if *self.peek() == Tok::LParen {
                    self.next()?;
                    return self.parse_call(name, depth);
                }
                if *self.peek() == Tok::LBracket {
                    let table_idx = self
                        .ctx
                        .tables
                        .iter()
                        .position(|t| t.name == name)
                        .ok_or_else(|| ParseError(format!("unknown table `{name}`")))?;
                    self.next()?;
                    let row_idx = self.ternary(depth + 1)?;
                    self.expect(&Tok::RBracket)?;
                    self.expect(&Tok::Dot)?;
                    let Tok::Ident(col_name) = self.next()? else {
                        return Err(ParseError("expected column name after `.`".into()).into());
                    };
                    let col_idx = self.ctx.tables[table_idx]
                        .cols
                        .iter()
                        .position(|c| c == col_name)
                        .ok_or_else(|| {
                            ParseError(format!("unknown column `{col_name}` on `{name}`"))
                        })?;
                    return Ok(Tree {
                        depth: row_idx.parent_depth()?,
                        expr: FormulaExpr::TableLookup {
                            table: table_idx as u16,
                            row_idx: Box::new(row_idx.expr),
                            col: col_idx as u16,
                        },
                    });
                }
                if self.ctx.loop_var == Some(name) {
                    return Ok(Tree::leaf(FormulaExpr::LoopVar));
                }
                if let Some(&id) = self.ctx.cells.get(name) {
                    return Ok(Tree::leaf(FormulaExpr::Cell(id)));
                }
                if let Some(&id) = self.ctx.calcs.get(name) {
                    return Ok(Tree::leaf(FormulaExpr::Calc(id)));
                }
                Err(ParseError(format!("unknown identifier `{name}`")).into())
            }
            other => Err(ParseError(format!("unexpected token {other:?}")).into()),
        }
    }

    fn parse_call(&mut self, name: &str, depth: usize) -> Result<Tree, FormulaError> {
        if name == "fmt" {
            let val = self.ternary(depth + 1)?;
            self.expect(&Tok::Comma)?;
            let Tok::Str(spec) = self.next()? else {
                return Err(ParseError("fmt() expects string format name".into()).into());
            };
            self.expect(&Tok::RParen)?;
            let fmt = NumFmt::from_name(&spec)
                .ok_or_else(|| ParseError(format!("unknown format `{spec}`")))?;
            return Ok(Tree {
                depth: val.parent_depth()?,
                expr: FormulaExpr::Format(Box::new(val.expr), fmt),
            });
        }
        if name == "count" {
            let Tok::Ident(tbl_name) = self.next()? else {
                return Err(ParseError("count() expects table name".into()).into());
            };
            let table_idx = self
                .ctx
                .tables
                .iter()
                .position(|t| t.name == tbl_name)
                .ok_or_else(|| ParseError(format!("unknown table `{tbl_name}`")))?;
            self.expect(&Tok::Comma)?;
            let Tok::Ident(col_name) = self.next()? else {
                return Err(ParseError("count() expects column name".into()).into());
            };
            let col_idx = self.ctx.tables[table_idx]
                .cols
                .iter()
                .position(|c| c == col_name)
                .ok_or_else(|| ParseError(format!("unknown column `{col_name}`")))?;
            let op = match self.next()? {
                Tok::EqEq => BinaryOp::Eq,
                Tok::BangEq => BinaryOp::Ne,
                Tok::Lt => BinaryOp::Lt,
                Tok::Le => BinaryOp::Le,
                Tok::Gt => BinaryOp::Gt,
                Tok::Ge => BinaryOp::Ge,
                other => return Err(ParseError(format!("invalid count() op {other:?}")).into()),
            };
            let rhs = self.ternary(depth + 1)?;
            self.expect(&Tok::RParen)?;
            return Ok(Tree {
                depth: rhs.parent_depth()?,
                expr: FormulaExpr::TableCount {
                    table: table_idx as u16,
                    col: col_idx as u16,
                    op,
                    rhs: Box::new(rhs.expr),
                },
            });
        }
        let func = MathFn::from_name(name)
            .ok_or_else(|| ParseError(format!("unknown function `{name}`")))?;
        let mut args = Vec::with_capacity(3);
        let mut call_depth = 0;
        if *self.peek() != Tok::RParen {
            loop {
                let arg = self.ternary(depth + 1)?;
                call_depth = call_depth.max(arg.parent_depth()?);
                args.push(arg.expr);
                if *self.peek() == Tok::Comma {
                    self.next()?;
                } else {
                    break;
                }
            }
        }
        self.expect(&Tok::RParen)?;
        Ok(Tree {
            depth: call_depth,
            expr: FormulaExpr::Math(func, args),
        })
    }
}
