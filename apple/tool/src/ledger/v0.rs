//! The crates a v0-mangled Rust symbol names, each by the part it has in the name: the
//! crate whose source defines the item, the crates whose functions or closures the item
//! is instantiated over, the crates whose types it only names, and the crate that
//! instantiated a generic. The name is read by its grammar, so a crate root is found
//! where a path has one and nowhere else.

type Hit = (&'static str, &'static str);

/// Classifies a v0 symbol (`__R…`) without allocating: `None` on grammar failure,
/// `Some(hit)` with `(0 = defined, 1 = over, 2 = types)`.
pub(super) fn classify<F: Fn(&str) -> Option<Hit>>(
    symbol: &str,
    match_crate: F,
) -> Option<Option<(usize, Hit)>> {
    let mangled = symbol.strip_prefix("__R")?;
    let end = mangled.find(['.', '$']).unwrap_or(mangled.len());
    let mut reader = Reader {
        text: &mangled[..end],
        at: 0,
        depth: 0,
        defined: None,
        over: None,
        types: None,
        match_crate,
    };
    reader.at = reader.text.bytes().take_while(u8::is_ascii_digit).count();
    reader.path(Part::Defines)?;
    if reader.at < reader.text.len() {
        reader.crate_root()?;
    }
    let defined = reader.defined?;
    (reader.at == reader.text.len()).then(|| {
        (reader.match_crate)(defined)
            .map(|k| (0, k))
            .or_else(|| reader.over.map(|k| (1, k)))
            .or_else(|| reader.types.map(|k| (2, k)))
    })
}

/// The part a path has where it stands in a name.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    /// The item itself, or the impl or trait that holds it.
    Defines,
    /// A generic argument or self type: a function or closure there is code the item
    /// is instantiated over; anything else is a type it names.
    Argument,
    /// An impl's trait, a signature or a bound: named only.
    Names,
}

struct Reader<'a, F> {
    text: &'a str,
    at: usize,
    depth: u32,
    defined: Option<&'a str>,
    over: Option<Hit>,
    types: Option<Hit>,
    match_crate: F,
}

impl<'a, F: Fn(&str) -> Option<Hit>> Reader<'a, F> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.at += 1;
        Some(byte)
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        self.at += usize::from(found);
        found
    }

    fn expect(&mut self, byte: u8) -> Option<()> {
        self.eat(byte).then_some(())
    }

    /// `{digit|letter} "_"`: zero is `_` alone, and any other value is written one less.
    fn base62(&mut self) -> Option<u64> {
        if self.eat(b'_') {
            return Some(0);
        }
        let mut value = 0u64;
        loop {
            let digit = match self.next()? {
                b'_' => return value.checked_add(1),
                byte @ b'0'..=b'9' => byte - b'0',
                byte @ b'a'..=b'z' => byte - b'a' + 10,
                byte @ b'A'..=b'Z' => byte - b'A' + 36,
                _ => return None,
            };
            value = value.checked_mul(62)?.checked_add(u64::from(digit))?;
        }
    }

    /// `["s" base-62] ["u"] decimal ["_"] bytes`: the bytes.
    fn identifier(&mut self) -> Option<&'a str> {
        if self.eat(b's') {
            self.base62()?;
        }
        self.eat(b'u');
        // A decimal number is `0` alone or starts with another digit, so an empty name
        // (a closure's) ends at its `0` whatever follows.
        let digits = match self.peek()? {
            b'0' => 1,
            _ => self.text[self.at..]
                .bytes()
                .take_while(u8::is_ascii_digit)
                .count(),
        };
        let length: usize = self.text[self.at..self.at + digits].parse().ok()?;
        self.at += digits;
        self.eat(b'_');
        let name = self.text.get(self.at..self.at + length)?;
        self.at += length;
        Some(name)
    }

    /// Read at an earlier place in the name, then go on after the reference.
    fn back<T>(&mut self, read: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let start = self.at - 1;
        let to = usize::try_from(self.base62()?).ok()?;
        if to >= start || self.depth >= 64 {
            return None;
        }
        let after = std::mem::replace(&mut self.at, to);
        self.depth += 1;
        let out = read(self);
        self.depth -= 1;
        self.at = after;
        out
    }

    /// A crate root standing alone, written out or as a reference to an earlier one.
    fn crate_root(&mut self) -> Option<&'a str> {
        match self.next()? {
            b'C' => self.identifier(),
            b'B' => self.back(Self::crate_root),
            _ => None,
        }
    }

    fn root(&mut self, name: &'a str, part: Part, code: bool) {
        match part {
            Part::Defines => self.defined = Some(name),
            Part::Argument if code => self.over = self.over.or_else(|| (self.match_crate)(name)),
            Part::Argument | Part::Names => {
                self.types = self.types.or_else(|| (self.match_crate)(name));
            }
        }
    }

    fn path(&mut self, part: Part) -> Option<()> {
        self.path_of(part, None)
    }

    /// A path. Its last name's namespace says whether it is code, and `code` carries that
    /// inward to the root once it is known.
    fn path_of(&mut self, part: Part, code: Option<bool>) -> Option<()> {
        match self.next()? {
            b'C' => {
                let name = self.identifier()?;
                self.root(name, part, code.unwrap_or(false));
            }
            b'N' => {
                // The value, closure and shim namespaces hold code; a type's holds none.
                let namespace = self.next()?;
                let code = code.unwrap_or(matches!(namespace, b'v' | b'C' | b'S'));
                self.path_of(part, Some(code))?;
                self.identifier()?;
            }
            b'I' => {
                self.path_of(part, code)?;
                while !self.eat(b'E') {
                    self.generic(part)?;
                }
            }
            kind @ (b'M' | b'X') => {
                if self.eat(b's') {
                    self.base62()?;
                }
                self.path_of(part, code)?;
                self.kind(Part::Argument.under(part))?;
                if kind == b'X' {
                    self.path(Part::Names)?;
                }
            }
            b'Y' => {
                self.kind(Part::Argument.under(part))?;
                self.path_of(part, code)?;
            }
            b'B' => self.back(|reader| reader.path_of(part, code))?,
            _ => return None,
        }
        Some(())
    }

    fn generic(&mut self, part: Part) -> Option<()> {
        if self.eat(b'L') {
            self.base62().map(drop)
        } else if self.eat(b'K') {
            self.constant()
        } else {
            self.kind(Part::Argument.under(part))
        }
    }

    /// A type. A function pointer's signature and a trait object's bounds name types only.
    fn kind(&mut self, part: Part) -> Option<()> {
        match self.peek()? {
            b'a' | b'b' | b'c' | b'd' | b'e' | b'f' | b'h' | b'i' | b'j' | b'l' | b'm' | b'n'
            | b'o' | b'p' | b's' | b't' | b'u' | b'v' | b'x' | b'y' | b'z' => {
                self.at += 1;
            }
            // An array, slice, pointer, reference or tuple of a function or closure is
            // still over it.
            b'A' => {
                self.at += 1;
                self.kind(part)?;
                self.constant()?;
            }
            b'S' | b'P' | b'O' => {
                self.at += 1;
                self.kind(part)?;
            }
            b'R' | b'Q' => {
                self.at += 1;
                if self.eat(b'L') {
                    self.base62()?;
                }
                self.kind(part)?;
            }
            b'T' => {
                self.at += 1;
                while !self.eat(b'E') {
                    self.kind(part)?;
                }
            }
            b'F' => {
                self.at += 1;
                self.binder()?;
                self.eat(b'U');
                if self.eat(b'K') && !self.eat(b'C') {
                    self.identifier()?;
                }
                while !self.eat(b'E') {
                    self.kind(Part::Names)?;
                }
                self.kind(Part::Names)?;
            }
            b'D' => {
                self.at += 1;
                self.binder()?;
                while !self.eat(b'E') {
                    self.path(Part::Names)?;
                    while self.eat(b'p') {
                        self.identifier()?;
                        self.kind(Part::Names)?;
                    }
                }
                self.expect(b'L')?;
                self.base62()?;
            }
            b'B' => {
                self.at += 1;
                self.back(|reader| reader.kind(part))?;
            }
            _ => self.path(part)?,
        }
        Some(())
    }

    fn binder(&mut self) -> Option<()> {
        if self.eat(b'G') {
            self.base62()?;
        }
        Some(())
    }

    /// A constant: a placeholder, a reference to one, a structure of them, or a type with
    /// its value's hexadecimal digits.
    fn constant(&mut self) -> Option<()> {
        match self.peek()? {
            b'p' => self.at += 1,
            b'B' => {
                self.at += 1;
                self.back(Self::constant)?;
            }
            b'R' | b'Q' => {
                self.at += 1;
                self.constant()?;
            }
            b'A' | b'T' => {
                self.at += 1;
                while !self.eat(b'E') {
                    self.constant()?;
                }
            }
            b'V' => {
                self.at += 1;
                self.path(Part::Names)?;
                match self.next()? {
                    b'U' => {}
                    b'T' => {
                        while !self.eat(b'E') {
                            self.constant()?;
                        }
                    }
                    b'S' => {
                        while !self.eat(b'E') {
                            self.identifier()?;
                            self.constant()?;
                        }
                    }
                    _ => return None,
                }
            }
            _ => {
                self.kind(Part::Names)?;
                self.eat(b'n');
                while matches!(self.peek()?, b'0'..=b'9' | b'a'..=b'f') {
                    self.at += 1;
                }
                self.expect(b'_')?;
            }
        }
        Some(())
    }
}

impl Part {
    /// The part an argument of a path in `outer` has: beneath a name-only path it is
    /// named only.
    fn under(self, outer: Part) -> Part {
        match outer {
            Part::Names => Part::Names,
            Part::Defines | Part::Argument => self,
        }
    }
}
