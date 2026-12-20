//! The paths a v0 symbol names, each back-reference resolved: a symbol may spell a
//! module once and reach it again by its position, so the bytes of its name do not say
//! which modules it names.

/// Whether a section's symbol names the module at `path`: its own path, a generic
/// argument's or one a back-reference stands for. A name this reader cannot read whole
/// is counted where it spells the module's last segment at all.
pub(super) fn names(section: &str, path: &[&str]) -> bool {
    let Some(at) = section.find("_R") else {
        return false;
    };
    let symbol = &section[at + 2..];
    let last = path.last().expect("a module");
    match paths(symbol) {
        Some(named) => named.iter().any(|p| p.iter().eq(path.iter())),
        None => symbol.contains(&format!("{}{last}", last.len())),
    }
}

/// A closure can carry a writer inside FnOnce::call_once. Require the receiver and
/// method on one path, even when a generic argument names the same receiver.
pub(super) fn names_method(section: &str, receiver: &[&str], methods: &[&str]) -> bool {
    if !section.contains(receiver.last().expect("a receiver")) {
        return false;
    }
    let Some((_, symbol)) = section.split_once("_R") else {
        return false;
    };
    paths(symbol).is_some_and(|paths| {
        paths.iter().any(|path| {
            matches!(path.as_slice(), [owner @ .., method]
                if owner == receiver && methods.contains(&method.as_str()))
        })
    })
}

/// Every path a v0 symbol (after `_R`) names, as its crate and the modules and items
/// nested in it, or `None` where the name is not read to the end of its path.
pub(super) fn paths(symbol: &str) -> Option<Vec<Vec<String>>> {
    let mut reader = Reader {
        s: symbol.as_bytes(),
        at: 0,
        steps: 0,
        out: Vec::new(),
    };
    reader.path()?;
    Some(reader.out)
}

struct Reader<'a> {
    s: &'a [u8],
    at: usize,
    /// Productions read: a bound on what back-references can repeat.
    steps: u32,
    out: Vec<Vec<String>>,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.at).copied()
    }
    fn next(&mut self) -> Option<u8> {
        self.steps += 1;
        let tag = self.peek().filter(|_| self.steps < 100_000)?;
        self.at += 1;
        Some(tag)
    }
    fn take(&mut self, tag: u8) -> bool {
        let found = self.peek() == Some(tag);
        self.at += usize::from(found);
        found
    }
    /// A base-62 number: its digits and an underscore, one more than they spell.
    fn number(&mut self) -> Option<usize> {
        let mut value = 0usize;
        let mut digits = false;
        loop {
            let digit = match self.next()? {
                b'_' => return Some(value + usize::from(digits)),
                c @ b'0'..=b'9' => c - b'0',
                c @ b'a'..=b'z' => c - b'a' + 10,
                c @ b'A'..=b'Z' => c - b'A' + 36,
                _ => return None,
            };
            value = value.checked_mul(62)?.checked_add(usize::from(digit))?;
            digits = true;
        }
    }
    /// Read one production where a back-reference points, and come back.
    fn back<T>(&mut self, read: fn(&mut Self) -> Option<T>) -> Option<T> {
        let target = self.number()?;
        let after = core::mem::replace(&mut self.at, target);
        let found = (target < after).then(|| read(self)).flatten();
        self.at = after;
        found
    }
    fn identifier(&mut self) -> Option<String> {
        if self.take(b's') {
            self.number()?;
        }
        self.take(b'u');
        // A length is zero or begins with another digit: a closure's empty name is one
        // zero, and the digits after it are the next name's.
        let start = self.at;
        let zero = self.take(b'0');
        while !zero && self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        let length: usize = core::str::from_utf8(&self.s[start..self.at])
            .ok()?
            .parse()
            .ok()?;
        self.take(b'_');
        let id = self.s.get(self.at..self.at + length)?;
        self.at += length;
        String::from_utf8(id.to_vec()).ok()
    }
    fn path(&mut self) -> Option<Vec<String>> {
        match self.next()? {
            b'C' => {
                let krate = vec![self.identifier()?];
                self.out.push(krate.clone());
                Some(krate)
            }
            b'N' => {
                self.next()?;
                let mut path = self.path()?;
                let id = self.identifier()?;
                if !id.is_empty() {
                    path.push(id);
                }
                self.out.push(path.clone());
                Some(path)
            }
            tag @ (b'M' | b'X') => {
                if self.take(b's') {
                    self.number()?;
                }
                let path = self.path()?;
                if tag == b'M' {
                    return Some(self.type_path()?.unwrap_or(path));
                }
                self.kind()?;
                self.path()?;
                Some(path)
            }
            b'Y' => {
                self.kind()?;
                self.path()
            }
            b'I' => {
                let path = self.path()?;
                while !self.take(b'E') {
                    match self.peek()? {
                        b'L' => self.lifetime()?,
                        b'K' => {
                            self.at += 1;
                            self.constant()?
                        }
                        _ => self.kind()?,
                    }
                }
                Some(path)
            }
            b'B' => self.back(Self::path),
            _ => None,
        }
    }
    fn lifetime(&mut self) -> Option<()> {
        self.take(b'L').then_some(())?;
        self.number().map(drop)
    }
    fn binder(&mut self) -> Option<()> {
        match self.take(b'G') {
            true => self.number().map(drop),
            false => Some(()),
        }
    }
    /// A type.
    fn kind(&mut self) -> Option<()> {
        self.type_path().map(drop)
    }
    /// The path of a named type. A tuple or reference has no path of its own.
    fn type_path(&mut self) -> Option<Option<Vec<String>>> {
        match self.next()? {
            b'a'..=b'z' => Some(()),
            b'A' => {
                self.kind()?;
                self.constant()
            }
            b'S' | b'P' | b'O' => self.kind(),
            b'T' => {
                while !self.take(b'E') {
                    self.kind()?;
                }
                Some(())
            }
            b'R' | b'Q' => {
                if self.peek() == Some(b'L') {
                    self.lifetime()?;
                }
                self.kind()
            }
            b'F' => {
                self.binder()?;
                self.take(b'U');
                if self.take(b'K') && !self.take(b'C') {
                    self.identifier()?;
                }
                while !self.take(b'E') {
                    self.kind()?;
                }
                self.kind()
            }
            b'D' => {
                self.binder()?;
                while !self.take(b'E') {
                    self.path()?;
                    while self.take(b'p') {
                        self.identifier()?;
                        self.kind()?;
                    }
                }
                self.lifetime()
            }
            b'B' => return self.back(Self::type_path),
            b'C' | b'M' | b'X' | b'Y' | b'N' | b'I' => {
                self.at -= 1;
                return self.path().map(Some);
            }
            _ => None,
        }?;
        Some(None)
    }
    /// A constant of a basic type, a placeholder or a back-reference to one.
    fn constant(&mut self) -> Option<()> {
        match self.next()? {
            b'p' => Some(()),
            b'B' => self.back(Self::constant),
            b'a'..=b'z' => {
                self.take(b'n');
                while self.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                    self.at += 1;
                }
                self.take(b'_').then_some(())
            }
            _ => None,
        }
    }
}

/// Names the compiler made (`rustc` 1.97, `-C symbol-mangling-version=v0`) for a crate
/// whose `style_ir` holds `StyleValue`, `named::Held` and `range::Ranged`. In the first
/// the module `named` is reached only by the back-reference `BE_` to `style_ir`, and the
/// bytes of the name never spell `8style_ir5named`.
pub(super) const BACK_REFERENCED: [(&str, bool); 4] = [
    (
        "_RINvNtCscI6d9CVNmLh_4core3ptr9drop_glueTNtNtCsd81EgJhy7nl_10exact_core8style_ir10StyleValueNtNtBE_5named4HeldEEBG_",
        true,
    ),
    (
        "_RINvNtCscI6d9CVNmLh_4core3ptr9drop_glueTNtNtCsd81EgJhy7nl_10exact_core8style_ir10StyleValueNtNtBE_5range6RangedEEBG_",
        false,
    ),
    (
        "_RINvNtCscI6d9CVNmLh_4core3ptr9drop_glueNtNtNtCsd81EgJhy7nl_10exact_core8style_ir5named4HeldEBH_",
        true,
    ),
    (
        "_RNvXs8_NtCs40k4W9msRzi_5alloc5boxedINtB5_3BoxhENtNtNtCscI6d9CVNmLh_4core3ops4drop4Drop4dropCsd81EgJhy7nl_10exact_core",
        false,
    ),
];

#[test]
fn a_back_reference_is_read_as_the_path_it_stands_for() {
    let module = ["exact_core", "style_ir", "named"];
    for (symbol, named) in BACK_REFERENCED {
        assert!(paths(&symbol[2..]).is_some(), "{symbol}: unread");
        assert_eq!(
            names(&format!(".text.{symbol}"), &module),
            named,
            "{symbol}"
        );
    }
    let (reached, _) = BACK_REFERENCED[0];
    assert!(!reached.contains("8style_ir5named"));
    let held = ["exact_core", "style_ir", "named", "Held"].map(String::from);
    assert!(paths(&reached[2..]).unwrap().contains(&held.to_vec()));
    // A closure's name is empty: one zero, and the next name's length follows it.
    let closure = "NvNCNvNtCsgczF5crJ4sT_3std9panicking12default_hook011FIRST_PANIC";
    let item = ["std", "panicking", "default_hook", "FIRST_PANIC"].map(String::from);
    assert!(paths(closure).unwrap().contains(&item.to_vec()));
    // A name that is not read whole is counted by the segment it spells.
    assert!(names("_RNvZ5named", &module) && !names("_RNvZ5range", &module));
    assert!(!names(".rodata..Lanon.1", &module));
}
