//! A value read from the shape it fills (LLP 1183.004 K3): the checker knows each
//! field's node from the description, so a value carries no type name. A value
//! that checks becomes its canonical bytes, with a hole where a reference or a
//! parameter stands; the bake writes those (K17).

use crate::desc::Desc;
use crate::near::{nearest, some_of, Near};
use crate::parse::{Value, V};
use crate::{Fault, Pos, Seed, ROWS_HELD};
use exact_game_core::authoring::{Form, Member, Node};
use exact_game_core::data::{encode, fnv1a};
use exact_game_core::math::{Quat, Vec3};

/// A checked value: its canonical bytes, with nothing where a hole stands, and
/// its holes in the order they stand in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    pub bytes: Vec<u8>,
    pub holes: Vec<Hole>,
    /// Each hole's offset in `bytes`, by its index.
    pub offsets: Vec<u32>,
    /// Each field of a record at the value's root: its tag, its bytes' span, and
    /// the span of its holes' indices. A bake splices a parameter field by it.
    pub fields: Vec<Field>,
}

/// A field of a value's root record, as [`Checked::fields`] holds it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Field {
    pub tag: u32,
    pub bytes: (u32, u32),
    pub holes: (u32, u32),
}

/// What fills a place in a value when it is spawned, placed by its path from the
/// value's root (K17): a field's tag in a record or a variant's payload, an index
/// in an array or a sequence, and zero for an option's value. A path survives a
/// field added before it; an offset into bytes does not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hole {
    /// An entity, by its key path in the part (`None` for `@`, the prefab's root).
    Ref { path: Vec<u32>, to: Option<String> },
    /// The whole value of a field of the prefab's parameter record, by the
    /// field's tag (K17's `Param(u32)`).
    Param { path: Vec<u32>, tag: u32 },
}

const ENTITY: u64 = fnv1a(b"Entity");
const QUAT: u64 = fnv1a(b"Quat");
/// The asset handles (LLP 1183.006 B2), written as their path.
const PICTURE: u64 = fnv1a(b"exact.asset.picture");
const SOUND: u64 = fnv1a(b"exact.asset.sound");
const INTS: [&str; 9] = ["", "u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64"];

/// Where a value is checked: the faults found, the path so far, the part's
/// parameter record (or why there is none), and whether an entity may be named.
pub(crate) struct Ctx<'a> {
    pub desc: &'a Desc,
    pub faults: Vec<(Pos, Fault)>,
    pub at: String,
    pub params: Result<u32, &'static str>,
    pub refs: Vec<(Pos, Option<String>, String)>,
    /// Each asset handle written, as its path, its kind (1 a picture, 2 a
    /// sound) and where: the bake looks for its file.
    pub assets: Vec<(Pos, String, u8)>,
    pub tables: bool,
    pub near: &'a Near,
    /// The values visited, for the check's counted work.
    pub visited: u64,
    /// How many option, sequence and array levels below a field this value is.
    nested: u32,
    /// The path from the value's root to the place being checked.
    place: Vec<u32>,
    /// What the value would hold at the write that passed [`ROWS_HELD`].
    over: Option<u64>,
}

fn kind(found: &V) -> &'static str {
    match found {
        V::Word(_) | V::Neg(_) => "a word or a number",
        V::Str(_) => "a string",
        V::Ref(_) => "a reference",
        V::Param(_) => "a parameter",
        V::Color(_) => "a colour",
        V::Tuple(_) => "values by position",
        V::List(_) => "a list",
        V::Record(_) => "a record",
        V::Call(..) => "a variant or a call",
    }
}

/// The value of digits in `radix`, an `_` allowed only between two digits:
/// `Err(true)` when it passes 128 bits, `Err(false)` when the text is not digits.
pub(crate) fn digits(text: &str, radix: u32) -> Result<u128, bool> {
    let b = text.as_bytes();
    let (mut n, mut over) = (0u128, false);
    for (i, &c) in b.iter().enumerate() {
        if c == b'_' {
            let after = b.get(i + 1).is_some_and(|c| *c != b'_');
            if i == 0 || b[i - 1] == b'_' || !after {
                return Err(false);
            }
            continue;
        }
        let d = (c as char).to_digit(radix).ok_or(false)?;
        let next = n
            .checked_mul(radix.into())
            .and_then(|n| n.checked_add(d.into()));
        (n, over) = (next.unwrap_or(0), over || next.is_none());
    }
    match (b.is_empty(), over) {
        (true, _) => Err(false),
        (_, true) => Err(true),
        _ => Ok(n),
    }
}

/// A decimal or a duration's number: digits, an optional fraction, and for a
/// float an optional signed exponent.
fn decimal(text: &str, exponent: bool) -> bool {
    let (mantissa, exp) = match text.find(['e', 'E']) {
        Some(i) if exponent => {
            let exp = &text[i + 1..];
            (
                &text[..i],
                Some(exp.strip_prefix(['+', '-']).unwrap_or(exp)),
            )
        }
        _ => (text, None),
    };
    let is = |s: &str| digits(s, 10) != Err(false);
    let (whole, frac) = mantissa
        .split_once('.')
        .map_or((mantissa, None), |(a, b)| (a, Some(b)));
    is(whole) && frac.is_none_or(is) && exp.is_none_or(is)
}

/// Why an integer has no value: it is past its type (why), or was refused.
enum NoValue {
    Range(String),
    Refused,
}

impl<'a> Ctx<'a> {
    pub fn new(desc: &'a Desc, params: Result<u32, &'static str>, near: &'a Near) -> Self {
        Ctx {
            desc,
            faults: Vec::new(),
            at: String::new(),
            params,
            refs: Vec::new(),
            assets: Vec::new(),
            tables: false,
            near,
            visited: 0,
            nested: 0,
            place: Vec::new(),
            over: None,
        }
    }

    /// Writes `bytes` to `out`, charged before they are copied: past
    /// [`ROWS_HELD`], nothing more of the value is written.
    fn put(&mut self, out: &mut Checked, bytes: &[u8]) {
        let n = bytes.len() as u64;
        match self.over.is_none() && self.near.hold(n) {
            true => out.bytes.extend_from_slice(bytes),
            false => _ = self.over.get_or_insert(out.bytes.len() as u64 + n),
        }
    }

    /// Whether `out`, the value written at `at` as `path`, is held: one that
    /// passed [`ROWS_HELD`] is refused by name, and its charge returned.
    pub fn held(&mut self, at: Pos, path: &str, out: &Checked) -> bool {
        let Some(would) = self.over else {
            return true;
        };
        let held = self.near.release(out.bytes.len() as u64);
        let message = format!("`{path}` would hold at least {would} bytes, and the check's values hold {held}: past {ROWS_HELD}, the ceiling of what a check's values hold");
        let fix =
            format!("write fewer or smaller values: a check's hold at most {ROWS_HELD} bytes");
        let fault = Fault::new("K-capacity", message, fix);
        self.fail(
            at,
            path,
            fault.expected(format!("at most {ROWS_HELD} bytes of values")),
        );
        false
    }

    pub fn fail(&mut self, at: Pos, path: &str, fault: Fault) {
        let fault = fault.at(format!("{}{path}", self.at));
        self.faults.push((at, fault));
    }

    fn kind_fault(&mut self, v: &Value, path: &str, expected: String) {
        let message = format!("{} where {expected} stands", kind(&v.v));
        let fix = format!("write {expected}");
        self.fail(
            v.at,
            path,
            Fault::new("K-value-kind", message, fix).expected(expected),
        );
    }

    /// Checks `v` against node `node` with unit `unit`, writing it to `out`.
    pub fn value(
        &mut self,
        node: u32,
        unit: &str,
        v: &Value,
        path: &mut String,
        out: &mut Checked,
    ) {
        let desc = self.desc;
        self.visited += 1;
        if let V::Param(name) = &v.v {
            return self.param(node, name, v, path, out);
        }
        match (desc.node(node), &v.v) {
            (Node::Leaf(k), _) => self.leaf(*k, unit, v, path, out),
            (Node::Str(cap), V::Str(s)) => {
                if let Some(cap) = cap.filter(|c| s.len() > *c as usize && self.capped()) {
                    let message =
                        format!("the string is {} bytes; `Str<{cap}>` holds {cap}", s.len());
                    let fix = format!("shorten it to at most {cap} bytes");
                    let fault = Fault::new("K-capacity", message, fix);
                    self.fail(v.at, path, fault.expected(format!("at most {cap} bytes")));
                }
                self.put(out, &(s.len() as u32).to_le_bytes());
                self.put(out, s.as_bytes());
            }
            (Node::Option(_), V::Word(w)) if w == "none" => self.put(out, &[0]),
            (Node::Option(item), V::Call(w, inner)) if w == "some" => match &inner.v {
                V::Tuple(one) if one.len() == 1 => {
                    self.put(out, &[1]);
                    self.within(*item, unit, &one[0], path, (".some", 0), out);
                }
                _ => self.kind_fault(v, path, "`none` or `some(…)`".into()),
            },
            (Node::Option(_), _) => self.kind_fault(v, path, "`none` or `some(…)`".into()),
            (
                Node::Array {
                    n: n @ (3 | 4),
                    item,
                },
                _,
            ) if unit == "srgb8" => self.color(*item, *n, v, path, out),
            (Node::Seq { item, cap }, V::List(items)) => {
                if let Some(cap) = cap.filter(|c| items.len() > *c as usize && self.capped()) {
                    let ty = desc.type_name(node);
                    let s = if items.len() == 1 { "" } else { "s" };
                    let message =
                        format!("the list has {} item{s}; `{ty}` holds {cap}", items.len());
                    let fix = format!("write at most {cap} items");
                    let fault = Fault::new("K-capacity", message, fix);
                    self.fail(v.at, path, fault.expected(format!("at most {cap} items")));
                }
                if !self.near.has(Seed::SeqWithoutCount) {
                    self.put(out, &(items.len() as u32).to_le_bytes());
                }
                for (i, x) in (0..).zip(items) {
                    self.within(*item, unit, x, path, (&format!("[{i}]"), i), out);
                }
            }
            (Node::Array { item, n }, V::List(items)) => {
                if items.len() != *n as usize {
                    let ty = desc.type_name(node);
                    let s = if items.len() == 1 { "" } else { "s" };
                    let message = format!("the list has {} item{s}; `{ty}` has {n}", items.len());
                    let fault =
                        Fault::new("K-array-count", message, format!("write exactly {n} items"));
                    return self.fail(v.at, path, fault.expected(format!("{n} items")));
                }
                for (i, x) in (0..).zip(items) {
                    self.within(*item, unit, x, path, (&format!("[{i}]"), i), out);
                }
            }
            (Node::Record(ENTITY, ..), V::Ref(to)) => {
                if self.tables {
                    let fault = Fault::new(
                        "K-ref",
                        "a table row names no entity".into(),
                        "write the entity's key as data, or spawn it from a scene".into(),
                    );
                    return self.fail(v.at, path, fault);
                }
                out.offsets.push(out.bytes.len() as u32);
                out.holes.push(Hole::Ref {
                    path: self.place.clone(),
                    to: to.clone(),
                });
                let shown = format!("{}{path}", self.at);
                self.refs.push((v.at, to.clone(), shown));
            }
            (Node::Record(ENTITY, ..), _) => self.kind_fault(v, path, "a reference, `@key`".into()),
            (Node::Record(id @ (PICTURE | SOUND), ..), V::Str(file)) => {
                self.put(out, &fnv1a(file.as_bytes()).to_le_bytes());
                let kind = 1 + u8::from(*id == SOUND);
                self.assets.push((v.at, file.clone(), kind));
            }
            (Node::Record(PICTURE | SOUND, ..), _) => self.kind_fault(
                v,
                path,
                "a path under `assets/`, `\"art/keeper.png\"`".into(),
            ),
            (Node::Record(QUAT, ..), V::Call(w, args)) if w == "turn" => self.turn(args, path, out),
            (Node::Record(_, names, form, fields), _) => match (form, &fields[..], &v.v) {
                (Form::Positional, [one], _) => self.field(one, v, path, out),
                (Form::Unit, [], V::Record(none)) if none.is_empty() => {}
                _ => self.fields(fields, *form, &names[0], v, path, out),
            },
            (Node::Enum(_, names, variants), V::Word(name) | V::Call(name, _)) => {
                self.variant(&names[0], variants, name, v, path, out)
            }
            (Node::Enum(_, names, _), _) => {
                self.kind_fault(v, path, format!("a variant of `{}`", names[0]))
            }
            _ => self.kind_fault(v, path, format!("a `{}`", desc.type_name(node))),
        }
    }

    /// A value one option, sequence or array level below the one at `path`.
    fn within(
        &mut self,
        node: u32,
        unit: &str,
        v: &Value,
        path: &mut String,
        (step, place): (&str, u32),
        out: &mut Checked,
    ) {
        let mark = path.len();
        path.push_str(step);
        let placed = !self.near.has(Seed::PathByFieldsAlone);
        self.place.extend(placed.then_some(place));
        self.nested += 1;
        self.value(node, unit, v, path, out);
        self.nested -= 1;
        self.place.truncate(self.place.len() - placed as usize);
        path.truncate(mark);
    }

    /// Whether a capacity is checked here: at any depth, or under the seed at a
    /// field alone.
    fn capped(&self) -> bool {
        #[cfg(debug_assertions)]
        if self.near.has(crate::Seed::CapacityAtField) {
            return self.nested == 0;
        }
        true
    }

    /// One field's value, at its name in `path` and its tag in the place.
    fn field(&mut self, m: &Member, x: &Value, path: &mut String, out: &mut Checked) {
        let (mark, nested) = (path.len(), std::mem::replace(&mut self.nested, 0));
        path.push('.');
        path.push_str(&m.name);
        self.place.push(m.tag);
        self.value(m.node, &m.unit, x, path, out);
        self.place.pop();
        path.truncate(mark);
        self.nested = nested;
    }

    /// An enum's variant, its payload written in the form it is declared in.
    fn variant(
        &mut self,
        short: &str,
        variants: &[Member],
        name: &str,
        v: &Value,
        path: &mut String,
        out: &mut Checked,
    ) {
        let desc = self.desc;
        let Some(alt) = variants.iter().find(|a| a.name == *name) else {
            let near = nearest(name, variants.iter().map(|a| a.name.as_str()), self.near);
            let all = variants.iter().map(|a| format!("`{}`", a.name));
            let message = format!("`{short}` has no variant `{name}`");
            let fault = Fault::new("K-variant", message, "write one of its variants".into());
            let fault = fault.expected(some_of(all, variants.len()));
            return self.fail(v.at, path, fault.nearest(near));
        };
        self.put(out, &alt.tag.to_le_bytes());
        let Node::Record(_, _, form, fields) = desc.node(alt.node) else {
            unreachable!("a description read names a record for each variant")
        };
        let mark = path.len();
        path.push('.');
        path.push_str(name);
        match (form, &v.v, &fields[..]) {
            (Form::Positional, V::Call(_, p), [one]) if self.near.has(Seed::VariantTransparent) => {
                self.field(one, p, path, out)
            }
            (Form::Unit, V::Word(_), _) => {}
            (Form::Positional, V::Call(_, p), _) if matches!(&p.v, V::Tuple(x) if x.len() == fields.len()) => {
                self.fields(fields, *form, name, p, path, out)
            }
            (Form::Named, V::Call(_, p), _) if matches!(p.v, V::Record(_)) => {
                self.fields(fields, *form, name, p, path, out)
            }
            _ => {
                let form = match form {
                    Form::Unit => format!("`{name}` alone"),
                    Form::Positional => format!("`{name}(…)`, with {} values", fields.len()),
                    Form::Named => format!("`{name} {{ … }}`"),
                };
                let message = format!("the variant `{name}` is written {form}");
                let fault = Fault::new("K-variant", message, format!("write {form}"));
                self.fail(v.at, path, fault.expected(desc.members(fields)));
            }
        }
        path.truncate(mark);
    }

    /// A record's or a variant's fields: by position, or by name in any order,
    /// each once, a defaulted one left out taking its default's bytes.
    fn fields(
        &mut self,
        fields: &[Member],
        form: Form,
        short: &str,
        v: &Value,
        path: &mut String,
        out: &mut Checked,
    ) {
        let desc = self.desc;
        match (&v.v, form) {
            (V::Tuple(items), Form::Positional) if items.len() == fields.len() => {
                for (m, x) in fields.iter().zip(items) {
                    self.spanned(m.tag, out, |me, out| me.field(m, x, path, out));
                }
            }
            (V::Record(written), Form::Named) => {
                let mut slot: Vec<Option<usize>> = vec![None; fields.len()];
                for (w, (name, _)) in written.iter().enumerate() {
                    let found = fields.iter().position(|m| m.name == name.text);
                    self.near
                        .probe(found.map_or(fields.len(), |i| i + 1) as u64);
                    match found {
                        None => {
                            let message = format!("`{short}` has no field `{}`", name.text);
                            let fault = Fault::new(
                                "K-field-unknown",
                                message,
                                "write a field it has".into(),
                            );
                            let names = fields.iter().map(|m| m.name.as_str());
                            let near = nearest(&name.text, names, self.near);
                            let fault = fault.expected(desc.members(fields)).nearest(near);
                            self.fail(name.at, &format!("{path}.{}", name.text), fault);
                        }
                        Some(i) if slot[i].is_some() => {
                            let message = format!("the field `{}` is written twice", name.text);
                            let fault =
                                Fault::new("K-field-twice", message, "write it once".into());
                            let fault = fault.expected("each field once");
                            self.fail(name.at, &format!("{path}.{}", name.text), fault);
                        }
                        Some(i) => slot[i] = Some(w),
                    }
                }
                for (m, slot) in fields.iter().zip(slot) {
                    self.spanned(m.tag, out, |me, out| match slot {
                        Some(w) => me.field(m, &written[w].1, path, out),
                        None if m.defaulted => me.put(out, &m.default),
                        None => me.missing(v.at, path, short, m),
                    });
                }
            }
            _ => {
                let form = match form {
                    Form::Positional => format!("{} values by position, `(…)`", fields.len()),
                    Form::Named => format!("a record of `{short}`, `{{ … }}`"),
                    Form::Unit => format!("`{short}` alone, with no value"),
                };
                self.kind_fault(v, path, form);
            }
        }
    }

    /// Writes a record's field, and its span where the record is the value's root.
    fn spanned(
        &mut self,
        tag: u32,
        out: &mut Checked,
        write: impl FnOnce(&mut Self, &mut Checked),
    ) {
        let (b, h, root) = (
            out.bytes.len() as u32,
            out.holes.len() as u32,
            self.place.is_empty(),
        );
        write(self, out);
        if root {
            let (bytes, holes) = ((b, out.bytes.len() as u32), (h, out.holes.len() as u32));
            out.fields.push(Field { tag, bytes, holes });
        }
    }

    pub fn missing(&mut self, at: Pos, path: &str, short: &str, m: &Member) {
        let ty = self.desc.type_name(m.node);
        let message = format!(
            "`{short}` needs the field `{}` ({ty}), which has no default",
            m.name
        );
        let fix = format!("write `{}`", m.name);
        let fault = Fault::new("K-field-missing", message, fix);
        let fault = fault.expected(self.desc.members(std::slice::from_ref(m)));
        self.fail(at, &format!("{path}.{}", m.name), fault);
    }

    /// `$name`: the whole value of a field of the part's parameter record.
    fn param(&mut self, node: u32, name: &str, v: &Value, path: &str, out: &mut Checked) {
        let desc = self.desc;
        let record = match self.params {
            Ok(record) => record,
            Err(why) => {
                let fault = Fault::new(
                    "K-param",
                    format!("`${name}`: {why}"),
                    "write the value itself".into(),
                );
                return self.fail(v.at, path, fault);
            }
        };
        let Node::Record(_, names, _, fields) = desc.node(record) else {
            unreachable!("a parameter record is found among the listed records")
        };
        let short = &names[0];
        let Some(m) = fields.iter().find(|m| m.name == name) else {
            let near = nearest(name, fields.iter().map(|m| m.name.as_str()), self.near);
            let message = format!("`{short}` has no field `{name}`");
            let fault = Fault::new(
                "K-param",
                message,
                "name a field of the parameter record".into(),
            );
            let fault = fault
                .expected(desc.members(fields))
                .nearest(near.map(|n| format!("${n}")));
            return self.fail(v.at, path, fault);
        };
        if !desc.fills(m.node, node) {
            let (from, to) = (desc.type_name(m.node), desc.type_name(node));
            let message = format!("`${name}` is `{from}`, which does not fit the `{to}` it fills");
            let fix = format!("make the parameter field `{to}`, or of a capacity no larger");
            return self.fail(
                v.at,
                path,
                Fault::new("K-param", message, fix).expected(format!("`{to}`")),
            );
        }
        let tag = match self.near.has(Seed::ParamTagOfPlace) {
            true => self.place.last().copied().unwrap_or(0),
            false => m.tag,
        };
        out.offsets.push(out.bytes.len() as u32);
        out.holes.push(Hole::Param {
            path: self.place.clone(),
            tag,
        });
    }

    fn leaf(&mut self, k: u8, unit: &str, v: &Value, path: &str, out: &mut Checked) {
        let (neg, word) = match &v.v {
            V::Word(w) if k == 0 && (w == "true" || w == "false") => {
                return self.put(out, &[(w == "true") as u8])
            }
            V::Word(w) if k > 0 => (false, w.as_str()),
            V::Neg(w) if k > 0 => (true, w.as_str()),
            _ => {
                return self.kind_fault(
                    v,
                    path,
                    format!("a `{}`", ["bool", "number"][(k > 0) as usize]),
                )
            }
        };
        let suffix = ["ms", "t", "s"].into_iter().find(|s| {
            let rest = word.strip_suffix(s);
            !word.starts_with("0x") && rest.is_some_and(|r| decimal(r, false))
        });
        let unitless = |me: &mut Self, why: String| {
            let fault = Fault::new("K-unit", why, "write the field's value in its unit".into());
            let expected = [
                "a number with no unit",
                "a duration: `300t`, `5s` or `250ms`",
            ];
            me.fail(
                v.at,
                path,
                fault.expected(expected[(unit == "ticks") as usize]),
            );
        };
        match (unit, suffix) {
            ("ticks", None) => {
                return unitless(
                    self,
                    format!("`{word}` has no unit, and the field counts ticks"),
                );
            }
            ("ticks", Some(_)) if k >= 9 => {
                return unitless(self, "a duration fills an integer field".into())
            }
            ("", Some(s)) => {
                return unitless(
                    self,
                    format!("`{word}` has a unit `{s}`; the field has none"),
                )
            }
            _ => {}
        }
        if k >= 9 {
            return self.float(k, neg, word, v, path, out);
        }
        let width = [1, 1, 2, 4, 8, 1, 2, 4, 8][k as usize];
        let (signed, ty) = (k >= 5, INTS[k as usize]);
        let (lo, hi) = match signed {
            true => (-(1i128 << (width * 8 - 1)), (1i128 << (width * 8 - 1)) - 1),
            false => (0, (1i128 << (width * 8)) - 1),
        };
        let written = format!("{}{word}", if neg { "-" } else { "" });
        let unsigned = !signed && !self.near.has(Seed::SignOnUnsigned);
        let magnitude = match (neg && unsigned, suffix) {
            (true, _) => Err(NoValue::Range(format!(
                "`{written}` has a sign, and `{ty}` has none"
            ))),
            (_, Some(s)) => self.ticks(&word[..word.len() - s.len()], s, neg, v, path),
            (_, None) => self.integer(word, v, path),
        };
        let limit = if neg { lo.unsigned_abs() } else { hi as u128 };
        let value = match magnitude {
            Ok(n) if n <= limit => n as i128 * if neg { -1 } else { 1 },
            Ok(n) => {
                let n = format!("{}{n}", if neg { "-" } else { "" });
                let message = match suffix {
                    Some("t") => format!("`{written}` is a tick count that does not fit `{ty}`"),
                    Some(_) => {
                        format!("`{written}` is {n}t, a tick count that does not fit `{ty}`")
                    }
                    None => format!("{n} is outside `{ty}`"),
                };
                return self.range(v, path, lo, hi, message);
            }
            Err(NoValue::Range(_)) if self.near.has(Seed::DurationUnchecked) => return,
            Err(NoValue::Range(message)) => return self.range(v, path, lo, hi, message),
            Err(NoValue::Refused) => return,
        };
        self.put(out, &value.to_le_bytes()[..width]);
    }

    fn range(&mut self, v: &Value, path: &str, lo: i128, hi: i128, message: String) {
        let fix = format!("write a value from {lo} to {hi}");
        let fault = Fault::new("K-int-range", message, fix);
        self.fail(v.at, path, fault.expected(format!("{lo} to {hi}")));
    }

    /// An integer's magnitude, in decimal, `0x` hex or `0b` binary.
    fn integer(&mut self, word: &str, v: &Value, path: &str) -> Result<u128, NoValue> {
        let anywhere = word.replace('_', "");
        let word = match self.near.has(Seed::UnderscoreAnywhere) {
            true => anywhere.as_str(),
            false => word,
        };
        let parsed = match word.get(..2) {
            Some("0x") => digits(&word[2..], 16),
            Some("0b") => digits(&word[2..], 2),
            _ => digits(word, 10),
        };
        match parsed {
            Ok(n) => Ok(n),
            Err(true) => Err(NoValue::Range(format!("`{word}` is past 128 bits"))),
            Err(false) if decimal(word, true) => {
                let message = format!("`{word}` is not a whole number");
                let fault = Fault::new(
                    "K-int-float",
                    message,
                    "write an integer, with no point or exponent".into(),
                );
                self.fail(v.at, path, fault.expected("an integer"));
                Err(NoValue::Refused)
            }
            Err(false) => {
                self.kind_fault(v, path, "an integer".into());
                Err(NoValue::Refused)
            }
        }
    }

    /// A duration as a whole number of ticks at the description's rate, computed
    /// exactly in decimal: its digits times the rate, the point placed by its
    /// fraction and its unit. Refused where the count is not whole (suggesting
    /// the two counts around it, signed as written), or does not fit 128 bits.
    fn ticks(
        &mut self,
        number: &str,
        unit: &str,
        neg: bool,
        v: &Value,
        path: &str,
    ) -> Result<u128, NoValue> {
        let (whole, frac) = number.split_once('.').unwrap_or((number, ""));
        if unit == "t" && !frac.is_empty() {
            let message = format!("`{number}t` is not a whole number of ticks");
            let fault = Fault::new("K-int-float", message, "write a whole tick count".into());
            self.fail(v.at, path, fault.expected("a whole number of ticks"));
            return Err(NoValue::Refused);
        }
        let frac = frac.trim_end_matches(['0', '_']);
        let hz = [1, self.desc.hz()][(unit != "t") as usize];
        let past = || {
            let sign = if neg { "-" } else { "" };
            let message =
                format!("`{sign}{number}{unit}` is a tick count that does not fit the field");
            Err(NoValue::Range(message))
        };
        if self.near.has(Seed::DurationProduct) {
            let digits: String = whole.chars().chain(frac.chars()).collect();
            let n = digits.replace('_', "").parse::<u128>().ok();
            if n.and_then(|n| n.checked_mul(hz as u128)).is_none() {
                return past();
            }
        }
        let digits = whole.bytes().chain(frac.bytes()).rev();
        let mut product: Vec<u8> = Vec::new();
        let mut carry = 0u64;
        for d in digits.filter(u8::is_ascii_digit) {
            let x = (d - b'0') as u64 * hz as u64 + carry;
            product.push((x % 10) as u8);
            carry = x / 10;
        }
        while carry > 0 {
            product.push((carry % 10) as u8);
            carry /= 10;
        }
        let point = frac.bytes().filter(u8::is_ascii_digit).count() + 3 * (unit == "ms") as usize;
        let (fraction, integer) = product.split_at(point.min(product.len()));
        let mut ticks = 0u128;
        for d in integer.iter().rev() {
            match ticks
                .checked_mul(10)
                .and_then(|t| t.checked_add(*d as u128))
            {
                Some(t) => ticks = t,
                None => return past(),
            }
        }
        if fraction.iter().all(|d| *d == 0) {
            return Ok(ticks);
        }
        let Some(next) = ticks.checked_add(1) else {
            return past();
        };
        let signed = neg && !self.near.has(Seed::SuggestionUnsigned);
        let (below, above) = match signed {
            true => (
                format!("-{next}t"),
                format!("-{ticks}t").replace("-0t", "0t"),
            ),
            false => (format!("{ticks}t"), format!("{next}t")),
        };
        let hz = self.desc.hz();
        let sign = if neg { "-" } else { "" };
        let message = format!("`{sign}{number}{unit}` is not a whole number of ticks at {hz} Hz");
        let fault = Fault::new("K-unit", message, format!("write `{below}` or `{above}`"));
        let fault = fault.expected(format!("`{below}` or `{above}`"));
        self.fail(v.at, path, fault);
        Err(NoValue::Refused)
    }

    fn float(&mut self, k: u8, neg: bool, word: &str, v: &Value, path: &str, out: &mut Checked) {
        let lower = word.to_ascii_lowercase();
        let refuse = |me: &mut Self, why: &str| {
            let fault = Fault::new(
                "K-float",
                format!("`{word}` {why}"),
                "write a finite decimal".into(),
            );
            me.fail(v.at, path, fault.expected("a finite decimal"));
        };
        if ["nan", "inf", "infinity"].contains(&lower.as_str()) {
            return refuse(self, "is not a finite number");
        }
        if lower.starts_with("0x") || lower.starts_with("0b") {
            return refuse(self, "is not a decimal; a float is written in decimal");
        }
        if !decimal(word, true) {
            return self.kind_fault(v, path, "a decimal".into());
        }
        let text = format!("{}{}", if neg { "-" } else { "" }, word.replace('_', ""));
        #[cfg(debug_assertions)]
        let through = self.near.has(crate::Seed::F32ThroughF64);
        #[cfg(not(debug_assertions))]
        let through = false;
        let bits = match (k, through) {
            (9, true) => text.parse::<f64>().map(|x| (x as f32).to_bits().into()),
            (9, false) => text.parse::<f32>().map(|x| x.to_bits().into()),
            _ => text.parse::<f64>().map(f64::to_bits),
        };
        let Ok(bits) = bits else {
            return self.kind_fault(v, path, "a decimal".into());
        };
        let infinite = match k {
            9 => f32::from_bits(bits as u32).is_infinite(),
            _ => f64::from_bits(bits).is_infinite(),
        };
        if infinite {
            let ty = ["f32", "f64"][(k == 10) as usize];
            return refuse(self, &format!("rounds to infinity in `{ty}`"));
        }
        self.put(out, &bits.to_le_bytes()[..[4, 8][(k == 10) as usize]]);
    }

    /// `#rrggbb` or `#rrggbbaa` in a field of `n` bytes: `#rrggbb` fills three,
    /// and fills four with alpha 255.
    fn color(&mut self, item: u32, n: u32, v: &Value, path: &str, out: &mut Checked) {
        let n = if self.near.has(Seed::ColourOfFour) {
            4
        } else {
            n
        };
        let written = ["`#rrggbb`", "`#rrggbb` or `#rrggbbaa`"][(n == 4) as usize];
        let hex = match (&v.v, self.desc.node(item)) {
            (V::Color(hex), Node::Leaf(1)) if hex.len() == 6 || (n == 4 && hex.len() == 8) => hex,
            _ => {
                let fault = Fault::new(
                    "K-unit",
                    format!("a colour of {n} bytes is written {written}"),
                    format!("write the colour in hex, {written}"),
                );
                return self.fail(v.at, path, fault.expected(written));
            }
        };
        // `from_str_radix` takes a leading sign, which the lexer lets follow an
        // `e` as in a number: `#1e+5ab` is no colour (K2).
        let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2).unwrap_or("x"), 16);
        let bytes: Result<Vec<u8>, _> = (0..hex.len()).step_by(2).map(byte).collect();
        match bytes {
            Ok(mut b) if hex.bytes().all(|d| d.is_ascii_hexdigit()) => {
                b.resize(n as usize, 255);
                self.put(out, &b);
            }
            _ => self.kind_fault(v, path, "hex digits".into()),
        }
    }

    /// `turn(z, -90deg)`: `Quat::from_axis_angle` of the axis and the angle, read
    /// and converted to radians in `f32` as Rust writes it, and refused unless
    /// finite.
    fn turn(&mut self, args: &Value, path: &str, out: &mut Checked) {
        let V::Tuple(two) = &args.v else {
            return self.kind_fault(args, path, "`turn(x|y|z, angle)`".into());
        };
        let axis = match two.first().map(|a| &a.v) {
            Some(V::Word(a)) if a == "x" => Vec3::X,
            Some(V::Word(a)) if a == "y" => Vec3::Y,
            Some(V::Word(a)) if a == "z" => Vec3::Z,
            _ => return self.kind_fault(args, path, "`turn(x|y|z, angle)`".into()),
        };
        let (neg, word) = match two.get(1).map(|a| &a.v) {
            Some(V::Word(w)) if two.len() == 2 => (false, w.as_str()),
            Some(V::Neg(w)) if two.len() == 2 => (true, w.as_str()),
            _ => return self.kind_fault(args, path, "`turn(x|y|z, angle)`".into()),
        };
        let at = two[1].at;
        let unit = ["deg", "rad"].into_iter().find(|u| word.ends_with(u));
        let number = unit.map_or(word, |u| &word[..word.len() - u.len()]);
        if !decimal(number, false) {
            return self.kind_fault(&two[1], path, "an angle, `-90deg` or `1.5rad`".into());
        }
        let Some(unit) = unit else {
            let fault = Fault::new(
                "K-unit",
                format!("the angle `{word}` has no unit"),
                "write `deg` or `rad` after it".into(),
            );
            return self.fail(at, path, fault.expected("an angle in `deg` or `rad`"));
        };
        let sign = if neg { -1.0 } else { 1.0 };
        let read = number.replace('_', "");
        let angle = match self.near.has(Seed::TurnThroughF64) {
            true => read.parse::<f64>().map(|a| match unit {
                "deg" => (sign * a).to_radians() as f32,
                _ => (sign * a) as f32,
            }),
            false => read.parse::<f32>().map(|a| match unit {
                "deg" => (sign as f32 * a).to_radians(),
                _ => sign as f32 * a,
            }),
        };
        let q = angle.map(|a| Quat::from_axis_angle(axis, a));
        let unchecked = self.near.has(Seed::TurnNotFinite);
        let finite = |q: &Quat| unchecked || [q.x, q.y, q.z, q.w].iter().all(|c| c.is_finite());
        match q {
            Ok(q) if finite(&q) => self.put(out, &encode(&q)),
            _ => {
                let fault = Fault::new(
                    "K-float",
                    format!("the angle `{word}` is not finite in `f32`, nor its rotation"),
                    "write a finite angle".into(),
                );
                self.fail(at, path, fault.expected("a finite decimal"));
            }
        }
    }
}
