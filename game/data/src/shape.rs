//! The description of an encoded value: what a save's header holds for each type, and
//! what renders a value, or the first difference between two, from bytes alone.

use crate::codec::{CodecFault, DecodeError, Hasher, Reader, Wire, WireField, Writer};
use std::fmt::Write as _;

type Done = Result<(), DecodeError>;

/// How a value is laid out in the canonical encoding.
///
/// A shape decoded from a save has no names; ids and tags are its identity.
#[derive(Clone, PartialEq, Eq)]
pub enum Shape {
    Bool,
    U8,
    U16,
    U32,
    U64,
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    /// A length, then UTF-8, of at most the capacity in bytes.
    Str(Cap),
    /// A count, then that many items, at most the capacity.
    Seq(Box<Shape>, Cap),
    /// Exactly this many items, with no count.
    Array(Box<Shape>, u32),
    /// A flag, then the value when the flag is set.
    Option(Box<Shape>),
    Record(Record),
    Enum(Enum),
}

/// Build-side retired field tags declared on a record or variant (LLP 1183.017 S1).
/// Excluded from wire encoding and shape equality, like [`Cap`].
#[derive(Clone, Debug, Default)]
pub struct Retired(pub Vec<u32>);

impl PartialEq for Retired {
    fn eq(&self, _: &Retired) -> bool {
        true
    }
}

impl Eq for Retired {}

/// Build-side marker noting whether a derived enum variant emits a `Cursor` shell
/// for schema evolution (LLP 1183.017 S2). Excluded from wire encoding and equality.
#[derive(Clone, Copy, Debug, Default)]
pub struct Planned(pub bool);

impl PartialEq for Planned {
    fn eq(&self, _: &Planned) -> bool {
        true
    }
}

impl Eq for Planned {}

/// A struct: its fields in the order they are written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub id: u64,
    pub name: &'static str,
    pub fields: Vec<Field>,
    pub retired: Retired,
}

/// A field: its tag, its name, its shape, and in a build, the encoder of its
/// default where it has one: what a conversion writes where a value lacks the
/// field (LLP 1183.004 K32). The encoder is out of the field's equality.
#[derive(Clone)]
pub struct Field {
    pub tag: u32,
    pub name: &'static str,
    pub shape: Shape,
    pub default: Option<fn(&mut Writer)>,
}

impl PartialEq for Field {
    fn eq(&self, other: &Field) -> bool {
        (self.tag, self.name, &self.shape) == (other.tag, other.name, &other.shape)
    }
}

impl Eq for Field {}

/// As a shape's: what a build adds to it is not shown.
impl std::fmt::Debug for Field {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("Field");
        out.field("tag", &self.tag).field("name", &self.name);
        out.field("shape", &self.shape).finish()
    }
}

/// A shape as its wire form has it: a capacity is not shown.
impl std::fmt::Debug for Shape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        const NAMES: [&str; 12] = [
            "Bool", "U8", "U16", "U32", "U64", "I8", "I16", "I32", "I64", "F32", "F64", "Str",
        ];
        match self {
            Shape::Seq(item, _) => f.debug_tuple("Seq").field(item).finish(),
            Shape::Array(item, n) => f.debug_tuple("Array").field(item).field(n).finish(),
            Shape::Option(item) => f.debug_tuple("Option").field(item).finish(),
            Shape::Record(r) => f.debug_tuple("Record").field(r).finish(),
            Shape::Enum(e) => f.debug_tuple("Enum").field(e).finish(),
            leaf => {
                let at = LEAVES.iter().position(|l| l == leaf);
                f.write_str(NAMES[at.expect("a leaf")])
            }
        }
    }
}

/// A string's capacity in bytes or a sequence's in items, as a build declares
/// it: [`Cap::NONE`] for a growing `String` or `Vec`, and in a shape decoded from
/// bytes, which hold none. It is out of a shape's equality and encoding (LLP
/// 1183.004 K14), so a capacity changed changes no save.
#[derive(Clone, Copy, Debug)]
pub struct Cap(pub u32);

impl Cap {
    pub const NONE: Cap = Cap(u32::MAX);
}

impl PartialEq for Cap {
    fn eq(&self, _: &Cap) -> bool {
        true
    }
}

impl Eq for Cap {}

/// An enum: a `u32` variant tag, then that variant's fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Enum {
    pub id: u64,
    pub name: &'static str,
    pub variants: Vec<Variant>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    pub tag: u32,
    pub name: &'static str,
    pub fields: Vec<Field>,
    pub retired: Retired,
    pub planned: Planned,
}

/// The first field of a build's type that a saved shape does not fit.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reshaped {
    pub ty: &'static str,
    /// The field's name, after its variant's in an enum: `gold`, `Hit.by`.
    pub field: String,
    pub tag: u32,
    /// Whether a record declares a field that was not saved. It is false for a
    /// variant, and below an enum that gained or lost one: a variant added or moved
    /// gives the saved value another's fields, which defaults would accept.
    pub grew: bool,
}

/// The id under which one variant's fields are recorded, as a record's are.
pub const fn variant_id(enum_id: u64, tag: u32) -> u64 {
    let mut h = Hasher::new();
    h.u64(enum_id);
    h.u64(tag as u64);
    h.finish()
}

/// The fingerprint of a variant's declared names: FNV-1a of its enum's declared name, `::`
/// and the variant's. Its tag says where a value is written; its fingerprint, what it
/// means, so a variant renamed, or two of one shape exchanged, keep their tags and change
/// their fingerprints. A build computes it from the names as a constant, so a delivery,
/// whose shapes hold no names, keeps it as a number. It is in no shape, save or hash.
pub const fn variant_fingerprint(enum_name: &str, variant: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let parts = [enum_name.as_bytes(), b"::", variant.as_bytes()];
    let mut p = 0;
    while p < parts.len() {
        let mut i = 0;
        while i < parts[p].len() {
            hash = (hash ^ parts[p][i] as u64).wrapping_mul(0x0000_0100_0000_01b3);
            i += 1;
        }
        p += 1;
    }
    hash
}

/// A derived enum's variants' fingerprints ([`variant_fingerprint`]) by tag, in declared
/// order. A constant: a program that reads none links none.
pub trait Printed {
    const PRINTS: &'static [(u32, u64)];
}

/// The deepest a shape decoded from bytes nests: an option, an array, a
/// sequence, a record or an enum is a level. A game's deepest type is a few;
/// a deeper one is refused before it is read, so no walk of a shape a save or
/// a bundle carries runs out of stack.
pub const NESTING: u32 = 64;

const LEAVES: [Shape; 12] = [
    Shape::Bool,
    Shape::U8,
    Shape::U16,
    Shape::U32,
    Shape::U64,
    Shape::I8,
    Shape::I16,
    Shape::I32,
    Shape::I64,
    Shape::F32,
    Shape::F64,
    Shape::Str(Cap::NONE),
];

fn encode_fields(fields: &[Field], w: &mut Writer) {
    w.len(fields.len());
    for f in fields {
        w.u32(f.tag);
        f.shape.encode(w);
    }
}

fn decode_fields(r: &mut Reader, depth: u32) -> Result<Vec<Field>, DecodeError> {
    let mut out = Vec::new();
    let mut low = 0u64;
    let mut tags = crate::KeySet::new();
    for _ in 0..r.count()? {
        let at = r.position();
        let tag = r.u32()?;
        let unique = if tag < 64 {
            let mask = 1u64 << tag;
            let unique = low & mask == 0;
            low |= mask;
            unique
        } else {
            tags.insert(tag)
        };
        if !unique {
            return Err(DecodeError::Invalid {
                at,
                what: "unique field tags; give each field its own tag",
            });
        }
        out.push(Field {
            tag,
            name: "",
            shape: Shape::within(r, depth)?,
            default: None,
        });
    }
    Ok(out)
}

fn label(out: &mut String, name: &str, tag: u32) {
    if name.is_empty() {
        let _ = write!(out, "{tag}");
    } else {
        out.push_str(name);
    }
}

fn charge(hollow: &mut u64, n: u64, at: usize) -> Result<(), DecodeError> {
    *hollow = hollow.checked_sub(n).ok_or(DecodeError::Invalid {
        at,
        what: "a count the bytes that remain can hold",
    })?;
    Ok(())
}

impl Shape {
    /// The shape as a save's header holds it: kinds, ids and tags, and no names.
    pub fn encode(&self, w: &mut Writer) {
        if let Some(kind) = LEAVES.iter().position(|leaf| leaf == self) {
            return w.u8(kind as u8);
        }
        match self {
            Shape::Seq(item, _) => {
                w.u8(12);
                item.encode(w);
            }
            Shape::Array(item, n) => {
                w.u8(13);
                w.u32(*n);
                item.encode(w);
            }
            Shape::Option(item) => {
                w.u8(14);
                item.encode(w);
            }
            Shape::Record(record) => {
                w.u8(15);
                w.u64(record.id);
                encode_fields(&record.fields, w);
            }
            Shape::Enum(e) => {
                w.u8(16);
                w.u64(e.id);
                w.len(e.variants.len());
                for v in &e.variants {
                    w.u32(v.tag);
                    encode_fields(&v.fields, w);
                }
            }
            _ => unreachable!("every leaf is in LEAVES"),
        }
    }

    /// A shape as a save's header holds it. Refused past [`NESTING`] levels,
    /// before it descends.
    pub fn decode(r: &mut Reader) -> Result<Shape, DecodeError> {
        Shape::within(r, 0)
    }

    fn within(r: &mut Reader, depth: u32) -> Result<Shape, DecodeError> {
        let at = r.position();
        let kind = r.u8()? as usize;
        if let Some(leaf) = LEAVES.get(kind) {
            return Ok(leaf.clone());
        }
        let depth = depth + 1;
        if depth > NESTING {
            let what = "a shape nested at most 64 deep";
            return Err(DecodeError::Invalid { at, what });
        }
        Ok(match kind {
            12 => Shape::Seq(Box::new(Shape::within(r, depth)?), Cap::NONE),
            13 => {
                let n = r.u32()?;
                Shape::Array(Box::new(Shape::within(r, depth)?), n)
            }
            14 => Shape::Option(Box::new(Shape::within(r, depth)?)),
            15 => Shape::Record(Record {
                id: r.u64()?,
                name: "",
                fields: decode_fields(r, depth)?,
                retired: Retired::default(),
            }),
            16 => {
                let id = r.u64()?;
                let mut variants = Vec::new();
                for _ in 0..r.count()? {
                    variants.push(Variant {
                        tag: r.u32()?,
                        name: "",
                        fields: decode_fields(r, depth)?,
                        retired: Retired::default(),
                        planned: Planned::default(),
                    });
                }
                Shape::Enum(Enum {
                    id,
                    name: "",
                    variants,
                })
            }
            _ => {
                return Err(DecodeError::Invalid {
                    at,
                    what: "a shape",
                })
            }
        })
    }

    /// Checks that a value saved in this shape decodes as `current`, and adds to
    /// `wire` each record or planned enum variant whose saved field tags differ from
    /// the ones declared now (LLP 1183.017 S1, S2).
    ///
    /// A field added since is accepted here and settled when a row is decoded. A
    /// field listed in `retired` is recorded for skipping by its saved shape. An
    /// unlisted removed field, a field of another shape, and an unplanned variant
    /// whose fields changed are refused.
    pub fn evolved(&self, current: &Shape, ty: u64, wire: &mut Wire) -> Result<(), DecodeError> {
        let evolve_fields = |ty: u64,
                             saved: &[Field],
                             now: &[Field],
                             retired: &[u32],
                             wire: &mut Wire|
         -> Result<Option<Vec<WireField>>, DecodeError> {
            let mut has_retired = false;
            for f in saved {
                if let Some(found) = now.iter().find(|n| n.tag == f.tag) {
                    f.shape.evolved(&found.shape, ty, wire)?;
                } else if retired.contains(&f.tag) {
                    has_retired = true;
                } else {
                    return Err(DecodeError::UnknownField { ty, tag: f.tag });
                }
            }
            let differs = has_retired || saved.iter().map(|f| f.tag).ne(now.iter().map(|f| f.tag));
            if !differs {
                return Ok(None);
            }
            let mut plan = Vec::with_capacity(saved.len());
            for f in saved {
                let skip = if now.iter().any(|n| n.tag == f.tag) {
                    None
                } else {
                    Some(f.shape.clone())
                };
                plan.push(WireField { tag: f.tag, skip });
            }
            Ok(Some(plan))
        };
        match (self, current) {
            (Shape::Seq(a, _), Shape::Seq(b, _)) | (Shape::Option(a), Shape::Option(b)) => {
                a.evolved(b, ty, wire)
            }
            (Shape::Array(a, n), Shape::Array(b, m)) if n == m => a.evolved(b, ty, wire),
            (Shape::Record(a), Shape::Record(b)) if a.id == b.id => {
                if let Some(plan) = evolve_fields(a.id, &a.fields, &b.fields, &b.retired.0, wire)? {
                    wire.record_fields(a.id, &plan)?;
                }
                Ok(())
            }
            (Shape::Enum(a), Shape::Enum(b)) if a.id == b.id => {
                for v in &a.variants {
                    let found = b.variants.iter().find(|n| n.tag == v.tag);
                    let found = found.ok_or(DecodeError::UnknownVariant {
                        ty: a.id,
                        tag: v.tag,
                    })?;
                    let vid = variant_id(a.id, v.tag);
                    if let Some(plan) =
                        evolve_fields(vid, &v.fields, &found.fields, &found.retired.0, wire)?
                    {
                        if !found.planned.0 {
                            return Err(DecodeError::Reshaped { ty: a.id });
                        }
                        wire.record_fields(vid, &plan)?;
                    }
                }
                Ok(())
            }
            (a, b) if a == b => Ok(()),
            _ => Err(DecodeError::Reshaped { ty }),
        }
    }

    /// Where a value saved in this shape stops fitting `current`, a build's shape with
    /// its names. Without `lacks`, that is the first field that [`Shape::evolved`]
    /// refused as reshaped, or `None` where the difference is in no field. With it, it
    /// is the field `lacks.1` of the record or variant `lacks.0`, which a
    /// [`DecodeError`] says the save or the build lacks; one the build does not declare
    /// is given by its tag.
    #[doc(hidden)]
    pub fn reshaped(&self, current: &Shape, lacks: Option<(u64, u32)>) -> Option<Reshaped> {
        // The error does not say which place of a type it means, so a type in several
        // has grown only where it has in each.
        let pick = |found: &mut dyn Iterator<Item = Reshaped>| match lacks {
            None => found.next(),
            Some(_) => found.reduce(|a, b| Reshaped {
                grew: a.grew && b.grew,
                ..a
            }),
        };
        let within = |id: u64, saved: &[Field], now: &[Field], name: &dyn Fn(&str, u32) -> _| {
            if let Some((_, tag)) = lacks.filter(|(ty, _)| *ty == id) {
                let field = now.iter().find(|n| n.tag == tag);
                // Types of one name share an id. The one whose field has a default lacks none.
                if field.is_some_and(|n| n.default.is_some()) {
                    return None;
                }
                return Some(
                    field.map_or_else(|| name(&tag.to_string(), tag), |n| name(n.name, tag)),
                );
            }
            pick(&mut saved.iter().filter_map(|f| {
                let n = now.iter().find(|n| n.tag == f.tag)?;
                if lacks.is_some() {
                    return f.shape.reshaped(&n.shape, lacks);
                }
                let fits = f.shape.evolved(&n.shape, 0, &mut Wire::default()).is_ok();
                let below = || f.shape.reshaped(&n.shape, None);
                (!fits).then(|| below().unwrap_or_else(|| name(n.name, n.tag)))
            }))
        };
        match (self, current) {
            (Shape::Seq(a, _), Shape::Seq(b, _)) | (Shape::Option(a), Shape::Option(b)) => {
                a.reshaped(b, lacks)
            }
            (Shape::Array(a, n), Shape::Array(b, m)) if n == m => a.reshaped(b, lacks),
            (Shape::Record(a), Shape::Record(b)) if a.id == b.id => {
                within(a.id, &a.fields, &b.fields, &|field, tag| Reshaped {
                    ty: b.name,
                    field: field.to_string(),
                    tag,
                    grew: lacks.is_some() || b.fields.len() > a.fields.len(),
                })
            }
            (Shape::Enum(a), Shape::Enum(b)) if a.id == b.id => {
                let mut at = pick(&mut a.variants.iter().filter_map(|v| {
                    let now = b.variants.iter().find(|n| n.tag == v.tag)?;
                    let name = |field: &str, tag| Reshaped {
                        ty: b.name,
                        field: format!("{}.{field}", now.name),
                        tag,
                        grew: false,
                    };
                    let mut tags = v.fields.iter().map(|f| f.tag);
                    let moved = now.fields.iter().find(|n| tags.next() != Some(n.tag));
                    let moved = moved.filter(|_| lacks.is_none() && !now.planned.0);
                    within(variant_id(a.id, v.tag), &v.fields, &now.fields, &name)
                        .or_else(|| moved.map(|n| name(n.name, n.tag)))
                }))?;
                at.grew &= a.variants.len() == b.variants.len();
                Some(at)
            }
            _ => None,
        }
    }

    fn leaf(&self, r: &mut Reader, out: &mut String) -> Result<bool, DecodeError> {
        let _ = match self {
            Shape::Bool => write!(out, "{}", r.bool()?),
            Shape::U8 => write!(out, "{}", r.u8()?),
            Shape::U16 => write!(out, "{}", r.u16()?),
            Shape::U32 => write!(out, "{}", r.u32()?),
            Shape::U64 => write!(out, "{}", r.u64()?),
            Shape::I8 => write!(out, "{}", r.i8()?),
            Shape::I16 => write!(out, "{}", r.i16()?),
            Shape::I32 => write!(out, "{}", r.i32()?),
            Shape::I64 => write!(out, "{}", r.i64()?),
            Shape::F32 => write!(out, "{:?}", r.f32()?),
            Shape::F64 => write!(out, "{:?}", r.f64()?),
            Shape::Str(_) => write!(out, "{:?}", r.str()?),
            _ => return Ok(false),
        };
        Ok(true)
    }

    /// Advances over one value; refuses counts exceeding the remaining bytes.
    /// Repetitions of a zero-width shape take constant work.
    pub fn skip(&self, r: &mut Reader) -> Result<(), DecodeError> {
        #[cfg(debug_assertions)]
        {
            r.steps += 1;
        }
        match self {
            Shape::Bool => r.pass(1, true)?,
            Shape::U8 | Shape::I8 => r.pass(1, false)?,
            Shape::U16 | Shape::I16 => r.pass(2, false)?,
            Shape::U32 | Shape::I32 | Shape::F32 => r.pass(4, false)?,
            Shape::U64 | Shape::I64 | Shape::F64 => r.pass(8, false)?,
            Shape::Str(_) => {
                r.str()?;
            }
            Shape::Seq(item, _) => item.skip_many(r.u32()?, r)?,
            Shape::Array(item, n) => item.skip_many(*n, r)?,
            Shape::Option(item) => {
                if r.bool()? {
                    item.skip(r)?;
                }
            }
            Shape::Record(record) => {
                for field in &record.fields {
                    field.shape.skip(r)?;
                }
            }
            Shape::Enum(e) => {
                for field in &Self::variant(e, r)?.fields {
                    field.shape.skip(r)?;
                }
            }
        }
        Ok(())
    }

    fn skip_many(&self, n: u32, r: &mut Reader) -> Result<(), DecodeError> {
        let least = self.least();
        if r.fault() != CodecFault::CountUnbounded {
            if least == 0 {
                return Ok(());
            }
            if u64::from(n).saturating_mul(least) > r.rest().len() as u64 {
                return Err(DecodeError::End { at: r.position() });
            }
        }
        for _ in 0..n {
            self.skip(r)?;
        }
        Ok(())
    }

    /// The fewest bytes a value of this shape takes, or one where it takes
    /// some: zero only for records and arrays of nothing else.
    pub fn least(&self) -> u64 {
        let add = |sum: u64, f: &Field| sum.saturating_add(f.shape.least());
        match self {
            Shape::Array(item, n) => item.least().saturating_mul(u64::from(*n)),
            Shape::Record(r) => r.fields.iter().fold(0, add),
            _ => 1,
        }
    }

    fn variant<'s>(e: &'s Enum, r: &mut Reader) -> Result<&'s Variant, DecodeError> {
        let tag = r.u32()?;
        let found = e.variants.iter().find(|v| v.tag == tag);
        found.ok_or(DecodeError::UnknownVariant { ty: e.id, tag })
    }

    /// Reads one value of this shape and writes it as text.
    pub fn render(&self, r: &mut Reader, out: &mut String) -> Result<(), DecodeError> {
        let mut hollow = r.rest().len() as u64;
        self.render_with(r, out, &mut hollow)
    }

    fn render_with(
        &self,
        r: &mut Reader,
        out: &mut String,
        hollow: &mut u64,
    ) -> Result<(), DecodeError> {
        if self.leaf(r, out)? {
            return Ok(());
        }
        let fields = |fields: &[Field], r: &mut Reader, out: &mut String, hollow: &mut u64| {
            out.push('{');
            for (i, f) in fields.iter().enumerate() {
                out.push_str(if i == 0 { "" } else { ", " });
                label(out, f.name, f.tag);
                out.push_str(": ");
                f.shape.render_with(r, out, hollow)?;
            }
            out.push('}');
            Ok(())
        };
        match self {
            Shape::Seq(item, _) | Shape::Array(item, _) => {
                let at = r.position();
                let n = if let Shape::Array(_, n) = self {
                    *n as usize
                } else {
                    r.count()?
                };
                if n > 0 && item.least() == 0 {
                    charge(hollow, n as u64, at)?;
                }
                out.push('[');
                for i in 0..n {
                    out.push_str(if i == 0 { "" } else { ", " });
                    item.render_with(r, out, hollow)?;
                }
                out.push(']');
                Ok(())
            }
            Shape::Option(item) => match r.bool()? {
                true => item.render_with(r, out, hollow),
                false => {
                    out.push_str("none");
                    Ok(())
                }
            },
            Shape::Record(record) => fields(&record.fields, r, out, hollow),
            Shape::Enum(e) => {
                let v = Self::variant(e, r)?;
                label(out, v.name, v.tag);
                if v.fields.is_empty() {
                    Ok(())
                } else {
                    fields(&v.fields, r, out, hollow)
                }
            }
            _ => unreachable!("leaves were rendered above"),
        }
    }

    /// Reads one value of this shape from each reader and reports the first place
    /// they differ: field and variant tags and sequence indices in `path`, and both
    /// values as text. Options add no step; a changed variant names the enum itself.
    pub fn first_difference(
        &self,
        a: &mut Reader,
        b: &mut Reader,
        path: &mut Vec<u32>,
    ) -> Result<Option<(String, String)>, DecodeError> {
        let (mut hollow_a, mut hollow_b) = (a.rest().len() as u64, b.rest().len() as u64);
        self.first_difference_with(a, b, path, &mut hollow_a, &mut hollow_b)
    }

    fn first_difference_with(
        &self,
        a: &mut Reader,
        b: &mut Reader,
        path: &mut Vec<u32>,
        hollow_a: &mut u64,
        hollow_b: &mut u64,
    ) -> Result<Option<(String, String)>, DecodeError> {
        let differ = |x: String, y: String| Ok((x != y).then_some((x, y)));
        let within = |fields: &[Field],
                      a: &mut Reader,
                      b: &mut Reader,
                      path: &mut Vec<u32>,
                      ha: &mut u64,
                      hb: &mut u64| {
            for f in fields {
                path.push(f.tag);
                if let Some(found) = f.shape.first_difference_with(a, b, path, ha, hb)? {
                    return Ok(Some(found));
                }
                path.pop();
            }
            Ok(None)
        };
        match self {
            Shape::Seq(item, _) | Shape::Array(item, _) => {
                let (at_a, at_b) = (a.position(), b.position());
                let (n, m) = match self {
                    Shape::Array(_, n) => (*n as usize, *n as usize),
                    _ => (a.count()?, b.count()?),
                };
                if item.least() == 0 {
                    if n > 0 {
                        charge(hollow_a, n as u64, at_a)?;
                    }
                    if m > 0 {
                        charge(hollow_b, m as u64, at_b)?;
                    }
                }
                if n != m {
                    return differ(format!("{n} items"), format!("{m} items"));
                }
                for i in 0..n {
                    path.push(i as u32);
                    if let Some(found) =
                        item.first_difference_with(a, b, path, hollow_a, hollow_b)?
                    {
                        return Ok(Some(found));
                    }
                    path.pop();
                }
                Ok(None)
            }
            Shape::Option(item) => match (a.bool()?, b.bool()?) {
                (true, true) => item.first_difference_with(a, b, path, hollow_a, hollow_b),
                (x, y) => {
                    let text = |set| if set { "some" } else { "none" }.to_string();
                    differ(text(x), text(y))
                }
            },
            Shape::Record(record) => within(&record.fields, a, b, path, hollow_a, hollow_b),
            Shape::Enum(e) => {
                let (va, vb) = (Self::variant(e, a)?, Self::variant(e, b)?);
                if va.tag != vb.tag {
                    let text = |v: &Variant| {
                        let mut s = String::new();
                        label(&mut s, v.name, v.tag);
                        s
                    };
                    return differ(text(va), text(vb));
                }
                path.push(va.tag);
                let found = within(&va.fields, a, b, path, hollow_a, hollow_b)?;
                if found.is_none() {
                    path.pop();
                }
                Ok(found)
            }
            _ => {
                let (mut x, mut y) = (String::new(), String::new());
                self.leaf(a, &mut x)?;
                self.leaf(b, &mut y)?;
                differ(x, y)
            }
        }
    }

    /// The first two incompatible layouts under one wire identity. Types with
    /// a shared id use their encoded layout as their identity. Names and other
    /// build metadata alone cannot make two wire layouts different.
    #[doc(hidden)]
    pub fn layout_conflict<'a>(
        mut roots: impl Iterator<Item = &'a Shape>,
        shared_ids: &[u64],
    ) -> Option<(&'a Shape, &'a Shape)> {
        fn bytes(shape: &Shape) -> Vec<u8> {
            let mut writer = Writer::new();
            shape.encode(&mut writer);
            writer.into_bytes()
        }
        fn visit<'a>(
            shape: &'a Shape,
            seen: &mut crate::OrderedMap<u64, &'a Shape>,
            shared_ids: &[u64],
        ) -> Result<(), (&'a Shape, &'a Shape)> {
            let mut id = match shape {
                Shape::Record(r) => r.id,
                Shape::Enum(e) => e.id,
                Shape::Seq(s, _) | Shape::Array(s, _) | Shape::Option(s) => {
                    return visit(s, seen, shared_ids)
                }
                _ => return Ok(()),
            };
            if shared_ids.contains(&id) {
                id = crate::fnv1a(&bytes(shape));
            }
            if let Some(&previous) = seen.get(&id) {
                if previous != shape && bytes(previous) != bytes(shape) {
                    return Err((previous, shape));
                }
            } else {
                seen.insert(id, shape);
            }
            let descend = |field: &'a Field| visit(&field.shape, seen, shared_ids);
            match shape {
                Shape::Record(r) => r.fields.iter().try_for_each(descend),
                Shape::Enum(e) => e
                    .variants
                    .iter()
                    .flat_map(|v| &v.fields)
                    .try_for_each(descend),
                _ => unreachable!(),
            }
        }
        let mut seen = crate::OrderedMap::new();
        roots
            .try_for_each(|s| visit(s, &mut seen, shared_ids))
            .err()
    }

    /// The path to `node` from `root`, the name this shape is held under: its
    /// fields and variants named as `path_names` names them, entering options,
    /// sequences and arrays without a step. `node` is found by its address, so an
    /// equal shape that is not one of this shape's own nodes has no path.
    #[doc(hidden)]
    pub fn path_to(&self, node: &Shape, root: &str) -> Option<String> {
        fn step(
            out: &mut String,
            name: &str,
            tag: u32,
            then: impl FnOnce(&mut String) -> bool,
        ) -> bool {
            let at = out.len();
            out.push('.');
            label(out, name, tag);
            then(out) || {
                out.truncate(at);
                false
            }
        }
        fn within(fields: &[Field], node: &Shape, out: &mut String) -> bool {
            let mut fields = fields.iter();
            fields.any(|f| step(out, f.name, f.tag, |out| walk(&f.shape, node, out)))
        }
        fn walk(shape: &Shape, node: &Shape, out: &mut String) -> bool {
            match shape {
                _ if std::ptr::eq(shape, node) => true,
                Shape::Seq(s, _) | Shape::Array(s, _) | Shape::Option(s) => walk(s, node, out),
                Shape::Record(r) => within(&r.fields, node, out),
                Shape::Enum(e) => e
                    .variants
                    .iter()
                    .any(|v| step(out, v.name, v.tag, |out| within(&v.fields, node, out))),
                _ => false,
            }
        }
        let mut out = root.to_string();
        walk(self, node, &mut out).then_some(out)
    }

    /// Names a difference path's fields and variants, joined by dots, entering
    /// options without a step. Sequence indices and unnamed payload fields are
    /// numbers: `choices.1.Named.hp` or `choice.Tuple.0`.
    pub fn path_names(&self, path: &[u32]) -> String {
        let (mut shape, mut out) = (self, String::new());
        let mut payload = None;
        for (i, tag) in path.iter().enumerate() {
            out.push_str(if i == 0 { "" } else { "." });
            while let Shape::Option(item) = shape {
                shape = item;
            }
            let fields = if let Some(fields) = payload.take() {
                fields
            } else {
                match shape {
                    Shape::Enum(e) => {
                        if let Some(v) = e.variants.iter().find(|v| v.tag == *tag) {
                            label(&mut out, v.name, v.tag);
                            payload = Some(&v.fields[..]);
                            continue;
                        }
                        &[]
                    }
                    Shape::Record(record) => &record.fields[..],
                    Shape::Seq(item, _) | Shape::Array(item, _) => {
                        shape = item;
                        &[]
                    }
                    _ => &[],
                }
            };
            match fields.iter().find(|f| f.tag == *tag) {
                Some(f) => {
                    label(&mut out, f.name, f.tag);
                    shape = &f.shape;
                }
                None => {
                    let _ = write!(out, "{tag}");
                }
            }
        }
        out
    }
}

/// A hole a value is converted around (LLP 1183.004 K17, K32): its path from
/// the value's root (a field's tag in a record or in a variant's payload, an
/// index in an array or a sequence, zero for an option's value), and its index.
pub type Hole<'p> = (&'p [u32], u32);

/// What [`Shape::convert`] reads and writes.
pub enum Bytes<'w> {
    /// The input lacks each hole's value; it is written in the build's layout.
    Write(&'w mut Writer),
    /// The input lacks each hole's value and is in the build's layout: it is
    /// read, and nothing is written.
    Locate,
    /// The input holds a value at each hole and is in the build's layout: each
    /// hole's value is read past, and nothing is written.
    Filled,
}

/// A hole as [`Shape::convert`] placed it: its index; the order it was met in
/// the input; its offset in the output, or in the input where nothing is
/// written; the input's offset after it; and the build's shape there.
#[derive(Clone, Copy, Debug)]
pub struct Placed<'s> {
    pub hole: u32,
    pub met: u32,
    pub at: usize,
    pub end: usize,
    pub shape: &'s Shape,
}

struct Conv<'b, 'w> {
    bytes: &'b mut Bytes<'w>,
    met: u32,
    /// What growing sequences of zero-width items may still count in this row.
    hollow: u64,
}

impl Conv<'_, '_> {
    fn write(&mut self, bytes: &[u8]) {
        if let Bytes::Write(w) = self.bytes {
            w.raw(bytes);
        }
    }

    /// A count is refused only where no valid value has it: over the build's
    /// capacity; or with more items holding no hole than the bytes that remain
    /// hold at their least width. A growing sequence of zero-width items is no
    /// type a build has (`Vec<T>::shape`), so one a carried schema claims is
    /// charged a byte of the row's, or one of its holes, an item.
    fn count(&mut self, n: u32, a: &Shape, cap: u32, holes: usize, r: &Reader) -> Done {
        let (rest, least, at) = (r.rest().len() as u64, a.least(), r.position() - 4);
        let bare = u64::from(n).saturating_sub(holes as u64);
        let at_least = match r.fault() {
            CodecFault::CountUnbounded => return Ok(()),
            CodecFault::CountInBytes => u64::from(n) > rest,
            _ => bare.saturating_mul(least) > rest,
        };
        let hollow = u64::from(n) * u64::from(least == 0 && cap == Cap::NONE.0);
        let what = "a count the bytes that remain can hold";
        match self.hollow.checked_sub(hollow) {
            Some(left) if !at_least => self.hollow = left,
            _ => return Err(DecodeError::Invalid { at, what }),
        }
        let (capacity, len) = (cap as usize, n as usize);
        let over = DecodeError::TooLong { capacity, len };
        (n <= cap).then_some(()).ok_or(over)
    }

    /// A field the input lacks: its default's encoding, or refused.
    fn absent(&mut self, ty: u64, f: &Field) -> Result<(), DecodeError> {
        let tag = f.tag;
        let given = f.default.ok_or(DecodeError::MissingField { ty, tag })?;
        if let Bytes::Write(w) = self.bytes {
            given(w);
        }
        Ok(())
    }
}

/// The holes, sorted by path, whose step at `depth` is `step`.
fn within<'h, 'p, const HOLES: bool>(
    holes: &'h [Hole<'p>],
    depth: usize,
    step: u32,
) -> &'h [Hole<'p>] {
    if !HOLES {
        return &[];
    }
    let lo = holes.partition_point(|h| h.0[depth] < step);
    &holes[lo..lo + holes[lo..].partition_point(|h| h.0[depth] == step)]
}

impl Shape {
    /// Converts one value written in this shape, a carried one, to the layout
    /// of `now`, the build's (LLP 1183.004 K32), around holes at `holes`, which
    /// are sorted by path and none under another, as `bytes` says; appends each
    /// hole as it stands in the output to `placed`, in the build's order. A
    /// record's fields are written in the build's order by tag, a field the
    /// build added as its default's encoding, and leaves are copied. At a hole
    /// nothing is read or written: what a hole holds is never read, so a field
    /// added under one needs no default. Refused: a field added with no default
    /// where the value lacks it; a field, variant or shape `now` has not; a hole
    /// at a place the value has not, under a `none`, past a sequence's end or in
    /// a variant the bytes do not hold; a sequence's count no value has
    /// (`Conv::count`). The work is the value's bytes, and at each place holes
    /// are under, two searches of them: zero-width items that hold no hole are
    /// walked once, whatever their count.
    #[inline]
    pub fn convert<'s>(
        &self,
        now: &'s Shape,
        r: &mut Reader,
        holes: &[Hole],
        bytes: &mut Bytes,
        placed: &mut Vec<Placed<'s>>,
    ) -> Result<(), DecodeError> {
        let hollow = (r.rest().len() + holes.len()) as u64;
        let c = &mut Conv {
            bytes,
            met: 0,
            hollow,
        };
        if holes.is_empty() {
            self.conv::<true, false>(now, r, holes, 0, c, placed)
        } else {
            self.conv::<true, true>(now, r, holes, 0, c, placed)
        }
    }

    /// Finds holes in this build's own layout without linking schema conversion.
    /// Refuses the same malformed values and paths as `convert`; `filled` reads
    /// each hole's value as well, to report both ends of its span.
    pub fn locate<'s>(
        &'s self,
        r: &mut Reader,
        holes: &[Hole],
        filled: bool,
        placed: &mut Vec<Placed<'s>>,
    ) -> Result<(), DecodeError> {
        let hollow = (r.rest().len() + holes.len()) as u64;
        let mut bytes = if filled { Bytes::Filled } else { Bytes::Locate };
        let c = &mut Conv {
            bytes: &mut bytes,
            met: 0,
            hollow,
        };
        self.conv::<false, true>(self, r, holes, 0, c, placed)
    }

    fn conv<'s, const EVOLVE: bool, const HOLES: bool>(
        &self,
        now: &'s Shape,
        r: &mut Reader,
        holes: &[Hole],
        depth: usize,
        c: &mut Conv,
        placed: &mut Vec<Placed<'s>>,
    ) -> Result<(), DecodeError> {
        #[cfg(debug_assertions)]
        let () = r.steps += 1;
        let (start, rest) = (r.position(), r.rest());
        let misplaced = DecodeError::Invalid {
            at: start,
            what: "a hole at a place the value has",
        };
        if let Some(&(_, hole)) = holes.first().filter(|h| HOLES && h.0.len() == depth) {
            if holes.len() > 1 {
                return Err(misplaced);
            }
            let at = match &c.bytes {
                Bytes::Write(w) => w.as_bytes().len(),
                Bytes::Locate => start,
                Bytes::Filled => {
                    now.conv::<EVOLVE, HOLES>(now, r, &[], depth, c, placed)?;
                    start
                }
            };
            let (met, end) = (c.met, r.position());
            placed.push(Placed {
                hole,
                met,
                at,
                end,
                shape: now,
            });
            c.met += 1;
            return Ok(());
        }
        let mut under = 0;
        let mut item = |old: &Shape, new: &'s Shape, step: u32, r: &mut Reader, c: &mut Conv| {
            let here = within::<HOLES>(holes, depth, step);
            under += here.len();
            old.conv::<EVOLVE, HOLES>(new, r, here, depth + 1, c, placed)
        };
        match (self, now) {
            (Shape::Option(a), Shape::Option(b)) => {
                let set = r.bool()?;
                if EVOLVE {
                    c.write(&[set as u8]);
                }
                if set {
                    item(a, b, 0, r, c)?;
                }
            }
            (Shape::Array(a, n), Shape::Array(b, m)) if n == m => {
                (0..*n).try_for_each(|i| item(a, b, i, r, c))?;
            }
            (Shape::Seq(a, _), Shape::Seq(b, cap)) => {
                let n = r.u32()?;
                c.count(n, a, cap.0, holes.len(), r)?;
                if EVOLVE {
                    c.write(&n.to_le_bytes());
                }
                if a.least().max(b.least()) > 0 || r.fault() == CodecFault::CountUnbounded {
                    (0..n).try_for_each(|i| item(a, b, i, r, c))?;
                } else if !HOLES {
                    if n > 0 {
                        item(a, b, 0, r, c)?;
                    }
                } else {
                    // Items of no width that hold no hole are alike: one is walked.
                    let held = holes.iter().map(|h| h.0[depth]).take_while(|i| *i < n);
                    let mut held: Vec<u32> = held.collect();
                    held.dedup();
                    let free = (0..n).find(|i| held.get(*i as usize) != Some(i));
                    held.extend(free);
                    held.into_iter().try_for_each(|i| item(a, b, i, r, c))?;
                }
            }
            (Shape::Record(a), Shape::Record(b)) if a.id == b.id => {
                under = fields::<EVOLVE, HOLES>(
                    a.id,
                    &a.fields,
                    &b.fields,
                    &b.retired.0,
                    r,
                    holes,
                    depth,
                    c,
                    placed,
                )?;
            }
            (Shape::Enum(a), Shape::Enum(b)) if a.id == b.id => {
                let v = Self::variant(a, r)?;
                let found = b.variants.iter().find(|n| n.tag == v.tag);
                let (ty, tag) = (a.id, v.tag);
                let found = found.ok_or(DecodeError::UnknownVariant { ty, tag })?;
                if EVOLVE {
                    c.write(&tag.to_le_bytes());
                }
                let ty = variant_id(ty, tag);
                under = fields::<EVOLVE, HOLES>(
                    ty,
                    &v.fields,
                    &found.fields,
                    &found.retired.0,
                    r,
                    holes,
                    depth,
                    c,
                    placed,
                )?;
            }
            (a, b) if a == b && LEAVES.contains(a) => {
                a.skip(r)?;
                if EVOLVE {
                    c.write(&rest[..r.position() - start]);
                }
            }
            _ => return Err(DecodeError::Reshaped { ty: 0 }),
        }
        match under == holes.len() {
            true => Ok(()),
            false => Err(misplaced),
        }
    }
}

/// A record's or a variant's fields, read in the order `old` wrote them and
/// written in `now`'s; retired tags are skipped by their saved shape; the holes
/// under kept fields are counted (LLP 1183.017 S1).
#[allow(clippy::too_many_arguments)]
fn fields<'s, const EVOLVE: bool, const HOLES: bool>(
    ty: u64,
    old: &[Field],
    now: &'s [Field],
    retired: &[u32],
    r: &mut Reader,
    holes: &[Hole],
    depth: usize,
    c: &mut Conv,
    placed: &mut Vec<Placed<'s>>,
) -> Result<usize, DecodeError> {
    if !EVOLVE {
        let mut under = 0;
        for f in now {
            let here = within::<HOLES>(holes, depth, f.tag);
            under += here.len();
            f.shape
                .conv::<false, HOLES>(&f.shape, r, here, depth + 1, c, placed)?;
        }
        return Ok(under);
    }
    let mut to: Vec<Option<usize>> = Vec::with_capacity(old.len());
    for f in old {
        if let Some(found) = now.iter().position(|n| n.tag == f.tag) {
            to.push(Some(found));
        } else if retired.contains(&f.tag) {
            to.push(None);
        } else {
            return Err(DecodeError::UnknownField { ty, tag: f.tag });
        }
    }
    let kept_in_order = {
        let mut prev: Option<usize> = None;
        let mut ordered = true;
        for target in to.iter().flatten() {
            if prev.is_some_and(|p| *target <= p) {
                ordered = false;
                break;
            }
            prev = Some(*target);
        }
        ordered
    };
    let mut under = 0;
    if kept_in_order {
        let mut emitted = 0usize;
        for (o, target) in old.iter().zip(&to) {
            let Some(&idx) = target.as_ref() else {
                // Retired field: skip its saved bytes and omit from output.
                o.shape.skip(r)?;
                continue;
            };
            while emitted < idx {
                c.absent(ty, &now[emitted])?;
                emitted += 1;
            }
            let f = &now[idx];
            let here = within::<HOLES>(holes, depth, f.tag);
            under += here.len();
            o.shape
                .conv::<EVOLVE, HOLES>(&f.shape, r, here, depth + 1, c, placed)?;
            emitted = idx + 1;
        }
        while emitted < now.len() {
            c.absent(ty, &now[emitted])?;
            emitted += 1;
        }
        return Ok(under);
    }
    // Reordered: each kept field converted apart, retired fields skipped, then written in build order.
    if !matches!(c.bytes, Bytes::Write(_)) {
        return Err(DecodeError::Reshaped { ty });
    }
    let mut parts = Vec::with_capacity(old.len());
    for (o, target) in old.iter().zip(&to) {
        let Some(&t) = target.as_ref() else {
            o.shape.skip(r)?;
            continue;
        };
        let (mut w, mut p) = (Writer::new(), Vec::new());
        let here = within::<HOLES>(holes, depth, o.tag);
        under += here.len();
        let sub = &mut Conv {
            bytes: &mut Bytes::Write(&mut w),
            met: c.met,
            hollow: c.hollow,
        };
        o.shape
            .conv::<EVOLVE, HOLES>(&now[t].shape, r, here, depth + 1, sub, &mut p)?;
        (c.met, c.hollow) = (sub.met, sub.hollow);
        parts.push((t, w, p));
    }
    let Bytes::Write(out) = c.bytes else {
        unreachable!("a reordered record is written")
    };
    for (i, f) in now.iter().enumerate() {
        match parts.iter().find(|p| p.0 == i) {
            Some((_, w, p)) => {
                let base = out.as_bytes().len();
                out.raw(w.as_bytes());
                if HOLES {
                    placed.extend(p.iter().map(|h| Placed {
                        at: h.at + base,
                        ..*h
                    }));
                }
            }
            None => {
                let given = f
                    .default
                    .ok_or(DecodeError::MissingField { ty, tag: f.tag })?;
                given(out);
            }
        }
    }
    Ok(under)
}
