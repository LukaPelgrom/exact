//! UAX #14. One token represents a base and its LB9 suffix.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_text_tables::{
    east_asian_width, is_extended_pictographic, is_mn_or_mc, is_pi_or_pf, is_unassigned_cn,
    line_break_class, EastAsianWidth as Width, LineBreakClass as C,
};
use C::*;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Token {
    class: C,
    ch: char,
    zwj_end: bool,
}
pub(super) const ASCII_LINE_BREAK: [C; 128] = [
    CM, CM, CM, CM, CM, CM, CM, CM, CM, BA, LF, BK, BK, CR, CM, CM, // 0x00..=0x0F
    CM, CM, CM, CM, CM, CM, CM, CM, CM, CM, CM, CM, CM, CM, CM, CM, // 0x10..=0x1F
    SP, EX, QU, AL, PR, PO, AL, QU, OP, CP, AL, PR, IS, HY, IS, SY, // 0x20..=0x2F
    NU, NU, NU, NU, NU, NU, NU, NU, NU, NU, IS, IS, AL, AL, AL, EX, // 0x30..=0x3F
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, // 0x40..=0x4F
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, OP, PR, CP, AL, AL, // 0x50..=0x5F
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, // 0x60..=0x6F
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, OP, BA, CL, AL, CM, // 0x70..=0x7F
];

impl Token {
    #[inline]
    fn east(self) -> bool {
        !self.ch.is_ascii() && matches!(east_asian_width(self.ch), Width::W | Width::F | Width::H)
    }
    #[inline]
    fn initial_quote(self) -> bool {
        !self.ch.is_ascii()
            && is_pi_or_pf(self.ch)
            && "«‘‛“‟‹\u{2e02}\u{2e04}\u{2e09}\u{2e0c}\u{2e1c}\u{2e20}".contains(self.ch)
    }
    #[inline]
    fn final_quote(self) -> bool {
        !self.ch.is_ascii() && is_pi_or_pf(self.ch) && !self.initial_quote()
    }
    #[inline]
    fn aksara(self) -> bool {
        matches!(self.class, AK | AS) || self.ch == '◌'
    }
}
pub fn mandatory(c: C) -> bool {
    matches!(c, BK | CR | LF | NL)
}
fn raw_class(ch: char) -> C {
    ASCII_LINE_BREAK
        .get(ch as usize)
        .copied()
        .unwrap_or_else(|| line_break_class(ch))
}
fn push_token(
    out_last: Option<&mut (usize, Token)>,
    offset: usize,
    mut ch: char,
    strict: &impl Fn(usize) -> bool,
) -> Option<(usize, Token)> {
    let raw = raw_class(ch);
    let class = match raw {
        AI | SG | XX => AL,
        SA if is_mn_or_mc(ch) => CM,
        SA => AL,
        CJ if strict(offset) => NS,
        CJ => ID,
        c => c,
    };
    if matches!(class, CM | ZWJ) {
        if let Some((_, prev)) = out_last {
            if !mandatory(prev.class) && !matches!(prev.class, SP | ZW) {
                prev.zwj_end = raw == ZWJ;
                return None;
            }
        }
        ch = 'A';
    }
    Some((
        offset,
        Token {
            class: if matches!(class, CM | ZWJ) { AL } else { class },
            ch,
            zwj_end: raw == ZWJ,
        },
    ))
}

// LB25 needs the next two tokens. A fourth keeps LB9 suffixes from
// changing any of the three while a break decision reads them.
const EMPTY_TOK: (usize, Token) = (
    0,
    Token {
        class: AL,
        ch: 'A',
        zwj_end: false,
    },
);
struct TokenStream<'a, F> {
    chars: core::str::CharIndices<'a>,
    strict: F,
    buf: [(usize, Token); 4],
    head: usize,
    len: usize,
}
impl<'a, F: Fn(usize) -> bool> TokenStream<'a, F> {
    fn new(text: &'a str, strict: F) -> Self {
        Self {
            chars: text.char_indices(),
            strict,
            buf: [EMPTY_TOK; 4],
            head: 0,
            len: 0,
        }
    }
    #[inline]
    fn get(&self, off: usize) -> Option<(usize, Token)> {
        (off < self.len).then(|| self.buf[(self.head + off) & 3])
    }
    #[inline]
    fn pop(&mut self) -> (usize, Token) {
        let item = self.buf[self.head];
        (self.head, self.len) = ((self.head + 1) & 3, self.len - 1);
        item
    }
    #[inline]
    fn step(&mut self) -> bool {
        let Some((offset, ch)) = self.chars.next() else {
            return false;
        };
        let last = (self.len > 0).then(|| &mut self.buf[(self.head + self.len - 1) & 3]);
        if let Some(tok) = push_token(last, offset, ch, &self.strict) {
            self.buf[(self.head + self.len) & 3] = tok;
            self.len += 1;
        }
        true
    }
    async fn fill(&mut self, work: &mut crate::work::Work) {
        while self.len < self.buf.len() && self.step() {
            charge!(work);
        }
    }
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BreakState {
    last: Option<Token>,
    before: Option<Token>,
    non_space: Option<C>,
    initial_quote_after_prefix: bool,
    numeric: bool,
    numeric_close: bool,
    ri_odd: bool,
}
#[inline(always)]
fn ascii_token(b: u8) -> Token {
    Token {
        class: ASCII_LINE_BREAK[b as usize],
        ch: b as char,
        zwj_end: false,
    }
}

// LB9 can attach an ASCII control to the preceding token.
async fn is_plain_ascii_tokens(bytes: &[u8], work: &mut crate::work::Work) -> bool {
    for chunk in bytes.chunks(256) {
        charge_chunk!(work, chunk.len());
        if chunk
            .iter()
            .any(|&b| (b < 0x20 && !(9..=13).contains(&b)) || b == 0x7f)
        {
            return false;
        }
    }
    true
}

impl BreakState {
    #[inline(always)]
    fn push_kind<const ASCII: bool>(&mut self, t: Token) {
        let c = t.class;
        if c != SP {
            self.initial_quote_after_prefix = !ASCII
                && t.initial_quote()
                && self.last.is_none_or(|p| {
                    mandatory(p.class) || matches!(p.class, OP | QU | GL | SP | ZW)
                });
            self.non_space = Some(c);
        }
        self.numeric_close = matches!(c, CL | CP) && self.numeric;
        self.numeric = c == NU || (self.numeric && matches!(c, SY | IS));
        self.ri_odd = !ASCII && c == RI && !self.ri_odd;
        self.before = self.last;
        self.last = Some(t);
    }
    #[inline]
    fn push(&mut self, t: Token) {
        self.push_kind::<false>(t);
    }
    #[inline]
    fn allows(self, right: Token, next: Option<Token>, after_next: Option<Token>) -> bool {
        let Some(left) = self.last else { return false };
        let (a, b) = (left.class, right.class);
        let (prev, n) = (self.before.map(|t| t.class), next.map(|t| t.class));
        if a == CR && b == LF {
            return false;
        }
        if mandatory(a) {
            return true;
        }
        if mandatory(b) || matches!(b, SP | ZW) {
            return false;
        }
        if self.non_space == Some(ZW) {
            return true;
        }
        if left.zwj_end
            || a == WJ
            || b == WJ
            || a == GL
            || (b == GL && !matches!(a, SP | HY | HH))
            || matches!(b, CL | CP | EX | SY)
            || self.non_space == Some(OP)
            || self.initial_quote_after_prefix
            || (b == QU
                && right.final_quote()
                && n.is_none_or(|c| {
                    mandatory(c) || matches!(c, SP | GL | WJ | CL | QU | CP | EX | IS | SY | ZW)
                }))
        {
            return false;
        }
        if a == SP && b == IS && n == Some(NU) {
            return true;
        }
        if b == IS
            || (matches!(self.non_space, Some(CL | CP)) && b == NS)
            || (self.non_space == Some(B2) && b == B2)
        {
            return false;
        }
        if a == SP {
            return true;
        }
        if b == QU && (!right.initial_quote() || !left.east() || !next.is_some_and(Token::east))
            || a == QU
                && (!left.final_quote() || !right.east() || !self.before.is_some_and(Token::east))
        {
            return false;
        }
        if matches!(a, CB) || matches!(b, CB) {
            return true;
        }
        if (matches!(a, HY | HH)
            && matches!(b, AL | HL)
            && prev.is_none_or(|p| mandatory(p) || matches!(p, SP | ZW | CB | GL)))
            || matches!(b, BA | HH | HY | NS | IN)
            || a == BB
            || (prev == Some(HL) && matches!(a, HY | HH) && b != HL)
            || (a == SY && b == HL)
        {
            return false;
        }
        if matches!(
            (a, b),
            (AL | HL, AL | HL | NU)
                | (NU, AL | HL)
                | (PR, ID | EB | EM)
                | (ID | EB | EM, PO)
                | (PR | PO, AL | HL)
                | (AL | HL, PR | PO)
                | (JL, JL | JV | H2 | H3)
                | (JV | H2, JV | JT)
                | (JT | H3, JT)
                | (JL | JV | JT | H2 | H3, PO)
                | (PR, JL | JV | JT | H2 | H3)
                | (IS, AL | HL)
        ) || ((self.numeric || self.numeric_close) && matches!(b, PO | PR))
            || (self.numeric && b == NU)
            || (matches!(a, HY | IS | PO | PR) && b == NU)
            || (matches!(a, PO | PR)
                && b == OP
                && (n == Some(NU) || n == Some(IS) && after_next.is_some_and(|t| t.class == NU)))
        {
            return false;
        }
        if (a == AP && right.aksara())
            || (left.aksara() && matches!(b, VF | VI))
            || (a == VI && self.before.is_some_and(Token::aksara) && (b == AK || right.ch == '◌'))
            || (left.aksara() && right.aksara() && n == Some(VF))
            || (matches!(a, AL | HL | NU) && b == OP && !right.east())
            || (a == CP && !left.east() && matches!(b, AL | HL | NU))
            || (self.ri_odd && b == RI)
        {
            return false;
        }
        !(b == EM && (a == EB || is_unassigned_cn(left.ch) && is_extended_pictographic(left.ch)))
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Opportunity {
    pub byte: usize,
    pub forced: bool,
    pub after_lookahead: BreakState,
    pub state: BreakState,
}
/// Resume before the token at the checkpoint. Offsets in the result are relative to the suffix.
pub fn opportunities(text: &str, mut state: BreakState) -> Vec<Opportunity> {
    let mut stream = TokenStream::new(text, |_| true);
    let mut out = Vec::new();
    let push = |out: &mut Vec<Opportunity>, byte, state: BreakState, after_lookahead| {
        let forced = state.last.is_some_and(|v| mandatory(v.class));
        out.push(Opportunity {
            after_lookahead,
            byte,
            forced,
            state,
        });
    };
    loop {
        while stream.len < stream.buf.len() && stream.step() {}
        let Some((byte, t)) = stream.get(0) else {
            break;
        };
        if state.allows(t, stream.get(1).map(|p| p.1), stream.get(2).map(|p| p.1)) {
            if out.is_empty() {
                out.reserve(((text.len() - byte) / 6 + 2).min(512));
            }
            let mut after = state;
            after.push(t);
            push(&mut out, byte, state, after);
        }
        state.push(t);
        stream.pop();
    }
    push(&mut out, text.len(), state, state);
    out
}
pub fn boundaries(text: &str) -> Vec<usize> {
    opportunities(text, BreakState::default())
        .into_iter()
        .map(|p| p.byte)
        .collect()
}

mod css;
pub use css::*;

#[cfg(test)]
#[path = "linebreak/ascii_tests.rs"]
mod ascii_tests;
