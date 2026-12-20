use crate::wire::canonical;
use crate::*;
use exact_store_api::MAX_KEY_BYTES;

/// Collection prefix, family, order ID and generation or coverage version.
#[doc(hidden)]
pub const ORDER_KEY_OVERHEAD: usize = 6 + 1 + 4 + 8;
pub(super) const ORDER_BODY_BYTES: usize = MAX_KEY_BYTES - ORDER_KEY_OVERHEAD;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Holding {
    Resident,
    Windowed,
    Scoped,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scalar {
    Unsigned,
    Signed,
    Number,
    Boolean,
    Text,
    Bytes,
}

/// Descriptor field order assigns value slots. Projections name field numbers.
pub struct Field {
    pub number: u32,
    pub scalar: Scalar,
    pub nullable: bool,
    /// `APART` keeps a Text or Bytes field under its own key, put only when its bytes change.
    pub apart: Option<Apart>,
}

pub struct Projection {
    pub field: u32,
    pub descending: bool,
}

pub struct Source<'a> {
    pub id: SourceId,
    pub collections: &'a [CollectionId],
}

pub struct Collection<'a> {
    pub id: CollectionId,
    pub holding: Holding,
    pub shape: u32,
    pub version: u32,
    pub fields: &'a [Field],
    pub primary: &'a [u32],
    pub order: &'a [Projection],
    pub prefix_len: usize,
}

#[derive(Default)]
pub struct Descriptor<'a> {
    pub sources: &'a [Source<'a>],
    pub collections: &'a [Collection<'a>],
}

impl Descriptor<'_> {
    pub fn collection(&self, id: CollectionId) -> Result<&Collection<'_>, Invalid> {
        self.collections
            .iter()
            .find(|row| row.id == id)
            .ok_or(Invalid::Collection)
    }

    pub fn bound(&self, source: SourceId, id: CollectionId) -> Result<&Collection<'_>, Invalid> {
        let source = self
            .sources
            .iter()
            .find(|row| row.id == source)
            .ok_or(Invalid::Source)?;
        require(source.collections.contains(&id), Invalid::Collection)?;
        self.collection(id)
    }
}

impl Collection<'_> {
    pub(super) fn slot(&self, number: u32) -> Result<usize, Invalid> {
        self.fields
            .iter()
            .position(|field| field.number == number)
            .ok_or(Invalid::Projection)
    }

    /// Whether a forward scan of the primary keys is also a scan in collection order.
    pub fn key_ascending(&self) -> bool {
        matches!(self.order, [order] if !order.descending && self.primary == [order.field])
    }

    /// Origin descriptors have one inline order, with a required string or number for a custom projection.
    pub fn check_origin_order(&self) -> Result<(), Invalid> {
        let orderable = |order: &Projection| {
            self.fields.iter().any(|field| {
                field.number == order.field
                    && !field.nullable
                    && matches!(field.scalar, Scalar::Text | Scalar::Number)
            })
        };
        require(
            self.primary.len() == 1
                && self.prefix_len == 0
                && self.fields.iter().all(|field| field.apart.is_none())
                && (self.key_ascending() || matches!(self.order, [order] if orderable(order))),
            Invalid::Projection,
        )
    }

    pub fn position(&self, row: &Row) -> Result<Position, Invalid> {
        self.check_row_fields(row)?;
        let project = |number| self.project(row, number).cloned();
        let order = self.order.iter().map(|p| project(p.field));
        let key = self.primary.iter().copied().map(project);
        Ok(Position {
            order: order.collect::<Result<_, _>>()?,
            key: key.collect::<Result<_, _>>()?,
        })
    }

    /// Check a `set`'s named fields (LLP 1203.001 §3) as a put's fields are checked: each
    /// names a field of the shape by its number, ascending and once, never the key's field,
    /// and at least one is named.
    pub fn check_set(&self, fields: &[(u32, Value)]) -> Result<(), Invalid> {
        let ascending = fields.windows(2).all(|pair| pair[0].0 < pair[1].0);
        require(!fields.is_empty() && ascending, Invalid::Projection)?;
        for (number, value) in fields {
            require(!self.primary.contains(number), Invalid::Projection)?;
            let field = &self.fields[self.slot(*number)?];
            if value != &Value::Null || !field.nullable {
                field.check(value)?;
            }
        }
        Ok(())
    }

    /// Put a checked `set`'s named fields into `row`; the others stay.
    pub fn merge(&self, row: &mut Row, fields: Vec<(u32, Value)>) -> Result<(), Invalid> {
        for (number, value) in fields {
            let slot = self.slot(number)?;
            *row.fields.get_mut(slot).ok_or(Invalid::Projection)? = value;
        }
        Ok(())
    }

    pub fn key(&self, key: &[Value]) -> Result<Vec<u8>, Invalid> {
        // The primary family takes seven bytes. A field stored apart adds its number.
        self.key_with_limit(key, self.primary_key_limit())
    }

    #[inline]
    fn primary_key_limit(&self) -> usize {
        let apart = self.fields.iter().any(|field| field.apart.is_some());
        MAX_KEY_BYTES - 7 - 4 * usize::from(apart)
    }

    /// Encodes a primary key within the supplied component budget.
    pub fn key_with_limit(&self, key: &[Value], limit: usize) -> Result<Vec<u8>, Invalid> {
        require(!self.primary.is_empty(), Invalid::Projection)?;
        let mut bytes = Vec::new();
        self.components_into(
            key,
            self.primary.iter().map(|&field| (field, false)),
            limit.min(MAX_KEY_BYTES),
            &mut bytes,
        )?;
        Ok(bytes)
    }

    pub(crate) fn validate_key(&self, key: &[Value]) -> Result<(), Invalid> {
        require(!self.primary.is_empty(), Invalid::Projection)?;
        self.check_components(
            key,
            self.primary.iter().map(|&field| (field, false)),
            self.primary_key_limit().min(MAX_KEY_BYTES),
        )
        .map(drop)
    }

    pub fn prefix_key(&self, prefix: &[Value]) -> Result<Vec<u8>, Invalid> {
        let projections = self
            .order
            .get(..self.prefix_len)
            .ok_or(Invalid::Projection)?;
        let mut bytes = Vec::new();
        // The shortest cut is a single discriminator.
        self.components_into(prefix, order(projections), ORDER_BODY_BYTES - 1, &mut bytes)?;
        Ok(bytes)
    }

    pub(crate) fn prefix_key_len(&self, prefix: &[Value]) -> Result<usize, Invalid> {
        let projections = self
            .order
            .get(..self.prefix_len)
            .ok_or(Invalid::Projection)?;
        self.check_components(prefix, order(projections), ORDER_BODY_BYTES - 1)
    }

    /// A stored order key places the order prefix and generation before these position bytes.
    pub fn position_key(&self, position: &Position) -> Result<Vec<u8>, Invalid> {
        let prefix = position
            .order
            .get(..self.prefix_len)
            .ok_or(Invalid::Projection)?;
        let prefix_len = self.prefix_key_len(prefix)?;
        self.position_bytes(position, 1, ORDER_BODY_BYTES - prefix_len)
    }

    pub(crate) fn validate_position(&self, position: &Position) -> Result<(), Invalid> {
        let prefix = position
            .order
            .get(..self.prefix_len)
            .ok_or(Invalid::Projection)?;
        let limit = ORDER_BODY_BYTES - self.prefix_key_len(prefix)?;
        self.position_len(position, limit).map(drop)
    }

    fn projections(&self) -> impl Iterator<Item = u32> + '_ {
        self.order
            .iter()
            .map(|p| p.field)
            .chain(self.primary.iter().copied())
    }

    fn project<'r>(&self, row: &'r Row, number: u32) -> Result<&'r Value, Invalid> {
        let slot = self.slot(number)?;
        require(!self.fields[slot].nullable, Invalid::Projection)?;
        let value = &row.fields[slot];
        // Reject oversized values before cloning them into an owned position.
        let raw = match value {
            Value::Text(text) => text.len(),
            Value::Bytes(bytes) => bytes.len(),
            _ => 0,
        };
        require(raw <= ORDER_BODY_BYTES, Invalid::Length)?;
        Ok(value)
    }

    pub(crate) fn validate_row(&self, row: &Row) -> Result<(), Invalid> {
        self.check_row_fields(row)?;
        // The prefix, remaining order and primary key share the space between two tags.
        let mut room = ORDER_BODY_BYTES - 2;
        for number in self.projections() {
            room -= check_component_len(self.project(row, number)?, room)?;
        }
        Ok(())
    }

    pub(crate) fn row_matches_position(
        &self,
        row: &Row,
        position: &Position,
    ) -> Result<bool, Invalid> {
        self.check_row_fields(row)?;
        if position.order.len() != self.order.len() || position.key.len() != self.primary.len() {
            return Ok(false);
        }
        let values = position.order.iter().chain(&position.key);
        let mut matches = true;
        for (number, expected) in self.projections().zip(values) {
            matches &= self.project(row, number)? == expected;
        }
        Ok(matches)
    }

    fn check_row_fields(&self, row: &Row) -> Result<(), Invalid> {
        require(
            (row.shape, row.version) == (self.shape, self.version),
            Invalid::Shape,
        )?;
        if row.fields.len() != self.fields.len()
            || self.primary.is_empty()
            || self.prefix_len > self.order.len()
        {
            return Err(Invalid::Projection);
        }
        for (value, field) in row.fields.iter().zip(self.fields) {
            if value != &Value::Null || !field.nullable {
                field.check(value)?;
            }
        }
        Ok(())
    }

    fn position_len(&self, position: &Position, limit: usize) -> Result<usize, Invalid> {
        let suffix = position
            .order
            .get(self.prefix_len..)
            .ok_or(Invalid::Projection)?;
        let room = limit.checked_sub(2).ok_or(Invalid::Length)?;
        require(!self.primary.is_empty(), Invalid::Projection)?;
        let order_len =
            self.check_components(suffix, order(&self.order[self.prefix_len..]), room)?;
        let key_len = self.check_components(
            &position.key,
            self.primary.iter().map(|&field| (field, false)),
            room - order_len,
        )?;
        Ok(2 + order_len + key_len)
    }

    fn position_bytes(
        &self,
        position: &Position,
        discriminator: u8,
        limit: usize,
    ) -> Result<Vec<u8>, Invalid> {
        let mut bytes = Vec::with_capacity(self.position_len(position, limit)?);
        bytes.push(1);
        for (value, projection) in position.order.iter().zip(self.order).skip(self.prefix_len) {
            encode_checked_component(value, projection.descending, &mut bytes);
        }
        for value in &position.key {
            encode_checked_component(value, false, &mut bytes);
        }
        bytes.push(discriminator);
        Ok(bytes)
    }

    pub fn cut_key(&self, prefix: &[Value], cut: &Cut) -> Result<Vec<u8>, Invalid> {
        let limit = ORDER_BODY_BYTES - self.prefix_key_len(prefix)?;
        match cut {
            Cut::Low => Ok(vec![0]),
            Cut::High => Ok(vec![2]),
            Cut::Before(position) | Cut::After(position) => {
                require(position.order.starts_with(prefix), Invalid::Projection)?;
                self.position_bytes(
                    position,
                    if matches!(cut, Cut::After(_)) { 2 } else { 0 },
                    limit,
                )
            }
        }
    }

    pub(crate) fn validate_cut(&self, prefix: &[Value], cut: &Cut) -> Result<(), Invalid> {
        let limit = ORDER_BODY_BYTES - self.prefix_key_len(prefix)?;
        match cut {
            Cut::Low | Cut::High => Ok(()),
            Cut::Before(position) | Cut::After(position) => {
                require(position.order.starts_with(prefix), Invalid::Projection)?;
                self.position_len(position, limit).map(drop)
            }
        }
    }

    pub fn span(&self, span: &Span) -> Result<(), Invalid> {
        self.span_keys(span).map(drop)
    }

    pub(super) fn span_keys(&self, span: &Span) -> Result<(Vec<u8>, Vec<u8>), Invalid> {
        let lo = self.cut_key(&span.prefix, &span.lo)?;
        let hi = self.cut_key(&span.prefix, &span.hi)?;
        require(lo < hi, Invalid::Span)?;
        Ok((lo, hi))
    }

    fn components_into(
        &self,
        values: &[Value],
        fields: impl ExactSizeIterator<Item = (u32, bool)> + Clone,
        limit: usize,
        out: &mut Vec<u8>,
    ) -> Result<(), Invalid> {
        let exact = self.check_components(values, fields.clone(), limit)?;
        out.reserve_exact(exact);
        for (value, (_, descending)) in values.iter().zip(fields) {
            encode_checked_component(value, descending, out);
        }
        Ok(())
    }

    fn check_components(
        &self,
        values: &[Value],
        fields: impl ExactSizeIterator<Item = (u32, bool)>,
        limit: usize,
    ) -> Result<usize, Invalid> {
        require(values.len() == fields.len(), Invalid::Projection)?;
        let mut written = 0usize;
        for (value, (number, _)) in values.iter().zip(fields) {
            let field = &self.fields[self.slot(number)?];
            require(!field.nullable, Invalid::Projection)?;
            field.check(value)?;
            written += check_component_len(value, limit - written)?;
        }
        Ok(written)
    }
}

fn order(fields: &[Projection]) -> impl ExactSizeIterator<Item = (u32, bool)> + Clone + '_ {
    fields.iter().map(|p| (p.field, p.descending))
}

impl Field {
    /// Whether `value` may stand in this field: it has the field's scalar, and a
    /// number is one the wire can carry.
    pub fn check(&self, value: &Value) -> Result<(), Invalid> {
        let scalar = match value {
            Value::Null => return Err(Invalid::Projection),
            Value::Unsigned(_) => Scalar::Unsigned,
            Value::Signed(_) => Scalar::Signed,
            Value::Number(n) => {
                canonical(*n)?;
                Scalar::Number
            }
            Value::Boolean(_) => Scalar::Boolean,
            Value::Text(_) => Scalar::Text,
            Value::Bytes(_) => Scalar::Bytes,
        };
        require(scalar == self.scalar, Invalid::Projection)
    }
}

pub fn order_component(value: &Value) -> Result<Vec<u8>, Invalid> {
    let exact = check_component_len(value, MAX_KEY_BYTES)?;
    let mut out = Vec::with_capacity(exact);
    encode_checked_component(value, false, &mut out);
    Ok(out)
}

#[inline]
fn check_component_len(value: &Value, limit: usize) -> Result<usize, Invalid> {
    match value {
        Value::Null => Err(Invalid::Projection),
        Value::Unsigned(_) | Value::Signed(_) => {
            require(limit >= 8, Invalid::Length)?;
            Ok(8)
        }
        Value::Number(n) => {
            canonical(*n)?;
            require(limit >= 8, Invalid::Length)?;
            Ok(8)
        }
        Value::Boolean(_) => {
            require(limit >= 1, Invalid::Length)?;
            Ok(1)
        }
        Value::Text(text) => escaped_len(text.as_bytes(), limit),
        Value::Bytes(bytes) => escaped_len(bytes, limit),
    }
}

#[inline]
fn escaped_len(bytes: &[u8], limit: usize) -> Result<usize, Invalid> {
    let base = bytes.len().checked_add(2).ok_or(Invalid::Length)?;
    require(base <= limit, Invalid::Length)?;
    let extra = limit - base;
    let zeros = bytes.iter().filter(|&&b| b == 0).count();
    require(zeros <= extra, Invalid::Length)?;
    Ok(base + zeros)
}

#[inline]
fn encode_checked_component(value: &Value, descending: bool, out: &mut Vec<u8>) {
    const SIGN: u64 = 1 << 63;
    let write_u64 = |mut bits: u64, out: &mut Vec<u8>| {
        if descending {
            bits = !bits;
        }
        out.extend_from_slice(&bits.to_be_bytes());
    };
    match value {
        Value::Null => unreachable!("checked component cannot be null"),
        Value::Unsigned(n) => write_u64(*n, out),
        Value::Signed(n) => write_u64((*n as u64) ^ SIGN, out),
        Value::Number(n) => {
            let bits = (if *n == 0.0 { 0.0 } else { *n }).to_bits();
            write_u64(if bits & SIGN == 0 { bits ^ SIGN } else { !bits }, out);
        }
        Value::Boolean(bit) => {
            let b = u8::from(*bit);
            out.push(if descending { !b } else { b });
        }
        Value::Text(text) => encode_escaped_checked(text.as_bytes(), descending, out),
        Value::Bytes(bytes) => encode_escaped_checked(bytes, descending, out),
    }
}

fn encode_escaped_checked(bytes: &[u8], descending: bool, out: &mut Vec<u8>) {
    if !descending && !bytes.contains(&0) {
        out.extend_from_slice(bytes);
        out.extend_from_slice(&[0, 0]);
        return;
    }
    escape(bytes, |byte| {
        out.push(if descending { !byte } else { byte });
        Some(())
    })
    .expect("an exact-sized buffer has room for every byte");
}

#[inline]
pub(super) fn escape(bytes: &[u8], mut push: impl FnMut(u8) -> Option<()>) -> Option<()> {
    for &byte in bytes {
        push(byte)?;
        if byte == 0 {
            push(255)?;
        }
    }
    push(0)?;
    push(0)
}
