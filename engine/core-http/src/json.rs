use alloc::{string::String, vec::Vec};
use core::iter::Peekable;
use exact_core::{
    codec::WireKind,
    keyed::Scalar,
    CoreFault::{self, MalformedRecord as Bad},
};

pub struct Json<I: Iterator<Item = u8>> {
    input: Peekable<I>,
    token_limit: usize,
    #[cfg(debug_assertions)]
    pub bytes: u64,
    #[cfg(test)]
    pub peak_token_capacity: usize,
    #[cfg(test)]
    pub seed_input_sized_token: bool,
}
impl<I: Iterator<Item = u8>> Json<I> {
    pub fn new(input: I, token_limit: usize) -> Self {
        Self {
            input: input.peekable(),
            token_limit,
            #[cfg(debug_assertions)]
            bytes: 0,
            #[cfg(test)]
            peak_token_capacity: 0,
            #[cfg(test)]
            seed_input_sized_token: false,
        }
    }
    fn count_byte(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.bytes += 1;
        }
    }
    pub fn next(&mut self) -> Result<u8, CoreFault> {
        let b = self.input.next().ok_or(Bad)?;
        self.count_byte();
        Ok(b)
    }
    pub fn peek(&mut self) -> Option<u8> {
        self.input.peek().copied()
    }
    pub fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\r' | b'\n' | b'\t')) {
            self.input.next();
            self.count_byte();
        }
    }
    pub fn take(&mut self, b: u8) -> bool {
        self.space();
        self.peek() == Some(b) && self.next().is_ok()
    }
    pub fn expect(&mut self, b: u8) -> Result<(), CoreFault> {
        self.take(b).then_some(()).ok_or(Bad)
    }
    pub fn literal(&mut self, tail: &[u8]) -> Result<(), CoreFault> {
        tail.iter()
            .try_for_each(|&b| (self.next()? == b).then_some(()).ok_or(Bad))
    }
    fn token_byte(&mut self, left: &mut usize) -> Result<u8, CoreFault> {
        *left = left.checked_sub(1).ok_or(CoreFault::BudgetExceeded)?;
        self.next()
    }
    fn hex(&mut self, left: &mut usize) -> Result<u16, CoreFault> {
        let mut n = 0;
        for _ in 0..4 {
            n = n * 16 + char::from(self.token_byte(left)?).to_digit(16).ok_or(Bad)? as u16;
        }
        Ok(n)
    }
    fn unicode_escape(&mut self, left: &mut usize) -> Result<char, CoreFault> {
        let high = self.hex(left)?;
        let cp = if (0xd800..0xdc00).contains(&high) {
            if self.token_byte(left)? != b'\\' || self.token_byte(left)? != b'u' {
                return Err(Bad);
            }
            let low = self.hex(left)?;
            if !(0xdc00..0xe000).contains(&low) {
                return Err(Bad);
            }
            0x10000 + (u32::from(high - 0xd800) << 10) + u32::from(low - 0xdc00)
        } else {
            high.into()
        };
        char::from_u32(cp).ok_or(Bad)
    }
    /// One string token, validated and unescaped, handed to `emit` in pieces: each run of
    /// plain ASCII as one piece, each escape and each multibyte character as its own. A
    /// failure is reported after the run before it is emitted, so `emit`'s own refusal of
    /// an earlier byte comes first, as when every character was a piece.
    pub fn string<F: FnMut(&str) -> Result<(), CoreFault>>(
        &mut self,
        mut emit: F,
    ) -> Result<(), CoreFault> {
        self.expect(b'"')?;
        let mut left = self.token_limit - 1;
        let mut run = [0u8; 64];
        let mut held = 0;
        let flush = |emit: &mut F, run: &[u8], held: &mut usize| -> Result<(), CoreFault> {
            if *held > 0 {
                emit(core::str::from_utf8(&run[..*held]).map_err(|_| Bad)?)?;
                *held = 0;
            }
            Ok(())
        };
        loop {
            let first = match self.token_byte(&mut left) {
                Ok(b) => b,
                Err(e) => {
                    flush(&mut emit, &run, &mut held)?;
                    return Err(e);
                }
            };
            if (32..=127).contains(&first) && first != b'"' && first != b'\\' {
                run[held] = first;
                held += 1;
                if held == run.len() {
                    flush(&mut emit, &run, &mut held)?;
                }
                continue;
            }
            flush(&mut emit, &run, &mut held)?;
            let mut bytes = [0; 4];
            match first {
                b'"' => return Ok(()),
                b'\\' => {
                    let ch = match self.token_byte(&mut left)? {
                        b @ (b'"' | b'/' | b'\\') => char::from(b),
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' => '\u{0008}',
                        b'f' => '\u{000c}',
                        b'u' => self.unicode_escape(&mut left)?,
                        _ => return Err(Bad),
                    };
                    emit(ch.encode_utf8(&mut bytes))?;
                }
                0..=31 => return Err(Bad),
                _ => {
                    let width = match first {
                        0xc2..=0xdf => 2,
                        0xe0..=0xef => 3,
                        0xf0..=0xf4 => 4,
                        _ => return Err(Bad),
                    };
                    bytes[0] = first;
                    for b in &mut bytes[1..width] {
                        *b = self.token_byte(&mut left)?;
                    }
                    emit(core::str::from_utf8(&bytes[..width]).map_err(|_| Bad)?)?;
                }
            }
        }
    }
    /// Which of `names` the member name at the cursor is; a name longer than `max` is none.
    pub fn name(&mut self, names: &[&str], max: usize) -> Result<Option<usize>, CoreFault> {
        let mut short = [0u8; 64];
        let mut name = String::new();
        let (mut len, mut fits) = (0, true);
        let result = self.string(|part| {
            fits &= part.len() <= max - len;
            if !fits {
                return Ok(());
            }
            if max <= short.len() {
                short[len..len + part.len()].copy_from_slice(part.as_bytes());
            } else {
                name.try_reserve(part.len())?;
                name.push_str(part);
            }
            len += part.len();
            Ok(())
        });
        #[cfg(test)]
        self.observe_token_capacity(name.capacity());
        result?;
        let read = if max <= short.len() {
            &short[..len]
        } else {
            name.as_bytes()
        };
        Ok(fits
            .then(|| names.iter().position(|&n| n.as_bytes() == read))
            .flatten())
    }
    pub fn string_bounded(&mut self, max: usize) -> Result<String, CoreFault> {
        let mut out = String::new();
        self.string_into(max, &mut out)?;
        Ok(out)
    }
    pub(crate) fn string_into(&mut self, max: usize, out: &mut String) -> Result<(), CoreFault> {
        let result = self.string(|part| {
            if part.len() > max - out.len() {
                return Err(Bad);
            }
            out.try_reserve(part.len())?;
            out.push_str(part);
            Ok(())
        });
        #[cfg(test)]
        self.observe_token_capacity(out.capacity());
        result
    }
    fn digits(
        &mut self,
        left: &mut usize,
        mut digit: impl FnMut(u8) -> Result<(), CoreFault>,
    ) -> Result<(), CoreFault> {
        if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
            return Err(Bad);
        }
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            digit(self.token_byte(left)? - b'0')?;
        }
        Ok(())
    }
    /// Scale the decimal mantissa exactly. Integers above 2^53 retain every digit.
    fn number(&mut self, typed: bool) -> Result<i64, CoreFault> {
        let mut spill = Vec::new();
        #[cfg(test)]
        if self.seed_input_sized_token {
            spill.try_reserve_exact(self.input.size_hint().1.unwrap())?;
        }
        let result = self.number_with(typed, &mut spill);
        #[cfg(test)]
        self.observe_token_capacity(spill.capacity());
        result
    }
    #[cfg(test)]
    fn observe_token_capacity(&mut self, allocated: usize) {
        // Each token buffer grows monotonically until the token ends or refuses.
        self.peak_token_capacity = self.peak_token_capacity.max(allocated);
    }
    fn number_with(&mut self, typed: bool, spill: &mut Vec<u8>) -> Result<i64, CoreFault> {
        let mut left = self.token_limit;
        let negative = self.peek() == Some(b'-');
        if negative {
            self.token_byte(&mut left)?;
        }
        let mut inline = [0u8; 32];
        let mut inline_len = 0usize;
        let mut push = |digit| {
            if !typed {
                return Ok(());
            }
            if spill.is_empty() {
                if inline_len < inline.len() {
                    inline[inline_len] = digit;
                    inline_len += 1;
                    return Ok(());
                }
                spill.try_reserve(inline.len() * 2)?;
                spill.extend_from_slice(&inline[..inline_len]);
            }
            spill.try_reserve(1)?;
            spill.push(digit);
            Ok(())
        };
        if self.peek() == Some(b'0') {
            self.token_byte(&mut left)?;
            push(0)?;
        } else {
            self.digits(&mut left, &mut push)?;
        }
        let integer = self.token_limit - left;
        let fraction = if self.peek() == Some(b'.') {
            self.token_byte(&mut left)?;
            self.digits(&mut left, push)?;
            self.token_limit - left - integer - 1
        } else {
            0
        };
        let mut exp = 0i64;
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.token_byte(&mut left)?;
            let minus = self.peek() == Some(b'-');
            if matches!(self.peek(), Some(b'-' | b'+')) {
                self.token_byte(&mut left)?;
            }
            self.digits(&mut left, |digit| {
                if typed {
                    exp = exp.saturating_mul(10).saturating_add(digit.into());
                }
                Ok(())
            })?;
            if minus {
                exp = -exp;
            }
        }
        if !typed {
            return Ok(0);
        }
        let mut slice = if spill.is_empty() {
            &inline[..inline_len]
        } else {
            spill.as_slice()
        };
        // Every 18-digit magnitude fits in i64, with either sign.
        if fraction == 0 && exp == 0 && slice.len() <= 18 {
            let n = slice.iter().fold(0i64, |n, &d| n * 10 + i64::from(d));
            return Ok(if negative { -n } else { n });
        }
        if slice.iter().all(|&d| d == 0) {
            return Ok(0);
        }
        let scale = exp.saturating_sub(i64::try_from(fraction).map_err(|_| Bad)?);
        if scale > 19 {
            return Err(Bad);
        }
        if scale < 0 {
            let drop = usize::try_from(scale.unsigned_abs()).map_err(|_| Bad)?;
            let keep = slice.len().checked_sub(drop).ok_or(Bad)?;
            if slice[keep..].iter().any(|&d| d != 0) {
                return Err(Bad);
            }
            slice = &slice[..keep];
        }
        let mut n = 0i64;
        for d in slice
            .iter()
            .copied()
            .chain(core::iter::repeat_n(0, scale.max(0) as usize))
        {
            let d = i64::from(d);
            n = n
                .checked_mul(10)
                .and_then(|v| v.checked_add(if negative { -d } else { d }))
                .ok_or(Bad)?;
        }
        Ok(n)
    }
    pub fn value(&mut self, kind: WireKind, max_len: u32) -> Result<Scalar, CoreFault> {
        self.space();
        Ok(match kind {
            WireKind::U32 => Scalar::U32(u32::try_from(self.number(true)?).map_err(|_| Bad)?),
            WireKind::I64 => Scalar::I64(self.number(true)?),
            WireKind::Utf8 => Scalar::Utf8(self.string_bounded(max_len as usize)?),
            WireKind::Bool => {
                let t = self.peek() == Some(b't');
                self.literal(if t { b"true" } else { b"false" })?;
                Scalar::Bool(t)
            }
            WireKind::Null => {
                self.literal(b"null")?;
                Scalar::Null
            }
            WireKind::Bytes => {
                self.expect(b'[')?;
                let mut bytes = Vec::new();
                if !self.take(b']') {
                    loop {
                        self.space();
                        if bytes.len() >= max_len as usize {
                            return Err(Bad);
                        }
                        let byte = u8::try_from(self.number(true)?).map_err(|_| Bad)?;
                        bytes.try_reserve(1)?;
                        bytes.push(byte);
                        if self.take(b']') {
                            break;
                        }
                        self.expect(b',')?;
                    }
                }
                Scalar::Bytes(bytes)
            }
        })
    }
    pub fn skip(&mut self, depth: u8) -> Result<(), CoreFault> {
        if depth >= 64 {
            return Err(CoreFault::DepthBudgetExceeded);
        }
        self.space();
        match self.peek().ok_or(Bad)? {
            b'"' => self.string(|_| Ok(()))?,
            b'[' | b'{' => {
                let object = self.next()? == b'{';
                let close = if object { b'}' } else { b']' };
                if !self.take(close) {
                    loop {
                        if object {
                            self.string(|_| Ok(()))?;
                            self.expect(b':')?
                        }
                        self.skip(depth + 1)?;
                        if self.take(close) {
                            break;
                        }
                        self.expect(b',')?;
                    }
                }
            }
            b'n' => self.literal(b"null")?,
            b't' => self.literal(b"true")?,
            b'f' => self.literal(b"false")?,
            _ => {
                self.number(false)?;
            }
        }
        Ok(())
    }
}
