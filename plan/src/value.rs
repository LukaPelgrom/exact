//! Runtime values and the canonical value encoding used by the data pool.
//!
//! @ref LLP 1004 D3 (closed types, `Option`-only absence) / D4 (a resource's
//! value crosses the seam as bytes and is `shape`-validated there)
//!
//! A value is one of a closed set: number (f64), bool, string, unit, option,
//! list, record. Records carry fields by position; the plan's `types` table
//! names them. Absence is `Option` and nothing else.

use crate::bytes::{Reader, Writer};
use crate::{FieldsRange, HeapStr, InlineStr, Items, Plan, PlanError, Str, TypeKind, TypesId};
use alloc::{rc::Rc, string::String, vec, vec::Vec};

/// The pattern for text, whichever variant holds it: match text as
/// `v @ str_value!()` and read it with [`Value::text`] or
/// [`Value::as_str`], so no caller names one variant alone.
#[macro_export]
macro_rules! str_value {
    () => {
        $crate::Value::HeapStr(_) | $crate::Value::InlineStr(_)
    };
}

/// A runtime value.
///
/// Text is two variants, one meaning: [`Value::InlineStr`] holds up to
/// [`InlineStr::CAP`] bytes in the value itself and [`Value::HeapStr`] the
/// rest, shared by count. Construction picks ([`Value::str`], `From`); both
/// payloads are opaque, so text is read through [`Value::as_str`] and
/// nothing outside this crate matches either variant for its text. A
/// wildcard arm that meant "not text" must name both, or ask `is_str`
/// (LLP 1017.003 §"The value's text").
#[derive(Clone)]
pub enum Value {
    /// IEEE 754 binary64.
    Number(f64),
    /// A boolean.
    Bool(bool),
    /// UTF-8 text longer than [`InlineStr::CAP`] bytes.
    HeapStr(HeapStr),
    /// UTF-8 text of up to [`InlineStr::CAP`] bytes, held inline.
    InlineStr(InlineStr),
    /// The unit value.
    Unit,
    /// `none` or `some(v)`.
    Option(Option<Rc<Value>>),
    /// An ordered list.
    List(Items),
    /// A record; fields by position per its type.
    Record(Items),
}

/// The derived text, with the number printed by exact-num (LLP 1047 §6).
impl core::fmt::Debug for Value {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Value::Number(n) => f
                .debug_tuple("Number")
                .field(&exact_num::ShortestDebug(*n))
                .finish(),
            Value::Bool(b) => f.debug_tuple("Bool").field(b).finish(),
            Value::HeapStr(_) | Value::InlineStr(_) => f
                .debug_tuple("Str")
                .field(&self.as_str().unwrap_or_default())
                .finish(),
            Value::Unit => f.write_str("Unit"),
            Value::Option(o) => f.debug_tuple("Option").field(o).finish(),
            Value::List(items) => f.debug_tuple("List").field(items).finish(),
            Value::Record(fields) => f.debug_tuple("Record").field(fields).finish(),
        }
    }
}

/// Structural equality; text by its bytes, whichever variant holds it.
impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        match (self, other) {
            // Inline bytes are canonical (unused space is zeroed). Comparing
            // their storage needs no UTF-8 validation, including on a miss.
            (Value::InlineStr(a), Value::InlineStr(b)) => a == b,
            (Value::HeapStr(a), Value::HeapStr(b)) => a == b,
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Unit, Value::Unit) => true,
            (Value::Option(a), Value::Option(b)) => a == b,
            (Value::List(a), Value::List(b)) | (Value::Record(a), Value::Record(b)) => a == b,
            (a, b) => matches!((a.str_bytes(), b.str_bytes()), (Some(x), Some(y)) if x == y),
        }
    }
}

impl From<&str> for Value {
    #[inline]
    fn from(s: &str) -> Value {
        Value::str(s)
    }
}

impl From<String> for Value {
    #[inline]
    fn from(s: String) -> Value {
        Value::str(&s)
    }
}

/// Shared text becomes a value; short text is held inline instead (the
/// allocation is released when `s` was its last holder).
impl From<Str> for Value {
    #[inline]
    fn from(s: Str) -> Value {
        match InlineStr::new(&s) {
            Some(inline) => Value::InlineStr(inline),
            None => Value::HeapStr(HeapStr(s)),
        }
    }
}

impl Default for Value {
    /// `Unit` — the value of a statement body.
    fn default() -> Value {
        Value::Unit
    }
}

impl Value {
    /// A string value: inline when it fits, else shared.
    #[inline]
    pub fn str(s: &str) -> Value {
        match InlineStr::new(s) {
            Some(inline) => Value::InlineStr(inline),
            None => Value::HeapStr(HeapStr(Str::from(s))),
        }
    }

    /// The text, for an arm that matched `str_value!()`; empty for any
    /// other value.
    #[inline]
    pub fn text(&self) -> &str {
        self.as_str().unwrap_or_default()
    }

    /// Shared text whatever its length: what construction never makes for
    /// short text, so a consumer's tests can hold the two forms of one text
    /// side by side. Not for use outside tests.
    #[doc(hidden)]
    pub fn str_shared_for_tests(s: &str) -> Value {
        Value::HeapStr(HeapStr(Str::from(s)))
    }

    /// The text's length in bytes, read without checking it is UTF-8 (it
    /// is by construction); 0 for any other value.
    #[inline]
    pub fn text_len(&self) -> usize {
        match self {
            Value::HeapStr(s) => s.0.len(),
            Value::InlineStr(s) => s.len(),
            _ => 0,
        }
    }

    /// Whether the value is text.
    #[inline]
    pub fn is_str(&self) -> bool {
        matches!(self, Value::HeapStr(_) | Value::InlineStr(_))
    }

    /// The text as shared text: the value's own allocation, or a new one for
    /// inline text. For a caller that keeps text beyond the value.
    pub fn to_shared_str(&self) -> Option<Str> {
        match self {
            Value::HeapStr(s) => Some(s.0.clone()),
            Value::InlineStr(s) => Some(Str::from(s.as_str())),
            _ => None,
        }
    }

    /// Whether two texts are the same object: one allocation, or equal
    /// inline bytes (equal text, indistinguishable). `false` when either
    /// is not text.
    #[inline]
    pub fn same_str(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::HeapStr(a), Value::HeapStr(b)) => Str::ptr_eq(&a.0, &b.0),
            (Value::InlineStr(a), Value::InlineStr(b)) => a == b,
            _ => false,
        }
    }

    /// How many hold shared text's allocation; `None` for inline text,
    /// which has none, and for anything that is not text.
    pub fn str_strong_count(&self) -> Option<usize> {
        match self {
            Value::HeapStr(s) => Some(Str::strong_count(&s.0)),
            _ => None,
        }
    }

    /// An identity for hashing what [`Value::same_str`] compares: the
    /// allocation, or the inline text's bytes.
    #[inline]
    pub fn str_identity(&self) -> Option<u64> {
        match self {
            Value::HeapStr(s) => Some(s.0.addr() as u64),
            Value::InlineStr(s) => Some(s.hash() | 1),
            _ => None,
        }
    }

    #[inline]
    fn str_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::HeapStr(s) => Some(s.0.as_bytes()),
            Value::InlineStr(s) => Some(s.as_bytes()),
            _ => None,
        }
    }

    /// `some(v)`.
    pub fn some(v: Value) -> Value {
        Value::Option(Some(Rc::new(v)))
    }

    /// `none`.
    pub const NONE: Value = Value::Option(None);

    /// A record from its fields in order.
    pub fn record(fields: Vec<Value>) -> Value {
        Value::Record(Items::from(fields))
    }

    /// A list.
    pub fn list(items: Vec<Value>) -> Value {
        Value::List(Items::from(items))
    }

    /// The number, if it is one.
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// The text, if it is one: the one way text is read (both variants).
    #[inline]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::HeapStr(s) => Some(&s.0),
            Value::InlineStr(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// The boolean, if it is one.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Check a value against its plan type at a data seam or in compiled data.
    /// Numbers must be finite.
    pub fn conforms(&self, plan: &Plan, ty: TypesId) -> bool {
        self.conforms_finite(plan, ty, true)
    }

    /// Check a compiler-supplied argument or captured prop against its plan type.
    /// Infinities and NaN are allowed.
    pub fn typed(&self, plan: &Plan, ty: TypesId) -> bool {
        self.conforms_finite(plan, ty, false)
    }

    #[inline]
    fn conforms_string(&self, plan: &Plan, fields: FieldsRange) -> bool {
        if fields.is_empty() {
            return true;
        }
        let bytes = self.str_bytes().expect("matched a string");
        fields
            .iter()
            .any(|f| plan.str(plan.field(f).name).as_bytes() == bytes)
    }

    fn conforms_finite(&self, plan: &Plan, ty: TypesId, finite: bool) -> bool {
        let row = plan.type_(ty);
        match (row.kind, self) {
            (TypeKind::Number, Value::Number(n)) => !finite || n.is_finite(),
            (TypeKind::Bool, Value::Bool(_)) => true,
            (TypeKind::String, Value::HeapStr(_) | Value::InlineStr(_)) => {
                self.conforms_string(plan, row.fields)
            }
            (TypeKind::Unit, Value::Unit) => true,
            (TypeKind::Option, Value::Option(None)) => true,
            (TypeKind::Option, Value::Option(Some(v))) => {
                row.elem.is_some_and(|e| v.conforms_finite(plan, e, finite))
            }
            (TypeKind::List, Value::List(items)) => row.elem.is_some_and(|e| {
                if plan.list_length_violation(ty, items.len()).is_some() {
                    return false;
                }
                let elem_row = plan.type_(e);
                match elem_row.kind {
                    TypeKind::Number => items
                        .iter()
                        .all(|v| matches!(v, Value::Number(n) if !finite || n.is_finite())),
                    TypeKind::Bool => items.iter().all(|v| matches!(v, Value::Bool(_))),
                    TypeKind::String if elem_row.fields.is_empty() => {
                        items.iter().all(Value::is_str)
                    }
                    TypeKind::Record if elem_row.fields.len <= 16 => {
                        #[derive(Clone, Copy)]
                        enum Spec {
                            Num,
                            Bool,
                            Str,
                            EnumStr(FieldsRange),
                            OptStr,
                            OptNum,
                            OptBool,
                            StrList(TypesId),
                            Other(TypesId),
                        }
                        let start = elem_row.fields.start as usize;
                        let count = elem_row.fields.len as usize;
                        let mut specs = [Spec::Bool; 16];
                        for (dst, f) in specs[..count]
                            .iter_mut()
                            .zip(&plan.fields[start..start + count])
                        {
                            let fr = plan.type_(f.ty);
                            *dst = match fr.kind {
                                TypeKind::Number => Spec::Num,
                                TypeKind::Bool => Spec::Bool,
                                TypeKind::String if fr.fields.is_empty() => Spec::Str,
                                TypeKind::String => Spec::EnumStr(fr.fields),
                                TypeKind::Option => match fr.elem.map(|oe| plan.type_(oe)) {
                                    Some(o)
                                        if o.kind == TypeKind::String && o.fields.is_empty() =>
                                    {
                                        Spec::OptStr
                                    }
                                    Some(o) if o.kind == TypeKind::Number => Spec::OptNum,
                                    Some(o) if o.kind == TypeKind::Bool => Spec::OptBool,
                                    _ => Spec::Other(f.ty),
                                },
                                TypeKind::List
                                    if fr.elem.is_some_and(|le| {
                                        let l = plan.type_(le);
                                        l.kind == TypeKind::String && l.fields.is_empty()
                                    }) =>
                                {
                                    Spec::StrList(f.ty)
                                }
                                _ => Spec::Other(f.ty),
                            };
                        }
                        let specs = &specs[..count];
                        items.iter().all(|item| {
                            let Value::Record(values) = item else {
                                return false;
                            };
                            values.len() == count
                                && specs.iter().zip(values.iter()).all(|(&s, v)| match (s, v) {
                                    (Spec::Num, Value::Number(n)) => !finite || n.is_finite(),
                                    (Spec::Bool, Value::Bool(_)) => true,
                                    (Spec::Str, Value::HeapStr(_) | Value::InlineStr(_)) => true,
                                    (Spec::EnumStr(r), Value::HeapStr(_) | Value::InlineStr(_)) => {
                                        v.conforms_string(plan, r)
                                    }
                                    (
                                        Spec::OptStr | Spec::OptNum | Spec::OptBool,
                                        Value::Option(None),
                                    ) => true,
                                    (Spec::OptStr, Value::Option(Some(x))) => x.is_str(),
                                    (Spec::OptNum, Value::Option(Some(x))) => {
                                        matches!(&**x, Value::Number(n) if !finite || n.is_finite())
                                    }
                                    (Spec::OptBool, Value::Option(Some(x))) => {
                                        matches!(&**x, Value::Bool(_))
                                    }
                                    (Spec::StrList(lty), Value::List(xs)) => {
                                        plan.list_length_violation(lty, xs.len()).is_none()
                                            && xs.iter().all(Value::is_str)
                                    }
                                    (Spec::Other(fty), _) => v.conforms_finite(plan, fty, finite),
                                    _ => false,
                                })
                        })
                    }
                    _ => items.iter().all(|v| v.conforms_finite(plan, e, finite)),
                }
            }),
            (TypeKind::Record, Value::Record(values)) => {
                let fields = row.fields;
                values.len() == fields.len as usize
                    && fields
                        .iter()
                        .zip(values.iter())
                        .all(|(f, v)| v.conforms_finite(plan, plan.field(f).ty, finite))
            }
            _ => false,
        }
    }

    /// Bump when the canonical bytes or their interpretation change.
    pub const ENCODING_VERSION: u32 = 1;

    /// Canonical encoding into `w`: a tag byte then the payload.
    pub fn encode(&self, w: &mut Writer) {
        w.extend_with(|buf| self.encode_into(buf));
    }

    fn encode_into(&self, buf: &mut Vec<u8>) {
        match self {
            Value::Number(n) => {
                let b = n.to_le_bytes();
                buf.extend_from_slice(&[0, b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
            }
            Value::Bool(b) => {
                buf.extend_from_slice(&[1, *b as u8]);
            }
            Value::HeapStr(_) | Value::InlineStr(_) => {
                let bytes = self.str_bytes().unwrap_or_default();
                let len = (bytes.len() as u32).to_le_bytes();
                buf.reserve(5 + bytes.len());
                buf.extend_from_slice(&[2, len[0], len[1], len[2], len[3]]);
                buf.extend_from_slice(bytes);
            }
            Value::Unit => buf.push(3),
            Value::Option(None) => buf.push(4),
            Value::Option(Some(v)) => {
                buf.push(5);
                v.encode_into(buf);
            }
            Value::List(items) => {
                let len = (items.len() as u32).to_le_bytes();
                buf.reserve(5 + items.len());
                buf.extend_from_slice(&[6, len[0], len[1], len[2], len[3]]);
                for v in items.iter() {
                    v.encode_into(buf);
                }
            }
            Value::Record(fields) => {
                let len = (fields.len() as u32).to_le_bytes();
                buf.reserve(5 + fields.len());
                buf.extend_from_slice(&[7, len[0], len[1], len[2], len[3]]);
                for v in fields.iter() {
                    v.encode_into(buf);
                }
            }
        }
    }

    /// Bounded byte-capacity estimate for [`Value::to_bytes`].
    fn shallow_encoded_hint(&self) -> usize {
        self.sampled_encoded_len(0).min(4 * 1024 * 1024)
    }

    fn sampled_encoded_len(&self, depth: u8) -> usize {
        match self {
            Value::Unit | Value::Option(None) => 1,
            Value::Bool(_) => 2,
            Value::Number(_) => 9,
            Value::HeapStr(_) | Value::InlineStr(_) => 5 + self.text_len(),
            Value::Option(Some(inner)) => {
                if depth >= 4 {
                    10
                } else {
                    1 + inner.sampled_encoded_len(depth + 1)
                }
            }
            Value::List(items) | Value::Record(items) => {
                let n = items.len();
                if n == 0 {
                    return 5;
                }
                if depth >= 4 {
                    return 5usize.saturating_add(n.saturating_mul(12));
                }
                if n <= 16 {
                    return items.iter().fold(5usize, |acc, v| {
                        acc.saturating_add(v.sampled_encoded_len(depth + 1))
                    });
                }
                // Allow one eighth for variation. Bound the estimate by the
                // smallest sample so one large row cannot dominate it.
                let first = items[0].sampled_encoded_len(depth + 1);
                let mid = items[n / 2].sampled_encoded_len(depth + 1);
                let last = items[n - 1].sampled_encoded_len(depth + 1);
                let lo = first.min(mid).min(last);
                let avg = first.saturating_add(mid).saturating_add(last).div_ceil(3);
                let per = avg
                    .saturating_add(avg / 8)
                    .min(lo.saturating_mul(2).max(16));
                5usize.saturating_add(n.saturating_mul(per))
            }
        }
    }

    /// The canonical bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::with_capacity(self.shallow_encoded_hint());
        self.encode(&mut w);
        w.into_vec()
    }

    /// Decode one value from `r`, bounded in depth so a hostile payload cannot
    /// exhaust the stack.
    pub fn decode(r: &mut Reader<'_>) -> Result<Value, PlanError> {
        Self::decode_depth(r, 0, &mut Pool::default(), &mut Self::unbounded)
    }

    /// Decode exactly one value from `bytes`. Trailing bytes are a refusal.
    pub fn from_bytes(bytes: &[u8]) -> Result<Value, PlanError> {
        Self::decode_one(bytes, Self::unbounded)
    }

    /// Decode within the remaining node and UTF-8 byte budgets. Exhaustion
    /// returns `Ok(None)` so a caller can distinguish it from malformed input.
    pub fn from_bytes_bounded(
        bytes: &[u8],
        (mut nodes, mut text): (u64, usize),
    ) -> Result<Option<Value>, PlanError> {
        let charge = |count, len| -> Result<(), Option<PlanError>> {
            nodes = nodes.checked_sub(count).ok_or(None)?;
            text = text.checked_sub(len).ok_or(None)?;
            Ok(())
        };
        match Self::decode_one(bytes, charge) {
            Ok(value) => Ok(Some(value)),
            Err(reason) => reason.map_or(Ok(None), Err),
        }
    }

    fn unbounded(_: u64, _: usize) -> Result<(), PlanError> {
        Ok(())
    }

    fn decode_one<E: From<PlanError>>(
        bytes: &[u8],
        mut charge: impl FnMut(u64, usize) -> Result<(), E>,
    ) -> Result<Value, E> {
        let mut r = Reader::new(bytes);
        // Each container reserves its immediate children before allocation.
        // A present option uses the node already reserved for its payload.
        charge(1, 0)?;
        let v = Self::decode_depth(&mut r, 0, &mut Pool::default(), &mut charge)?;
        if !r.is_empty() {
            return Err(PlanError::TrailingBytes(r.remaining()).into());
        }
        Ok(v)
    }

    // Keep scalar decoding in the container loop as well as at the root.
    #[inline(always)]
    fn decode_depth<E: From<PlanError>>(
        r: &mut Reader<'_>,
        depth: u32,
        pool: &mut Pool,
        charge: &mut impl FnMut(u64, usize) -> Result<(), E>,
    ) -> Result<Value, E> {
        if depth > 64 {
            return Err(PlanError::ValueTooDeep.into());
        }
        let value = match r.u8()? {
            0 => {
                let n = r.f64()?;
                if !n.is_finite() {
                    return Err(PlanError::NonFiniteValue.into());
                }
                Value::Number(n)
            }
            1 => Value::Bool(r.u8()? != 0),
            2 => {
                let s = r.str()?;
                charge(0, s.len())?;
                if let Some(inline) = InlineStr::new(s) {
                    pool.unique = false;
                    return Ok(Value::InlineStr(inline));
                }
                pool.unique = s.len() > Strings::SHORT;
                return Ok(Value::HeapStr(HeapStr(pool.strings.get(s, r.remaining()))));
            }
            3 => Value::Unit,
            4 => Value::Option(None),
            tag @ (5..=7) => return Self::decode_container(tag, r, depth, pool, charge),
            tag => return Err(PlanError::UnknownValueTag(tag).into()),
        };
        pool.unique = false;
        Ok(value)
    }

    fn decode_container<E: From<PlanError>>(
        tag: u8,
        r: &mut Reader<'_>,
        depth: u32,
        pool: &mut Pool,
        charge: &mut impl FnMut(u64, usize) -> Result<(), E>,
    ) -> Result<Value, E> {
        if tag == 5 {
            let inner = Self::decode_depth(r, depth + 1, pool, charge)?;
            let inner = pool.options.get(inner, pool.unique, r.remaining());
            pool.unique = true;
            return Ok(Value::Option(Some(inner)));
        }
        let n = r.count()?;
        charge(n as u64, 0)?;
        let record = tag == 7;
        if n == 0 {
            let items = pool.objects.get_empty(record);
            pool.unique = false;
            return Ok(if record {
                Value::Record(items)
            } else {
                Value::List(items)
            });
        }
        // Gather children on the pool's stack to avoid a temporary vector per object.
        let start = pool.stack.len();
        let headroom = if depth == 0 && n > 64 { 32 } else { 0 };
        pool.stack
            .reserve(r.reserve(n + headroom, 1).min(crate::bytes::RESERVE));
        let mut unique = false;
        for _ in 0..n {
            let item = Self::decode_depth(r, depth + 1, pool, charge)?;
            unique |= pool.unique;
            pool.stack.push(item);
        }
        let items = pool
            .objects
            .get(record, &mut pool.stack, start, unique, r.remaining());
        pool.unique = unique || items.len() > Objects::LONGEST;
        Ok(if record {
            Value::Record(items)
        } else {
            Value::List(items)
        })
    }
}

/// One decode shares short strings, small objects and present options.
#[derive(Default)]
struct Pool {
    strings: Strings,
    objects: Objects,
    options: Options,
    /// The items of the objects being decoded, innermost last.
    stack: Vec<Value>,
    /// Skip enclosing objects when a child owns unshared storage or is a
    /// present option. Only the innermost option can share its wrapper.
    unique: bool,
}

/// One FxHash step.
pub(crate) fn mix(h: u64, x: u64) -> u64 {
    (h.rotate_left(5) ^ x).wrapping_mul(0x517c_c1b7_2722_0a95)
}

/// Identical short strings in one decoded value share one allocation (text
/// of [`InlineStr::CAP`] bytes or less has none; this is the rest): a
/// baked list repeats its authors, file names, style names and small
/// numbers as text, and a separate allocation for each copy is most of a
/// string's cost. Sharing is sound where identity is compared
/// (`compare::same`): equal strings are equal values. The table is
/// direct-mapped and bounded; a collision only keeps the later string. A
/// small value never makes one.
#[derive(Default)]
struct Strings {
    slots: Vec<Option<Str>>,
    seen: u32,
}

impl Strings {
    /// Longest string shared, in bytes.
    const SHORT: usize = 24;
    const SLOTS: usize = 4096;
    /// Strings a value decodes before it gets a table.
    const AFTER: u32 = 64;

    fn get(&mut self, s: &str, remaining: usize) -> Str {
        if s.len() > Self::SHORT {
            return Str::from(s);
        }
        if self.slots.is_empty() {
            self.seen += 1;
            if self.seen < Self::AFTER || remaining < 16 {
                return Str::from(s);
            }
            let cap = (remaining / 16).next_power_of_two().clamp(256, Self::SLOTS);
            self.slots = vec![None; cap];
        }
        // FxHash over the bytes; the high bits pick the slot.
        let mask = self.slots.len() - 1;
        let slot = &mut self.slots[(text_hash(s) >> 52) as usize & mask];
        match slot {
            Some(rc) if **rc == *s => rc.clone(),
            _ => {
                let rc = Str::from(s);
                *slot = Some(rc.clone());
                rc
            }
        }
    }
}

#[inline]
fn text_hash(s: &str) -> u64 {
    let bytes = s.as_bytes();
    let mut h = mix(0, bytes.len() as u64);
    let mut i = 0;
    while i + 8 <= bytes.len() {
        let w = u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
        h = mix(h, w);
        i += 8;
    }
    if i < bytes.len() {
        let mut tail = 0u64;
        for (shift, &b) in bytes[i..].iter().enumerate() {
            tail |= u64::from(b) << (shift * 8);
        }
        h = mix(h, tail);
    }
    h
}

/// Equal records and short lists in one decoded value share one
/// allocation, as equal short strings do: a baked list repeats small
/// objects (a reaction, a plain styled run, an empty list), and each copy's
/// allocation is most of what it costs. Sound for the same reason: equal
/// values are indistinguishable, so `compare::same` may hold of them. The
/// key is shallow: scalars by content, a string or a nested object by its
/// allocation, so strings and children shared first let their parents
/// match; an object holding a part that is never shared is not looked up
/// (`Pool::unique`). Direct-mapped and bounded; a collision keeps the later
/// object. A small value never makes a table.
#[derive(Default)]
struct Objects {
    slots: Vec<Option<(u64, Items)>>,
    empty_list: Option<Items>,
    empty_record: Option<Items>,
    seen: u32,
}

impl Objects {
    const SLOTS: usize = 8192;
    /// Objects a value decodes before it gets a table.
    const AFTER: u32 = 64;
    /// Longest object shared: a long list is rarely repeated whole, and
    /// each of its items would cost a hash.
    const LONGEST: usize = 32;

    fn sharing(&mut self) -> bool {
        if self.seen < Self::AFTER {
            self.seen += 1;
        }
        self.seen >= Self::AFTER
    }

    /// An empty list or record without touching the stack or hash table.
    #[inline]
    fn get_empty(&mut self, record: bool) -> Items {
        if !self.sharing() {
            return Items::from(Vec::new());
        }
        let slot = if record {
            &mut self.empty_record
        } else {
            &mut self.empty_list
        };
        slot.get_or_insert_with(|| Items::from(Vec::new())).clone()
    }

    /// The object of `stack[start..]`, which it takes off the stack.
    fn get(
        &mut self,
        record: bool,
        stack: &mut Vec<Value>,
        start: usize,
        unique: bool,
        remaining: usize,
    ) -> Items {
        let items = &stack[start..];
        if unique || items.len() > Self::LONGEST {
            return Items::from(stack.drain(start..));
        }
        if self.slots.is_empty() {
            if !self.sharing() || remaining < 16 {
                return Items::from(stack.drain(start..));
            }
            let cap = (remaining / 16).next_power_of_two().clamp(256, Self::SLOTS);
            self.slots = vec![None; cap];
        }
        // The kind and the length are in the hash, so a stored object
        // with the same hash is compared field by field, and only then.
        let h = items
            .iter()
            .fold(mix(record as u64, items.len() as u64), |h, v| {
                mix(h, shallow_hash(v))
            });
        let mask = self.slots.len() - 1;
        let slot = &mut self.slots[(h >> 51) as usize & mask];
        match slot {
            Some((stored, rc))
                if *stored == h
                    && rc.len() == items.len()
                    && rc.iter().zip(items).all(|(a, b)| shallow_eq(a, b)) =>
            {
                let rc = rc.clone();
                stack.truncate(start);
                rc
            }
            _ => {
                let rc = Items::from(stack.drain(start..));
                *slot = Some((h, rc.clone()));
                rc
            }
        }
    }
}

/// Present options share a wrapper when their payloads match by shallow
/// identity. A collision evicts the previous wrapper for that slot.
#[derive(Default)]
struct Options {
    slots: Vec<Option<Rc<Value>>>,
    seen: u32,
}

impl Options {
    const SLOTS: usize = 4096;
    const AFTER: u32 = 64;

    fn get(&mut self, inner: Value, unique: bool, remaining: usize) -> Rc<Value> {
        if unique {
            return Rc::new(inner);
        }
        if self.slots.is_empty() {
            self.seen += 1;
            if self.seen < Self::AFTER || remaining < 16 {
                return Rc::new(inner);
            }
            let cap = (remaining / 8).next_power_of_two().clamp(256, Self::SLOTS);
            self.slots = vec![None; cap];
        }
        let h = mix(0, shallow_hash(&inner));
        let mask = self.slots.len() - 1;
        let slot = &mut self.slots[(h >> 52) as usize & mask];
        match slot {
            Some(rc) if shallow_eq(rc, &inner) => rc.clone(),
            _ => {
                let rc = Rc::new(inner);
                *slot = Some(rc.clone());
                rc
            }
        }
    }
}

/// A field's part of an object's key (see `Objects`).
#[inline]
fn shallow_hash(v: &Value) -> u64 {
    match v {
        Value::Number(n) => mix(1, n.to_bits()),
        Value::Bool(b) => 2 + *b as u64,
        Value::HeapStr(s) => mix(3, s.0.addr() as u64),
        Value::InlineStr(s) => mix(3, s.hash() | 1),
        Value::Unit => 4,
        Value::Option(None) => 5,
        Value::Option(Some(v)) => mix(6, Rc::as_ptr(v) as usize as u64),
        Value::List(items) => mix(7, items.addr() as u64),
        Value::Record(fields) => mix(8, fields.addr() as u64),
    }
}

/// Whether two fields are the same part of a key: what `shallow_hash`
/// reads, compared the way it reads it.
fn shallow_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.to_bits() == b.to_bits(),
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::HeapStr(_) | Value::InlineStr(_), _) => Value::same_str(a, b),
        (Value::Unit, Value::Unit) | (Value::Option(None), Value::Option(None)) => true,
        (Value::Option(Some(a)), Value::Option(Some(b))) => Rc::ptr_eq(a, b),
        (Value::List(a), Value::List(b)) | (Value::Record(a), Value::Record(b)) => {
            Items::ptr_eq(a, b)
        }
        _ => false,
    }
}

impl Plan {
    /// Only persisted root values need a preference store.
    pub fn root_settings_required(&self) -> bool {
        self.slots.iter().any(|s| s.persist && s.owner.is_none())
    }

    /// Find a record field's position by name within a record type.
    pub fn field_index(&self, ty: TypesId, name: &str) -> Option<usize> {
        let fields: FieldsRange = self.type_(ty).fields;
        fields
            .iter()
            .position(|f| self.str(self.field(f).name) == name)
    }
}

#[cfg(test)]
mod debug_tests {
    use super::Value;
    use crate::Items;
    use std::rc::Rc;

    /// `Value` as it was, with the derived `Debug` and core's float printer.
    #[derive(Debug)]
    #[allow(dead_code)] // read only by `Debug`
    enum Derived {
        Number(f64),
        Bool(bool),
        Str(Rc<str>),
        Unit,
        Option(Option<Rc<Derived>>),
        List(Rc<Vec<Derived>>),
        Record(Rc<Vec<Derived>>),
    }

    fn derived(v: &Value) -> Derived {
        let all = |items: &[Value]| Rc::new(items.iter().map(derived).collect());
        match v {
            Value::Number(n) => Derived::Number(*n),
            Value::Bool(b) => Derived::Bool(*b),
            Value::HeapStr(_) | Value::InlineStr(_) => Derived::Str(Rc::from(v.as_str().unwrap())),
            Value::Unit => Derived::Unit,
            Value::Option(o) => Derived::Option(o.as_deref().map(|v| Rc::new(derived(v)))),
            Value::List(items) => Derived::List(all(items)),
            Value::Record(fields) => Derived::Record(all(fields)),
        }
    }

    #[test]
    fn debug_text_is_the_derived_text() {
        let numbers = [
            0.0,
            -0.0,
            1.0,
            -2.5,
            0.1,
            1e-5,
            123456.789,
            1e16,
            1e300,
            f64::NAN,
            f64::INFINITY,
        ];
        let mut values: Vec<Value> = numbers.iter().map(|n| Value::Number(*n)).collect();
        values.extend([
            Value::Bool(true),
            Value::str("a \"quoted\"\nline"),
            Value::Unit,
            Value::Option(None),
            Value::Option(Some(Rc::new(Value::Number(0.5)))),
        ]);
        let list = Value::List(Items::from(values.clone()));
        values.push(Value::Record(Items::from(vec![
            list.clone(),
            Value::Number(-1e-7),
        ])));
        values.push(list);
        for v in &values {
            assert_eq!(format!("{v:?}"), format!("{:?}", derived(v)));
            assert_eq!(format!("{v:#?}"), format!("{:#?}", derived(v)));
        }
    }
}

#[cfg(test)]
mod decode_tests {
    use super::Value;
    use crate::{Items, Str};

    #[test]
    fn malformed_first_child_does_not_reserve_a_large_list() {
        use crate::bytes::{Reader, RESERVE};

        let count = RESERVE * 16;
        let mut bytes = vec![6];
        bytes.extend_from_slice(&(count as u32).to_le_bytes());
        bytes.resize(5 + count, 255);
        let mut pool = super::Pool::default();
        let result = Value::decode_depth(
            &mut Reader::new(&bytes),
            0,
            &mut pool,
            &mut Value::unbounded,
        );
        assert_eq!(result, Err(crate::PlanError::UnknownValueTag(255)));
        assert!(
            pool.stack.capacity() <= RESERVE,
            "reserved {} items",
            pool.stack.capacity()
        );
    }

    #[test]
    fn bounded_decode_reserves_children_and_counts_every_utf8_occurrence() {
        let text = Value::str("é");
        let page = Value::record(vec![
            Value::list(vec![text.clone(), Value::some(text)]),
            Value::NONE,
            Value::Number(1.),
        ]);
        let bytes = page.to_bytes();
        for room in [(5, 4), (6, 3), (0, 4)] {
            assert_eq!(Value::from_bytes_bounded(&bytes, room), Ok(None));
        }
        assert_eq!(Value::from_bytes_bounded(&bytes, (6, 4)), Ok(Some(page)));
        // The list's declared length must fail before the first element runs.
        let invalid = [6, 2, 0, 0, 0, 255, 255];
        assert_eq!(Value::from_bytes_bounded(&invalid, (2, 0)), Ok(None));
        for bad in [&invalid[..], &[4, 3], &[2, 1, 0, 0, 0, 255]] {
            assert_eq!(
                Value::from_bytes_bounded(bad, (3, 4)),
                Value::from_bytes(bad).map(Some)
            );
        }
    }

    fn strs(v: &Value) -> Vec<Str> {
        let Value::List(items) = v else {
            panic!("a list")
        };
        items
            .iter()
            .map(|v| match v {
                Value::HeapStr(s) => s.0.clone(),
                _ => panic!("a shared string"),
            })
            .collect()
    }

    /// A large value shares its repeated short strings; a small one and a
    /// long string never do, and every string decodes to what was encoded.
    #[test]
    fn repeated_short_strings_share_one_allocation() {
        let long = "x".repeat(25);
        let items: Vec<Value> = (0..200)
            .map(|i| {
                Value::str(if i % 2 == 0 {
                    "semibold condensed"
                } else {
                    &long
                })
            })
            .collect();
        let big = Value::List(Items::from(items));
        let decoded = Value::from_bytes(&big.to_bytes()).unwrap();
        assert_eq!(decoded, big);
        let s = strs(&decoded);
        assert!(Str::ptr_eq(&s[198], &s[196]), "late repeats share");
        assert!(!Str::ptr_eq(&s[199], &s[197]), "long strings stay separate");
        let small = Value::List(Items::from(vec![
            Value::str("semibold condensed"),
            Value::str("semibold condensed"),
        ]));
        let s = strs(&Value::from_bytes(&small.to_bytes()).unwrap());
        assert!(!Str::ptr_eq(&s[0], &s[1]), "a small value makes no table");
    }

    fn objects(v: &Value) -> Vec<Items> {
        let Value::List(items) = v else {
            panic!("a list")
        };
        items
            .iter()
            .map(|v| match v {
                Value::Record(f) | Value::List(f) => f.clone(),
                _ => panic!("an object"),
            })
            .collect()
    }

    /// A large value shares its repeated small objects, keyed by their
    /// fields (a nested object by its own shared allocation); an object
    /// holding a long string, an option or a longer object is not looked
    /// up, a record never stands for a list, and every object decodes to
    /// what was encoded.
    #[test]
    fn repeated_small_objects_share_one_allocation() {
        let long = "y".repeat(25);
        let items: Vec<Value> = (0..400)
            .map(|i| match i % 4 {
                0 => Value::record(vec![Value::str("👍"), Value::Number(3.0)]),
                1 => Value::list(vec![Value::str("👍"), Value::Number(3.0)]),
                2 => Value::record(vec![Value::str(&long), Value::list(vec![])]),
                _ => Value::record(vec![Value::some(Value::Bool(true))]),
            })
            .collect();
        let big = Value::List(Items::from(items));
        let decoded = Value::from_bytes(&big.to_bytes()).unwrap();
        assert_eq!(decoded, big);
        let o = objects(&decoded);
        assert!(Items::ptr_eq(&o[396], &o[392]), "late repeats share");
        assert!(Items::ptr_eq(&o[397], &o[393]), "lists too");
        assert!(!Items::ptr_eq(&o[396], &o[397]), "a record is not a list");
        assert!(
            Items::ptr_eq(&list_of(&o[398][1]), &list_of(&o[394][1])),
            "empty lists share"
        );
        assert!(
            !Items::ptr_eq(&o[398], &o[394]),
            "an object with a long string stays separate"
        );
        assert!(
            !Items::ptr_eq(&o[399], &o[395]),
            "an object with an option stays separate"
        );
        let small = Value::List(Items::from(vec![Value::list(vec![]), Value::list(vec![])]));
        let o = objects(&Value::from_bytes(&small.to_bytes()).unwrap());
        assert!(!Items::ptr_eq(&o[0], &o[1]), "a small value makes no table");
    }

    #[test]
    fn repeated_option_some_values_share_one_allocation() {
        use alloc::rc::Rc;

        // Warm both tables, then pair consecutive values so a collision
        // with another address cannot evict the first before its repeat.
        let short = Value::str("completed-cleanly");
        let mut items = vec![Value::some(short.clone()); 64];
        for value in [
            short,
            Value::Number(0.0),
            Value::Number(-0.0),
            Value::Bool(true),
            Value::str("inline"),
            Value::str(&"z".repeat(25)),
        ] {
            items.extend([Value::some(value.clone()), Value::some(value)]);
        }
        let wire = Value::list(items).to_bytes();
        let decoded = Value::from_bytes(&wire).unwrap();
        assert_eq!(decoded.to_bytes(), wire);
        let Value::List(items) = decoded else {
            panic!("list");
        };
        let opt = |i: usize| match &items[i] {
            Value::Option(Some(rc)) => rc,
            other => panic!("expected a present option at {i}, got {other:?}"),
        };
        for i in (64..74).step_by(2) {
            assert!(Rc::ptr_eq(opt(i), opt(i + 1)), "pair at {i}");
        }
        assert!(!Rc::ptr_eq(opt(66), opt(68)), "preserve signed zero");
        assert!(!Rc::ptr_eq(opt(74), opt(75)), "keep long strings separate");
        assert!(!Rc::ptr_eq(opt(0), opt(1)), "no option table at first");
    }

    fn list_of(v: &Value) -> Items {
        match v {
            Value::List(items) => items.clone(),
            _ => panic!("a list"),
        }
    }
}

/// Format a finite number as JSON, or `null` when non-finite.
pub fn push_json_number(n: f64, out: &mut String) {
    use exact_num::Piece;
    if !n.is_finite() {
        out.push_str("null");
    } else if n > -1e15 && n < 1e15 && (n as i64) as f64 == n {
        (n as i64).push_to(out);
    } else {
        exact_num::Shortest(n).push_to(out);
    }
}

/// Read the four hexadecimal digits of one JSON `\u` escape (RFC 8259 §7).
pub fn json_hex4(mut chars: impl Iterator<Item = char>) -> Option<u16> {
    let mut unit = 0u16;
    for _ in 0..4 {
        unit = (unit << 4) | chars.next()?.to_digit(16)? as u16;
    }
    Some(unit)
}

/// Decode one scalar after `\u`, consuming a second escape for a surrogate pair.
pub fn json_unicode_escape(mut chars: impl Iterator<Item = char>) -> Option<char> {
    let first = json_hex4(&mut chars)?;
    if !(0xD800..=0xDBFF).contains(&first) {
        return char::from_u32(first.into());
    }
    if chars.next()? != '\\' || chars.next()? != 'u' {
        return None;
    }
    let low = json_hex4(chars)?;
    char::decode_utf16([first, low]).next()?.ok()
}

/// Scan from `at` to the first quote, backslash or control byte, or the end of the input.
/// The JSON reader and writer can skip whole UTF-8 sequences without decoding them.
#[inline]
pub fn scan_plain_json_bytes(bytes: &[u8], mut at: usize) -> usize {
    const LO: u64 = 0x0101_0101_0101_0101;
    const HI: u64 = 0x8080_8080_8080_8080;
    const QUOTE: u64 = LO * (b'"' as u64);
    const SLASH: u64 = LO * (b'\\' as u64);
    const CTRL: u64 = LO * 0x20;
    let len = bytes.len();
    while len.saturating_sub(at) >= 8 {
        let w = u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        let ctrl = w.wrapping_sub(CTRL) & !w & HI;
        let q = w ^ QUOTE;
        let has_quote = q.wrapping_sub(LO) & !q & HI;
        let s = w ^ SLASH;
        let has_slash = s.wrapping_sub(LO) & !s & HI;
        let mask = ctrl | has_quote | has_slash;
        if mask != 0 {
            return at + (mask.trailing_zeros() as usize >> 3);
        }
        at += 8;
    }
    while at < len {
        let b = bytes[at];
        if b < 0x20 || b == b'"' || b == b'\\' {
            break;
        }
        at += 1;
    }
    at
}

/// Append `s` as a JSON string literal.
pub fn quote_json(s: &str, out: &mut String) {
    use core::fmt::Write;
    out.reserve(s.len() + 2);
    out.push('"');
    let bytes = s.as_bytes();
    let mut start = 0;
    let mut cursor = scan_plain_json_bytes(bytes, 0);
    while cursor < bytes.len() {
        out.push_str(&s[start..cursor]);
        let byte = bytes[cursor];
        match byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            _ => {
                let _ = write!(out, "\\u{byte:04x}");
            }
        }
        start = cursor + 1;
        cursor = scan_plain_json_bytes(bytes, start);
    }
    out.push_str(&s[start..]);
    out.push('"');
}

/// Format a plan value as JSON with no type to hand: records positional.
pub fn untyped_json(v: &Value, out: &mut String) {
    match v {
        Value::Number(n) => push_json_number(*n, out),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        v @ str_value!() => quote_json(v.text(), out),
        Value::Unit | Value::Option(None) => out.push_str("null"),
        Value::Option(Some(inner)) => untyped_json(inner, out),
        Value::List(items) | Value::Record(items) => {
            out.reserve(items.len().saturating_mul(4).saturating_add(2));
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                untyped_json(item, out);
            }
            out.push(']');
        }
    }
}

#[test]
fn a_value_is_sixteen_bytes() {
    assert_eq!(std::mem::size_of::<Value>(), 16);
    assert_eq!(std::mem::size_of::<Option<Value>>(), 16);
    assert_eq!(std::mem::size_of::<InlineStr>(), 15);
}

const _: () = assert!(core::mem::size_of::<Value>() == 16);

#[cfg(test)]
mod text_tests {
    use super::Value;
    use crate::bytes::Writer;
    use crate::{HeapStr, InlineStr, Str};

    /// Construction picks: text of up to 14 bytes (not characters) inline,
    /// longer text shared.
    #[test]
    fn construction_picks_inline_for_short_text() {
        for (s, inline) in [
            ("", true),
            ("bold", true),
            ("exactly14bytes", true),
            ("fifteen bytes!!", false),
            ("é".repeat(7).as_str(), true),
            ("é".repeat(8).as_str(), false),
            ("👍👍👍", true),
            ("👍👍👍👍", false),
        ] {
            let v = Value::str(s);
            assert_eq!(matches!(v, Value::InlineStr(_)), inline, "{s:?}");
            assert_eq!(v.as_str(), Some(s));
            assert!(v.is_str());
            let from_str = Value::from(Str::from(s));
            assert_eq!(
                matches!(from_str, Value::InlineStr(_)),
                inline,
                "From<Str> {s:?}"
            );
            assert_eq!(Value::from(s), v);
            assert_eq!(Value::from(s.to_string()), v);
        }
    }

    /// Inline and shared text with the same bytes are one value to every
    /// comparison and to the encoding; a hand-made shared short string (which
    /// construction never makes) proves it.
    #[test]
    fn inline_and_heap_text_are_identical() {
        for s in ["", "bold", "exactly14bytes", "👍👍👍"] {
            let inline = Value::str(s);
            assert!(matches!(inline, Value::InlineStr(_)));
            let heap = Value::HeapStr(HeapStr(Str::from(s)));
            assert_eq!(inline, heap);
            assert_eq!(heap, inline);
            assert_eq!(inline.to_bytes(), heap.to_bytes());
            assert_eq!(format!("{inline:?}"), format!("{heap:?}"));
            assert_eq!(inline.to_shared_str().unwrap().as_str(), s);
            let decoded = Value::from_bytes(&heap.to_bytes()).unwrap();
            assert!(
                matches!(decoded, Value::InlineStr(_)),
                "decode picks inline"
            );
            assert_eq!(decoded, heap);
            let mut w = Writer::default();
            w.string(s);
            let mut tagged = vec![2];
            tagged.extend(w.into_vec());
            assert_eq!(inline.to_bytes(), tagged, "the encoding is the text's");
        }
        assert_ne!(Value::str("bold"), Value::str("bolder"));
        assert_ne!(Value::str("bold"), Value::Number(1.0));
        let long = "x".repeat(30);
        assert_eq!(
            Value::str(&long),
            Value::HeapStr(HeapStr(Str::from(long.as_str())))
        );
    }

    #[test]
    fn text_equality_matches_bytes_across_storage_forms() {
        let texts = [
            "",
            "\0",
            "a",
            "a\0",
            "a\0b",
            "é",
            "e\u{301}",
            "漢字",
            "👍🏽",
            "12345678901234",
            "12345678901235",
            "123456789012345",
            "123456789012346",
            "ééééééé",
            "éééééééx",
        ];
        for a in texts {
            for b in texts {
                for av in [Value::str(a), Value::HeapStr(HeapStr(Str::from(a)))] {
                    for bv in [Value::str(b), Value::HeapStr(HeapStr(Str::from(b)))] {
                        assert_eq!(av == bv, a == b, "{a:?} / {b:?}");
                    }
                }
            }
        }
    }

    /// `same_str`: one allocation for shared text, equal bytes for inline.
    #[test]
    fn same_text_is_identity_or_equal_inline_bytes() {
        let a = Value::str("bold");
        let b = Value::str("bold");
        assert!(Value::same_str(&a, &b));
        assert_eq!(a.str_identity(), b.str_identity());
        assert!(!Value::same_str(&a, &Value::str("bolt")));
        let long = "y".repeat(20);
        let (x, y) = (Value::str(&long), Value::str(&long));
        assert!(!Value::same_str(&x, &y), "two allocations");
        assert!(Value::same_str(&x, &x.clone()));
        assert!(!Value::same_str(&a, &Value::Number(0.0)));
        assert_eq!(InlineStr::CAP, 14);
    }
}
