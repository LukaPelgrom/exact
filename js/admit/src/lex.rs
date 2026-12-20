//! JS/TS tokenizer for `js/admit` handling full ECMA-262 line terminators,
//! cooked string/template escapes, regex literals (including postfix `++`/`--`
//! and control-header `if (...) /re/` disambiguation), optional chaining `?.`,
//! and explicit template interpolation delimiters.
use crate::{Disposition, Finding};
use std::borrow::Cow;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TokKind<'a> {
    Ident(Cow<'a, str>),
    Str(Cow<'a, str>),
    Num,
    Regex,
    LParen,
    RParen,
    /// Closing `)` of an `if`/`while`/`for`/`with` header where `/` starts a regex.
    ControlRParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Dot,
    OptDot,
    /// Postfix `++` / `--` (ends an expression; following `/` is division).
    PostfixUpdate,
    /// Prefix `++` / `--` (precedes an expression; following `/` starts a regex).
    PrefixUpdate,
    /// Opening `` ` `` of a template literal.
    TemplateStart,
    /// Interpolation opener `${`.
    TemplateExprStart,
    /// Interpolation closer `}` returning to template text.
    TemplateExprEnd,
    /// Closing `` ` `` of a template literal.
    TemplateEnd,
    Other(char),
}

#[derive(Clone, Debug)]
pub(crate) struct Tok<'a> {
    pub(crate) kind: TokKind<'a>,
    pub(crate) line: usize,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

pub(crate) fn is_member_op(kind: &TokKind<'_>) -> bool {
    matches!(kind, TokKind::Dot | TokKind::OptDot)
}

pub(crate) fn import_meta_at(tokens: &[Tok<'_>], i: usize) -> bool {
    use TokKind::{Dot, Ident, Other};
    if i > 0 && (is_member_op(&tokens[i - 1].kind) || tokens[i - 1].kind == Other('#')) {
        return false;
    }
    matches!(&tokens[i..], [first, dot, last, ..]
        if matches!(&first.kind, Ident(name) if name == "import")
            && dot.kind == Dot
            && matches!(&last.kind, Ident(name) if name == "meta"))
}

/// Returns byte length of a JS LineTerminator at `bytes[i..]` (`\n`, `\r\n`, `\r`,
/// U+2028 LINE SEPARATOR, or U+2029 PARAGRAPH SEPARATOR).
fn line_terminator_len(bytes: &[u8], i: usize) -> Option<usize> {
    match bytes.get(i).copied()? {
        b'\n' => Some(1),
        b'\r' => Some(if bytes.get(i + 1) == Some(&b'\n') {
            2
        } else {
            1
        }),
        0xE2 if bytes.get(i + 1) == Some(&0x80)
            && matches!(bytes.get(i + 2), Some(0xA8 | 0xA9)) =>
        {
            Some(3)
        }
        _ => None,
    }
}

fn decode_unicode_escape(bytes: &[u8], i: &mut usize) -> Option<char> {
    if *i + 2 > bytes.len() || bytes[*i] != b'\\' || bytes[*i + 1] != b'u' {
        return None;
    }
    let mut at = *i + 2;
    let code = if at < bytes.len() && bytes[at] == b'{' {
        at += 1;
        let start = at;
        while at < bytes.len() && bytes[at] != b'}' {
            at += 1;
        }
        if at >= bytes.len() || at == start || at - start > 6 {
            return None;
        }
        let hex = std::str::from_utf8(&bytes[start..at]).ok()?;
        at += 1;
        u32::from_str_radix(hex, 16).ok()?
    } else {
        if at + 4 > bytes.len() {
            return None;
        }
        let hex = std::str::from_utf8(&bytes[at..at + 4]).ok()?;
        at += 4;
        u32::from_str_radix(hex, 16).ok()?
    };
    if (0xD800..=0xDBFF).contains(&code)
        && at + 6 <= bytes.len()
        && bytes[at] == b'\\'
        && bytes[at + 1] == b'u'
        && bytes[at + 2] != b'{'
    {
        let low_hex = std::str::from_utf8(&bytes[at + 2..at + 6]).ok()?;
        let low = u32::from_str_radix(low_hex, 16).ok()?;
        if (0xDC00..=0xDFFF).contains(&low) {
            let combined = 0x10000 + (((code - 0xD800) << 10) | (low - 0xDC00));
            let ch = char::from_u32(combined)?;
            *i = at + 6;
            return Some(ch);
        }
    }
    // A string may hold a surrogate alone (ECMA-262 §6.1.4), which is no `char`. The
    // character standing in for it is part of no identifier and of no refused name.
    let ch = match code {
        0xD800..=0xDFFF => char::REPLACEMENT_CHARACTER,
        _ => char::from_u32(code)?,
    };
    *i = at;
    Some(ch)
}

fn decode_string_escape(
    src: &str,
    bytes: &[u8],
    i: &mut usize,
    line: &mut usize,
) -> Result<Option<char>, &'static str> {
    if *i + 1 >= bytes.len() {
        return Err("unterminated escape sequence");
    }
    if let Some(lt) = line_terminator_len(bytes, *i + 1) {
        *i += 1 + lt;
        *line += 1;
        return Ok(None);
    }
    match bytes[*i + 1] {
        b'n' => {
            *i += 2;
            Ok(Some('\n'))
        }
        b'r' => {
            *i += 2;
            Ok(Some('\r'))
        }
        b't' => {
            *i += 2;
            Ok(Some('\t'))
        }
        b'b' => {
            *i += 2;
            Ok(Some('\u{0008}'))
        }
        b'f' => {
            *i += 2;
            Ok(Some('\u{000C}'))
        }
        b'v' => {
            *i += 2;
            Ok(Some('\u{000B}'))
        }
        b'0' => {
            if bytes.get(*i + 2).is_some_and(u8::is_ascii_digit) {
                return Err("octal escape sequence is build-refused");
            }
            *i += 2;
            Ok(Some('\0'))
        }
        b'1'..=b'9' => Err("octal escape sequence is build-refused"),
        b'x' => {
            if *i + 4 > bytes.len() {
                return Err("malformed hex string escape");
            }
            let hex = std::str::from_utf8(&bytes[*i + 2..*i + 4])
                .map_err(|_| "malformed hex string escape")?;
            let val = u8::from_str_radix(hex, 16).map_err(|_| "malformed hex string escape")?;
            *i += 4;
            Ok(Some(val as char))
        }
        b'u' => {
            let ch = decode_unicode_escape(bytes, i).ok_or("malformed unicode string escape")?;
            Ok(Some(ch))
        }
        _ => {
            let ch = src[*i + 1..]
                .chars()
                .next()
                .ok_or("unterminated escape sequence")?;
            *i += 1 + ch.len_utf8();
            Ok(Some(ch))
        }
    }
}

fn is_ident_start_char(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_' || ch == '$' || (!ch.is_ascii() && ch.is_alphabetic())
}

fn is_ident_continue_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
        || ch == '_'
        || ch == '$'
        || (!ch.is_ascii() && (ch.is_alphanumeric() || matches!(ch, '\u{200C}' | '\u{200D}')))
}

/// Scans a digit run with strict ECMA-262 numeric separator rules:
/// `_` may appear only between two valid digits (never leading, trailing, or doubled).
fn scan_digits_strict(
    bytes: &[u8],
    i: &mut usize,
    is_digit: impl Fn(u8) -> bool,
) -> Result<bool, ()> {
    let mut saw_digit = false;
    let mut prev_sep = false;
    while *i < bytes.len() {
        let c = bytes[*i];
        if is_digit(c) {
            saw_digit = true;
            prev_sep = false;
            *i += 1;
        } else if c == b'_' {
            if !saw_digit || prev_sep {
                return Err(());
            }
            prev_sep = true;
            *i += 1;
        } else {
            break;
        }
    }
    if prev_sep {
        return Err(());
    }
    Ok(saw_digit)
}

/// Strict ECMAScript reserved keywords that can precede an expression and can
/// NEVER be bare variable identifiers (contextual keywords `of`/`await`/`yield`
/// are handled separately and refused if immediately followed by `/`).
fn is_expr_prefix_keyword(id: &str) -> bool {
    matches!(
        id,
        "return"
            | "typeof"
            | "in"
            | "instanceof"
            | "case"
            | "throw"
            | "new"
            | "delete"
            | "void"
            | "else"
            | "do"
    )
}

fn is_ambiguous_slash_keyword(id: &str) -> bool {
    matches!(id, "of" | "await" | "yield")
}

fn prev_was_member_dot(tokens: &[Tok<'_>]) -> bool {
    tokens
        .len()
        .checked_sub(2)
        .is_some_and(|idx| matches!(tokens[idx].kind, TokKind::Dot | TokKind::OptDot))
}

/// Whether `++`/`--` after `tokens` is a postfix update (same line, expression-ending operand).
fn update_is_postfix(tokens: &[Tok<'_>], cur_line: usize) -> bool {
    let Some(tok) = tokens.last() else {
        return false;
    };
    if tok.line != cur_line {
        return false;
    }
    let after_dot = prev_was_member_dot(tokens);
    match &tok.kind {
        TokKind::Ident(id) => after_dot || !is_expr_prefix_keyword(id),
        TokKind::RParen | TokKind::RBracket | TokKind::PostfixUpdate => true,
        _ => false,
    }
}

/// Whether `/` starts a regex literal (vs division operator) given the preceding tokens.
fn regex_allowed_after(tokens: &[Tok<'_>]) -> bool {
    let Some(last) = tokens.last() else {
        return true;
    };
    let after_dot = prev_was_member_dot(tokens);
    match &last.kind {
        TokKind::Ident(id) => !after_dot && is_expr_prefix_keyword(id),
        TokKind::RParen
        | TokKind::RBracket
        | TokKind::RBrace
        | TokKind::Str(_)
        | TokKind::Num
        | TokKind::Regex
        | TokKind::TemplateEnd
        | TokKind::PostfixUpdate => false,
        TokKind::LParen
        | TokKind::ControlRParen
        | TokKind::LBracket
        | TokKind::LBrace
        | TokKind::Dot
        | TokKind::OptDot
        | TokKind::PrefixUpdate
        | TokKind::TemplateStart
        | TokKind::TemplateExprStart
        | TokKind::TemplateExprEnd
        | TokKind::Other(_) => true,
    }
}

pub(crate) fn tokenize<'a>(src: &'a str) -> Result<Vec<Tok<'a>>, Finding> {
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut line = 1usize;
    // A large source can be one literal or comment.
    let mut out: Vec<Tok<'a>> = Vec::with_capacity((bytes.len() / 6).min(16_384));
    let mut template_brace_depths: Vec<usize> = Vec::new();
    let mut paren_is_control_header: Vec<bool> = Vec::new();

    let scan_template_chunk = |i: &mut usize,
                               line: &mut usize,
                               start_line: usize,
                               out: &mut Vec<Tok<'a>>|
     -> Result<bool, Finding> {
        let start_pos = *i;
        let mut owned: Option<String> = None;
        while *i < bytes.len() {
            let c = bytes[*i];
            if c == b'\n' {
                *line += 1;
                if let Some(val) = owned.as_mut() {
                    val.push('\n');
                }
                *i += 1;
                continue;
            }
            if c == b'\r' || c == 0xE2 {
                if let Some(lt) = line_terminator_len(bytes, *i) {
                    let val = owned.get_or_insert_with(|| src[start_pos..*i].to_owned());
                    *line += 1;
                    val.push('\n');
                    *i += lt;
                    continue;
                }
            }
            if c == b'\\' {
                let val = owned.get_or_insert_with(|| src[start_pos..*i].to_owned());
                match decode_string_escape(src, bytes, i, line) {
                    Ok(Some(ch)) => val.push(ch),
                    Ok(None) => {}
                    Err(reason) => {
                        return Err(Finding {
                            symbol: "\\".into(),
                            line: *line,
                            byte_start: *i,
                            byte_end: (*i + 2).min(bytes.len()),
                            in_function: false,
                            shorthand_key: false,
                            disposition: Disposition::Refused,
                            reason,
                        });
                    }
                }
                continue;
            }
            if c == b'$' && *i + 1 < bytes.len() && bytes[*i + 1] == b'{' {
                let chunk = match owned {
                    Some(v) => Cow::Owned(v),
                    None => Cow::Borrowed(&src[start_pos..*i]),
                };
                out.push(Tok {
                    kind: TokKind::Str(chunk),
                    line: start_line,
                    start: start_pos,
                    end: *i,
                });
                out.push(Tok {
                    kind: TokKind::TemplateExprStart,
                    line: *line,
                    start: *i,
                    end: *i + 2,
                });
                *i += 2;
                return Ok(true);
            }
            if c == b'`' {
                let chunk = match owned {
                    Some(v) => Cow::Owned(v),
                    None => Cow::Borrowed(&src[start_pos..*i]),
                };
                out.push(Tok {
                    kind: TokKind::Str(chunk),
                    line: start_line,
                    start: start_pos,
                    end: *i,
                });
                out.push(Tok {
                    kind: TokKind::TemplateEnd,
                    line: *line,
                    start: *i,
                    end: *i + 1,
                });
                *i += 1;
                return Ok(false);
            }
            if c < 0x80 {
                if let Some(val) = owned.as_mut() {
                    val.push(c as char);
                }
                *i += 1;
            } else {
                let ch = src[*i..].chars().next().unwrap();
                if let Some(val) = owned.as_mut() {
                    val.push(ch);
                }
                *i += ch.len_utf8();
            }
        }
        Err(Finding {
            symbol: "`".into(),
            line: start_line,
            byte_start: start_pos,
            byte_end: bytes.len(),
            in_function: false,
            shorthand_key: false,
            disposition: Disposition::Refused,
            reason: "unterminated template literal (unknown syntax build-refused)",
        })
    };

    while i < bytes.len() {
        let b = bytes[i];
        if b == b' ' || b == b'\t' || b == 0x0B || b == 0x0C {
            i += 1;
            continue;
        }
        if b == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if b == b'\r' || b == 0xE2 {
            if let Some(lt) = line_terminator_len(bytes, i) {
                line += 1;
                i += lt;
                continue;
            }
        }
        // Line comment: terminates at ANY JS LineTerminator (\n, \r, U+2028, U+2029).
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() {
                let c = bytes[i];
                if c == b'\n' || c == b'\r' {
                    break;
                }
                if c < 0x80 {
                    i += 1;
                } else {
                    if line_terminator_len(bytes, i).is_some() {
                        break;
                    }
                    let ch = src[i..].chars().next().unwrap();
                    i += ch.len_utf8();
                }
            }
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            let start = i;
            let start_line = line;
            i += 2;
            let mut closed = false;
            while i + 1 < bytes.len() {
                let c = bytes[i];
                if c == b'*' && bytes[i + 1] == b'/' {
                    i += 2;
                    closed = true;
                    break;
                }
                if c == b'\n' {
                    line += 1;
                    i += 1;
                    continue;
                }
                if c == b'\r' || c == 0xE2 {
                    if let Some(lt) = line_terminator_len(bytes, i) {
                        line += 1;
                        i += lt;
                        continue;
                    }
                }
                if c < 0x80 {
                    i += 1;
                } else {
                    let ch = src[i..].chars().next().unwrap();
                    i += ch.len_utf8();
                }
            }
            if !closed {
                return Err(Finding {
                    symbol: "/*".into(),
                    line: start_line,
                    byte_start: start,
                    byte_end: bytes.len(),
                    in_function: false,
                    shorthand_key: false,
                    disposition: Disposition::Refused,
                    reason: "unterminated block comment (unknown syntax build-refused)",
                });
            }
            continue;
        }
        // Ambiguous `/` directly after a bare contextual keyword (`of`, `await`, `yield`)
        // or a closing brace (`}`): fail closed so neither regex-smuggling (`{} /"/; eval("2")`)
        // nor division-smuggling (`const of = 1; of / eval("2") / 1`, `x = {} / eval("2") / 1`)
        // can desynchronize tokenization.
        if b == b'/'
            && (matches!(out.last().map(|t| &t.kind), Some(TokKind::RBrace))
                || (!prev_was_member_dot(&out)
                    && matches!(out.last().map(|t| &t.kind), Some(TokKind::Ident(id)) if is_ambiguous_slash_keyword(id))))
        {
            return Err(Finding {
                symbol: "/".into(),
                line,
                byte_start: i,
                byte_end: i + 1,
                in_function: false,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason:
                    "ambiguous slash after contextual keyword or closing brace is build-refused",
            });
        }
        // Regex literal (disambiguated from division after postfix `++`/`--`, property names, and expression `)`).
        if b == b'/' && regex_allowed_after(&out) {
            let start = i;
            let start_line = line;
            i += 1;
            let mut in_class = false;
            let mut closed = false;
            while i < bytes.len() {
                if line_terminator_len(bytes, i).is_some() {
                    break;
                }
                let c = bytes[i];
                if c == b'\\' {
                    i += 1;
                    if i >= bytes.len() || line_terminator_len(bytes, i).is_some() {
                        break;
                    }
                    let ch = src[i..].chars().next().unwrap();
                    i += ch.len_utf8();
                    continue;
                }
                if c == b'[' {
                    in_class = true;
                    i += 1;
                    continue;
                }
                if c == b']' && in_class {
                    in_class = false;
                    i += 1;
                    continue;
                }
                if c == b'/' && !in_class {
                    i += 1;
                    closed = true;
                    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    break;
                }
                let ch = src[i..].chars().next().unwrap();
                i += ch.len_utf8();
            }
            if !closed {
                return Err(Finding {
                    symbol: "/".into(),
                    line: start_line,
                    byte_start: start,
                    byte_end: i,
                    in_function: false,
                    shorthand_key: false,
                    disposition: Disposition::Refused,
                    reason: "unterminated regex literal (unknown syntax build-refused)",
                });
            }
            out.push(Tok {
                kind: TokKind::Regex,
                line: start_line,
                start,
                end: i,
            });
            continue;
        }
        if b == b'`' {
            let start_line = line;
            out.push(Tok {
                kind: TokKind::TemplateStart,
                line,
                start: i,
                end: i + 1,
            });
            i += 1;
            if scan_template_chunk(&mut i, &mut line, start_line, &mut out)? {
                template_brace_depths.push(0);
            }
            continue;
        }
        if b == b'"' || b == b'\'' {
            let quote = b;
            let start = i;
            let start_line = line;
            i += 1;
            let content_start = i;
            let mut owned: Option<String> = None;
            let mut closed = false;
            while i < bytes.len() {
                let c = bytes[i];
                if c == quote {
                    let text = match owned {
                        Some(v) => Cow::Owned(v),
                        None => Cow::Borrowed(&src[content_start..i]),
                    };
                    i += 1;
                    out.push(Tok {
                        kind: TokKind::Str(text),
                        line: start_line,
                        start,
                        end: i,
                    });
                    closed = true;
                    break;
                }
                if c == b'\\' {
                    let val = owned.get_or_insert_with(|| src[content_start..i].to_owned());
                    match decode_string_escape(src, bytes, &mut i, &mut line) {
                        Ok(Some(ch)) => val.push(ch),
                        Ok(None) => {}
                        Err(reason) => {
                            return Err(Finding {
                                symbol: "\\".into(),
                                line,
                                byte_start: i,
                                byte_end: (i + 2).min(bytes.len()),
                                in_function: false,
                                shorthand_key: false,
                                disposition: Disposition::Refused,
                                reason,
                            });
                        }
                    }
                    continue;
                }
                if c == b'\n' || c == b'\r' {
                    break;
                }
                if c < 0x80 {
                    if let Some(val) = owned.as_mut() {
                        val.push(c as char);
                    }
                    i += 1;
                } else {
                    if line_terminator_len(bytes, i).is_some() {
                        break;
                    }
                    let ch = src[i..].chars().next().unwrap();
                    if let Some(val) = owned.as_mut() {
                        val.push(ch);
                    }
                    i += ch.len_utf8();
                }
            }
            if !closed {
                return Err(Finding {
                    symbol: (quote as char).to_string(),
                    line: start_line,
                    byte_start: start,
                    byte_end: bytes.len(),
                    in_function: false,
                    shorthand_key: false,
                    disposition: Disposition::Refused,
                    reason: "unterminated string literal (unknown syntax build-refused)",
                });
            }
            continue;
        }
        let leading_dot_num = b == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit);
        if b.is_ascii_digit() || leading_dot_num {
            let start = i;
            let bad_num = |end: usize, reason: &'static str| {
                let mut safe_end = end.min(bytes.len());
                while safe_end > start && !src.is_char_boundary(safe_end) {
                    safe_end -= 1;
                }
                Finding {
                    symbol: src[start..safe_end].into(),
                    line,
                    byte_start: start,
                    byte_end: safe_end,
                    in_function: false,
                    shorthand_key: false,
                    disposition: Disposition::Refused,
                    reason,
                }
            };
            if !leading_dot_num
                && b == b'0'
                && matches!(
                    bytes.get(i + 1),
                    Some(b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
                )
            {
                let radix_tag = bytes[i + 1].to_ascii_lowercase();
                i += 2;
                let got_digits = scan_digits_strict(bytes, &mut i, |c| match radix_tag {
                    b'x' => c.is_ascii_hexdigit(),
                    b'b' => matches!(c, b'0' | b'1'),
                    _ => matches!(c, b'0'..=b'7'),
                })
                .map_err(|()| bad_num(i, "malformed numeric separator in radix literal"))?;
                if !got_digits {
                    return Err(bad_num(i, "malformed radix numeric literal"));
                }
                if bytes.get(i) == Some(&b'n') {
                    i += 1;
                }
            } else {
                let mut saw_dot = false;
                if leading_dot_num {
                    saw_dot = true;
                    i += 1;
                    let got_frac = scan_digits_strict(bytes, &mut i, |c| c.is_ascii_digit())
                        .map_err(|()| {
                            bad_num(i, "malformed numeric separator in fractional literal")
                        })?;
                    if !got_frac {
                        return Err(bad_num(i, "malformed fractional numeric literal"));
                    }
                } else {
                    // Reject strict-mode forbidden leading-zero decimals (`01`, `08`, `0_1`, `00n`).
                    if b == b'0'
                        && bytes
                            .get(i + 1)
                            .is_some_and(|c| c.is_ascii_digit() || *c == b'_')
                    {
                        return Err(bad_num(
                            i + 2,
                            "leading-zero decimal literal is illegal in strict mode",
                        ));
                    }
                    let got_int = scan_digits_strict(bytes, &mut i, |c| c.is_ascii_digit())
                        .map_err(|()| {
                            bad_num(i, "malformed numeric separator in decimal literal")
                        })?;
                    if !got_int {
                        return Err(bad_num(i, "malformed decimal numeric literal"));
                    }
                    // Consume at most ONE decimal point (so `0..constructor` leaves the second `.`
                    // as a member-access `Dot` token instead of swallowing `.constructor`).
                    if bytes.get(i) == Some(&b'.') {
                        saw_dot = true;
                        i += 1;
                        scan_digits_strict(bytes, &mut i, |c| c.is_ascii_digit()).map_err(
                            |()| bad_num(i, "malformed numeric separator after decimal point"),
                        )?;
                    }
                }
                if matches!(bytes.get(i), Some(b'e' | b'E')) {
                    i += 1;
                    if matches!(bytes.get(i), Some(b'+' | b'-')) {
                        i += 1;
                    }
                    let got_exp = scan_digits_strict(bytes, &mut i, |c| c.is_ascii_digit())
                        .map_err(|()| bad_num(i, "malformed numeric separator in exponent"))?;
                    if !got_exp {
                        return Err(bad_num(i, "malformed exponent in numeric literal"));
                    }
                } else if bytes.get(i) == Some(&b'n') {
                    if saw_dot {
                        return Err(bad_num(
                            i + 1,
                            "BigInt suffix is illegal on decimal literal",
                        ));
                    }
                    i += 1;
                }
            }
            if let Some(next_ch) = src[i..].chars().next() {
                if is_ident_continue_char(next_ch) {
                    return Err(bad_num(
                        i + next_ch.len_utf8(),
                        "malformed numeric literal followed immediately by identifier or digit",
                    ));
                }
            }
            out.push(Tok {
                kind: TokKind::Num,
                line,
                start,
                end: i,
            });
            continue;
        }
        // Fast path: pure ASCII identifier without unicode escapes borrows `&src[start..i]`.
        if b.is_ascii_alphabetic() || b == b'_' || b == b'$' {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$')
            {
                i += 1;
            }
            if i >= bytes.len() || (bytes[i] < 0x80 && bytes[i] != b'\\') {
                out.push(Tok {
                    kind: TokKind::Ident(Cow::Borrowed(&src[start..i])),
                    line,
                    start,
                    end: i,
                });
                continue;
            }
            i = start;
        }
        let next_ch = if b < 0x80 {
            b as char
        } else {
            src[i..].chars().next().unwrap()
        };
        if is_ident_start_char(next_ch)
            || (b == b'\\' && i + 1 < bytes.len() && bytes[i + 1] == b'u')
        {
            let start = i;
            let mut name = String::new();
            while i < bytes.len() {
                let ch = src[i..].chars().next().unwrap();
                if is_ident_continue_char(ch) {
                    name.push(ch);
                    i += ch.len_utf8();
                } else if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1] == b'u' {
                    let esc_start = i;
                    let Some(esc) = decode_unicode_escape(bytes, &mut i) else {
                        return Err(Finding {
                            symbol: "\\u".into(),
                            line,
                            byte_start: start,
                            byte_end: (esc_start + 2).min(bytes.len()),
                            in_function: false,
                            shorthand_key: false,
                            disposition: Disposition::Refused,
                            reason: "malformed unicode identifier escape",
                        });
                    };
                    let valid_ident_char = if name.is_empty() {
                        is_ident_start_char(esc)
                    } else {
                        is_ident_continue_char(esc)
                    };
                    if !valid_ident_char {
                        return Err(Finding {
                            symbol: src[esc_start..i].into(),
                            line,
                            byte_start: esc_start,
                            byte_end: i,
                            in_function: false,
                            shorthand_key: false,
                            disposition: Disposition::Refused,
                            reason:
                                "unicode escape in identifier is not a valid identifier character",
                        });
                    }
                    name.push(esc);
                } else {
                    break;
                }
            }
            out.push(Tok {
                kind: TokKind::Ident(Cow::Owned(name)),
                line,
                start,
                end: i,
            });
            continue;
        }
        // Postfix vs prefix `++` and `--` so `n++ / eval("2") / 1` lexes `/` as division.
        if (b == b'+' && bytes.get(i + 1) == Some(&b'+'))
            || (b == b'-' && bytes.get(i + 1) == Some(&b'-'))
        {
            let kind = if update_is_postfix(&out, line) {
                TokKind::PostfixUpdate
            } else {
                TokKind::PrefixUpdate
            };
            out.push(Tok {
                kind,
                line,
                start: i,
                end: i + 2,
            });
            i += 2;
            continue;
        }
        if b == b'(' {
            let is_ctrl = !prev_was_member_dot(&out)
                && matches!(
                    out.last().map(|t| &t.kind),
                    Some(TokKind::Ident(id)) if matches!(id.as_ref(), "if" | "while" | "for" | "with")
                );
            paren_is_control_header.push(is_ctrl);
            out.push(Tok {
                kind: TokKind::LParen,
                line,
                start: i,
                end: i + 1,
            });
            i += 1;
            continue;
        }
        if b == b')' {
            let kind = if paren_is_control_header.pop() == Some(true) {
                TokKind::ControlRParen
            } else {
                TokKind::RParen
            };
            out.push(Tok {
                kind,
                line,
                start: i,
                end: i + 1,
            });
            i += 1;
            continue;
        }
        if b == b'{' {
            if let Some(depth) = template_brace_depths.last_mut() {
                *depth += 1;
            }
            out.push(Tok {
                kind: TokKind::LBrace,
                line,
                start: i,
                end: i + 1,
            });
            i += 1;
            continue;
        }
        if b == b'}' {
            if let Some(depth) = template_brace_depths.last_mut() {
                if *depth == 0 {
                    template_brace_depths.pop();
                    out.push(Tok {
                        kind: TokKind::TemplateExprEnd,
                        line,
                        start: i,
                        end: i + 1,
                    });
                    let start_line = line;
                    i += 1;
                    if scan_template_chunk(&mut i, &mut line, start_line, &mut out)? {
                        template_brace_depths.push(0);
                    }
                    continue;
                }
                *depth -= 1;
            }
            out.push(Tok {
                kind: TokKind::RBrace,
                line,
                start: i,
                end: i + 1,
            });
            i += 1;
            continue;
        }
        if b == b'?'
            && bytes.get(i + 1) == Some(&b'.')
            && !bytes.get(i + 2).is_some_and(u8::is_ascii_digit)
        {
            out.push(Tok {
                kind: TokKind::OptDot,
                line,
                start: i,
                end: i + 2,
            });
            i += 2;
            continue;
        }
        if b < 0x80 {
            let kind = match b {
                b'[' => TokKind::LBracket,
                b']' => TokKind::RBracket,
                b'.' => TokKind::Dot,
                other => TokKind::Other(other as char),
            };
            out.push(Tok {
                kind,
                line,
                start: i,
                end: i + 1,
            });
            i += 1;
            continue;
        }
        let ch = src[i..].chars().next().unwrap();
        let len = ch.len_utf8();
        return Err(Finding {
            symbol: ch.to_string(),
            line,
            byte_start: i,
            byte_end: i + len,
            in_function: false,
            shorthand_key: false,
            disposition: Disposition::Refused,
            reason: "unsupported non-ASCII token outside string/comment is build-refused",
        });
    }
    if !template_brace_depths.is_empty() {
        return Err(Finding {
            symbol: "${".into(),
            line,
            byte_start: bytes.len(),
            byte_end: bytes.len(),
            in_function: false,
            shorthand_key: false,
            disposition: Disposition::Refused,
            reason: "unterminated template interpolation",
        });
    }
    Ok(out)
}
