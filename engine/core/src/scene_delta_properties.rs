//! Authored fields retained with one node. A text-only node has no field allocation.
use super::{columns, CoreFault, Handle, Pool, Text};
use alloc::{boxed::Box, rc::Rc, vec::Vec};
#[path = "scene_delta_styles.rs"]
mod styles;
pub(super) use styles::{mix_bytes, mix_u64, FNV_OFFSET};
pub(crate) use styles::{Part, Retained};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[repr(u8)]
pub enum StringProperty {
    TestId,
    SemanticTag,
    NavigationKey,
    NavigationBack,
    Label,
    Value,
    RoleTokens,
    NavigationBar,
    NavigationScroll,
    Id,
    ImageSource,
    Href,
    Placeholder,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
enum Strings {
    #[default]
    Empty,
    One((StringProperty, Text)),
    Many(Box<[(StringProperty, Text)]>),
}

/// Copy the two unchanged runs into their final positions. A removal
/// reserves the smaller size so boxing the result needs no reallocation.
pub(super) fn edited<T: Clone>(
    rows: &[T],
    at: Result<usize, usize>,
    value: Option<T>,
) -> Result<Box<[T]>, CoreFault> {
    let (start, end) = match at {
        Ok(i) => (i, i + 1),
        Err(i) => (i, i),
    };
    let mut next = Vec::new();
    next.try_reserve_exact(rows.len() - (end - start) + usize::from(value.is_some()))?;
    next.extend_from_slice(&rows[..start]);
    next.extend(value);
    next.extend_from_slice(&rows[end..]);
    Ok(next.into_boxed_slice())
}

impl Strings {
    #[inline]
    fn as_slice(&self) -> &[(StringProperty, Text)] {
        match self {
            Self::Empty => &[],
            Self::One(entry) => core::slice::from_ref(entry),
            Self::Many(rows) => rows,
        }
    }
    fn set(&mut self, key: StringProperty, text: Option<Text>) -> Result<(), CoreFault> {
        let slice = self.as_slice();
        let at = slice.binary_search_by_key(&key, |&(k, _)| k);
        match (at, text) {
            (Ok(i), Some(t)) if slice[i].1 == t => {}
            (Ok(i), Some(t)) => match self {
                Self::One(e) => e.1 = t,
                Self::Many(rows) => rows[i].1 = t,
                Self::Empty => unreachable!("found a string in an empty record"),
            },
            (Err(_), None) => {}
            (Ok(_), None) if slice.len() == 1 => *self = Self::Empty,
            (Err(_), Some(t)) if slice.is_empty() => *self = Self::One((key, t)),
            (Ok(i), None) if slice.len() == 2 => *self = Self::One(slice[1 - i].clone()),
            (pos, val) => *self = Self::Many(edited(slice, pos, val.map(|t| (key, t)))?),
        }
        Ok(())
    }
}

/// A node's own fields: the record a node holds when its plan sets a property with a
/// field of its own. It has no member for carried columns.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub(crate) struct Fields {
    role: Option<u32>,
    level: Option<u32>,
    strings: Strings,
}

impl Fields {
    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.role.is_none() && self.level.is_none() && matches!(self.strings, Strings::Empty)
    }
    #[inline]
    fn string(&self, field: StringProperty) -> Option<&Text> {
        self.strings
            .as_slice()
            .iter()
            .find_map(|(k, t)| (*k == field).then_some(t))
    }
    pub(super) fn digest(&self) -> u64 {
        if self.is_empty() {
            return FNV_OFFSET;
        }
        let h = mix_u64(
            mix_u64(FNV_OFFSET, self.role.map_or(u64::MAX, u64::from)),
            self.level.map_or(u64::MAX, u64::from),
        );
        self.strings.as_slice().iter().fold(h, |h, (k, text)| {
            text.with_str(|s| mix_bytes(mix_u64(h, *k as u64), s.as_bytes()))
        })
    }
    #[inline]
    fn bytes(&self) -> usize {
        2 + 4 * (usize::from(self.role.is_some()) + usize::from(self.level.is_some()))
            + self
                .strings
                .as_slice()
                .iter()
                .map(|(_, s)| 4 + s.len())
                .sum::<usize>()
    }
    /// The mask, the role and level, then each string; `more` is the mask's other bits.
    #[inline]
    fn encode(&self, more: u16, bytes: &mut Vec<u8>) {
        let strings = self.strings.as_slice();
        let mask = strings.iter().fold(
            more | u16::from(self.role.is_some()) | u16::from(self.level.is_some()) << 1,
            |bits, &(k, _)| bits | 1u16 << (k as u8 + 2),
        );
        bytes.extend(mask.to_le_bytes());
        for value in [self.role, self.level].into_iter().flatten() {
            bytes.extend(value.to_le_bytes());
        }
        for (_, text) in strings {
            bytes.extend((text.len() as u32).to_le_bytes());
            text.0.read(|s| bytes.extend_from_slice(s.as_bytes()));
        }
    }
}

#[derive(Clone, Default)]
pub struct Properties(Option<Handle<Retained>>);
impl Properties {
    #[cfg(test)]
    pub(crate) fn identical(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => a.identical(b),
            (None, None) => true,
            _ => false,
        }
    }
    fn matches_retained(&self, fields: &Retained) -> bool {
        self.0.as_ref().is_some_and(|h| h.read(|old| old == fields))
    }
    pub(super) fn present(&self) -> bool {
        self.0.is_some()
    }
    pub fn role(&self) -> Option<u32> {
        self.0.as_ref()?.read(|f| f.own()?.role)
    }
    pub fn heading_level(&self) -> Option<u32> {
        self.0.as_ref()?.read(|f| f.own()?.level)
    }
    pub fn navigation_mode(text: &str) -> Result<u32, CoreFault> {
        match text {
            "auto" => Ok(0),
            "none" => Ok(1),
            "transparent" => Ok(2),
            _ => Err(CoreFault::TypeMismatch),
        }
    }
    pub fn owned(&self, field: StringProperty) -> Result<Option<alloc::string::String>, CoreFault> {
        self.with_string(field, super::owned_text).transpose()
    }
    pub fn string(&self, field: StringProperty) -> Option<Text> {
        self.0.as_ref()?.read(|f| f.own()?.string(field).cloned())
    }
    pub(crate) fn with_string<R>(
        &self,
        field: StringProperty,
        read: impl FnOnce(&str) -> R,
    ) -> Option<R> {
        self.0
            .as_ref()?
            .read(|f| f.own()?.string(field).map(|t| t.with_str(read)))
    }
    pub(crate) fn has_string(&self, field: StringProperty) -> bool {
        self.0
            .as_ref()
            .is_some_and(|h| h.read(|f| f.own().and_then(|o| o.string(field)).is_some()))
    }
    pub fn has_role_token(&self, token: &str) -> bool {
        self.with_string(StringProperty::RoleTokens, |roles| {
            roles.split_ascii_whitespace().any(|role| role == token)
        }) == Some(true)
    }
    pub(crate) fn string_eq(&self, field: StringProperty, expected: &str) -> bool {
        self.with_string(field, |s| s == expected) == Some(true)
    }
    /// Optional wire sections are reached through the pooled field record. An
    /// ordinary property reader always takes the same path to its field.
    pub fn style_choice(&self, field: u16) -> Option<u32> {
        self.0.as_ref()?.read(|f| f.entry::<u32, 1>(field))
    }
    pub fn style_choice_pair(&self, field: u16) -> Option<[u32; 2]> {
        self.0.as_ref()?.read(|f| f.entry::<[u32; 2], 3>(field))
    }
    pub fn carried(&self) -> Option<Rc<dyn columns::Set>> {
        self.0.as_ref()?.read(columns::held)
    }
    pub fn flag(&self, column: u16) -> Option<bool> {
        match self.carried()?.get(column)? {
            columns::Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub(super) fn bytes(&self) -> usize {
        self.0.as_ref().map_or(0, |h| {
            h.read(|f| {
                let parts = f.parts();
                f.own().map_or(2, Fields::bytes)
                    + usize::from(!parts.is_empty())
                    + parts.iter().map(|p| p.bytes()).sum::<usize>()
            })
        })
    }
    pub(super) fn encode(&self, bytes: &mut Vec<u8>) {
        if let Some(record) = &self.0 {
            record.read(|f| {
                let parts = f.parts();
                let more = u16::from(!parts.is_empty()) << 15;
                match f.own() {
                    Some(own) => own.encode(more, bytes),
                    None => bytes.extend(more.to_le_bytes()),
                }
                if !parts.is_empty() {
                    bytes.push(parts.iter().fold(0, |bits, part| bits | part.bit()));
                    for part in parts {
                        part.encode(bytes);
                    }
                }
            });
        }
    }
}
impl PartialEq for Properties {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => a.identical(b) || a.read(|x| b.read(|y| x == y)),
            (None, None) => true,
            _ => false,
        }
    }
}
impl Eq for Properties {}
impl core::fmt::Debug for Properties {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match &self.0 {
            Some(h) => h.read(|fields| core::fmt::Debug::fmt(fields, f)),
            None => f.write_str("{}"),
        }
    }
}
pub(crate) enum PropertyWrite {
    Role(Option<u32>),
    Heading(Option<u32>),
    String(StringProperty, Option<Text>),
    Choice(u16, u32),
    ClearChoice(u16),
    ChoicePair(u16, [u32; 2]),
    ClearChoicePair(u16),
    Section(alloc::boxed::Box<dyn Change>),
}

/// A change to an optional wire section. Only its writer links its representation.
pub(crate) trait Change {
    fn apply(&self, record: &mut Retained) -> Result<(), CoreFault>;
    fn refused(&self) -> Option<alloc::string::String>;
    fn column(&self) -> Option<(u16, Option<&columns::Value>)>;
}

struct Recent<T, const N: usize>([[Option<(u64, T)>; 2]; N]);
impl<T, const N: usize> Default for Recent<T, N> {
    fn default() -> Self {
        Self([const { [None, None] }; N])
    }
}
impl<T: Clone, const N: usize> Recent<T, N> {
    fn bucket(&mut self, hash: u64) -> &mut [Option<(u64, T)>; 2] {
        &mut self.0[((hash ^ (hash >> 32)) as usize) & (N - 1)]
    }
    fn get(&mut self, hash: u64, same: impl Fn(&T) -> bool) -> Option<T> {
        let bucket = self.bucket(hash);
        for i in 0..2 {
            if let Some((h, cached)) = &bucket[i] {
                if *h == hash && same(cached) {
                    let hit = cached.clone();
                    if i == 1 {
                        bucket.swap(0, 1);
                    }
                    return Some(hit);
                }
            }
        }
        None
    }
    fn put(&mut self, hash: u64, value: T) {
        let bucket = self.bucket(hash);
        bucket[1] = bucket[0].take();
        bucket[0] = Some((hash, value));
    }
}

#[derive(Default)]
pub(crate) struct RecentProperties {
    slots: Recent<Properties, 32>,
    parts: Recent<Rc<dyn Part>, 32>,
}
impl RecentProperties {
    fn dedup_parts(&mut self, fields: &mut Retained) {
        for part in fields.parts_mut() {
            let hash = mix_u64(part.digest(), u64::from(part.bit()));
            if let Some(hit) = self
                .parts
                .get(hash, |c| Rc::ptr_eq(c, part) || c.same(&**part))
            {
                *part = hit;
            } else {
                self.parts.put(hash, part.clone());
            }
        }
    }
    fn dedup(&mut self, props: &mut Properties) {
        let Some(handle) = &props.0 else { return };
        let hash = handle.read(Retained::digest);
        if let Some(hit) = self.slots.get(hash, |cached| *cached == *props) {
            *props = hit;
        } else {
            self.slots.put(hash, props.clone());
        }
    }
}

#[derive(Default)]
pub(crate) struct PropertyStorage {
    pub(super) pool: Option<Pool<Retained>>,
}
impl PropertyStorage {
    fn is_noop(current: &Properties, write: &PropertyWrite) -> bool {
        match write {
            PropertyWrite::Choice(field, choice) => current.style_choice(*field) == Some(*choice),
            PropertyWrite::ClearChoice(field) => current.style_choice(*field).is_none(),
            PropertyWrite::ChoicePair(field, pair) => {
                current.style_choice_pair(*field) == Some(*pair)
            }
            PropertyWrite::ClearChoicePair(field) => current.style_choice_pair(*field).is_none(),
            PropertyWrite::Role(role) => current.role() == *role,
            PropertyWrite::Heading(level) => current.heading_level() == *level,
            PropertyWrite::String(kind, text) => match &current.0 {
                None => text.is_none(),
                Some(h) => h.read(|f| f.own().and_then(|o| o.string(*kind)) == text.as_ref()),
            },
            PropertyWrite::Section(_) => false,
        }
    }

    fn apply_one(fields: &mut Retained, write: &PropertyWrite) -> Result<(), CoreFault> {
        use PropertyWrite::*;
        match write {
            String(kind, text) => {
                if text.is_some() || fields.own().and_then(|o| o.string(*kind)).is_some() {
                    fields.own_mut().strings.set(*kind, text.clone())?;
                }
            }
            Role(role) => {
                if fields.own().and_then(|o| o.role) != *role {
                    fields.own_mut().role = *role;
                }
            }
            Heading(level) => {
                if fields.own().and_then(|o| o.level) != *level {
                    fields.own_mut().level = *level;
                }
            }
            Choice(field, choice) => fields.set_entry::<u32, 1>(*field, Some(*choice))?,
            ClearChoice(field) => fields.set_entry::<u32, 1>(*field, None)?,
            ChoicePair(field, pair) => fields.set_entry::<[u32; 2], 3>(*field, Some(*pair))?,
            ClearChoicePair(field) => fields.set_entry::<[u32; 2], 3>(*field, None)?,
            Section(change) => change.apply(fields)?,
        }
        Ok(())
    }

    #[cfg(test)]
    fn update(
        &mut self,
        current: &Properties,
        write: &PropertyWrite,
    ) -> Result<Properties, CoreFault> {
        let mut next = current.clone();
        self.update_run_in_place(&mut next, core::iter::once(write), None)?;
        Ok(next)
    }

    pub(crate) fn update_run_in_place<'a>(
        &mut self,
        current: &mut Properties,
        mut writes: impl Iterator<Item = &'a PropertyWrite>,
        mut recent: Option<&mut RecentProperties>,
    ) -> Result<(), CoreFault> {
        // Skip equal assignments before copying or mutating a retained optional section.
        let Some(first) = writes.find(|write| !Self::is_noop(current, write)) else {
            return Ok(());
        };
        if let Some(handle) = current.0.as_ref().filter(|h| h.sole()) {
            let empty = handle.write(|fields| {
                for write in core::iter::once(first).chain(writes) {
                    Self::apply_one(fields, write)?;
                }
                fields.compact();
                if let Some(cache) = recent.as_deref_mut() {
                    cache.dedup_parts(fields);
                }
                Ok::<bool, CoreFault>(fields.is_empty())
            })?;
            if empty {
                *current = Properties::default();
            } else if let Some(cache) = recent.as_deref_mut() {
                cache.dedup(current);
            }
            return Ok(());
        }
        let mut fields = current
            .0
            .as_ref()
            .map_or_else(Retained::default, |h| h.read(Clone::clone));
        for write in core::iter::once(first).chain(writes) {
            Self::apply_one(&mut fields, write)?;
        }
        fields.compact();
        if fields.is_empty() {
            *current = Properties::default();
            return Ok(());
        }
        if current.matches_retained(&fields) {
            return Ok(());
        }
        let hash = recent.as_ref().map(|_| fields.digest());
        if let (Some(cache), Some(hash)) = (recent.as_deref_mut(), hash) {
            if let Some(cached) = cache.slots.get(hash, |c| c.matches_retained(&fields)) {
                *current = cached;
                return Ok(());
            }
            cache.dedup_parts(&mut fields);
        }
        let pool = self.pool.get_or_insert_with(Pool::default);
        let next = Properties(Some(pool.put(fields)?));
        if let (Some(cache), Some(hash)) = (recent, hash) {
            cache.slots.put(hash, next.clone());
        }
        *current = next;
        Ok(())
    }
}

/// A property binding lowered by the plan, with its committed scene representation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    HostStyle(u16),
    /// One bound border on a repeated node. The high bit carries its written bit.
    Border {
        ordinal: u16,
        property: u8,
    },
    Text,
    Role,
    Heading,
    Style(crate::style_ir::StylePropId, bool),
    String(StringProperty),
    /// A carried column: its property ordinal in the kernel schema and its kind.
    Column(u16, columns::Kind),
}

const _: () = assert!(core::mem::size_of::<Field>() == 4);

impl Field {
    /// A controlled editor projects its value and placeholder into layout only
    /// after its literal sizing mode is known, in both static and keyed mounts.
    pub fn push_binding<T>(self, fields: &mut Vec<T>, binding: T) {
        if cfg!(exact_native)
            && matches!(
                self,
                Self::Style(crate::style_ir::StylePropId::FIELD_SIZING, _)
            )
        {
            fields.insert(0, binding);
        } else {
            fields.push(binding);
        }
    }

    pub fn border(ordinal: u16, p: crate::style_ir::StylePropId, written: bool) -> Option<Self> {
        if p.border_width_side().is_none() && p.border_style_side().is_none() {
            return None;
        }
        Some(Self::Border {
            ordinal,
            property: u8::try_from(p.0).ok()? | u8::from(written) << 7,
        })
    }

    /// A refused text or lookup-name binding clears the value. Any other
    /// binding refusal must abort the transaction.
    pub fn unsets_on_refusal(self) -> bool {
        matches!(self, Self::Text | Self::String(StringProperty::TestId))
    }

    pub fn set_string(
        self,
        turn: &mut crate::Turn<'_>,
        id: crate::SlotId,
        text: &str,
        roles: &[(&str, u32)],
    ) -> Result<(), CoreFault> {
        match self {
            Self::Text => turn.set_text(id, text),
            Self::String(kind) => turn.set_string_property(id, kind, text),
            Self::Role if text.trim().is_empty() => {
                turn.clear_string_property(id, StringProperty::RoleTokens)?;
                turn.set_role(id, None)
            }
            // Keep an unknown token list so the scene reader can refuse it by its spelling.
            Self::Role => {
                let role = text.split_ascii_whitespace().find_map(|word| {
                    roles
                        .iter()
                        .find(|(token, _)| token.eq_ignore_ascii_case(word))
                });
                turn.set_string_property(id, StringProperty::RoleTokens, text)?;
                turn.set_role(id, role.map(|r| r.1))
            }
            // A column is written through its link, never here.
            Self::HostStyle(_)
            | Self::Border { .. }
            | Self::Style(..)
            | Self::Heading
            | Self::Column(..) => Err(CoreFault::TypeMismatch),
        }
    }
}

/// The evaluated operand of a published field. An absent operand clears it.
#[derive(Clone, Copy)]
pub enum Operand<'a> {
    Text(&'a str),
    Bool(bool),
    Level(u32),
    Number(f64),
    /// A value that is no boolean, number or string: of no property's kind.
    Other,
}
impl Field {
    pub fn publish(
        self,
        turn: &mut crate::Turn<'_>,
        names: &mut crate::scene_names::Names,
        id: crate::SlotId,
        value: Option<Operand<'_>>,
        roles: &[(&str, u32)],
    ) -> Result<(), CoreFault> {
        self.publish_selected::<true>(turn, names, id, value, roles)
    }
    pub fn publish_selected<const STYLES: bool>(
        self,
        turn: &mut crate::Turn<'_>,
        names: &mut crate::scene_names::Names,
        id: crate::SlotId,
        value: Option<Operand<'_>>,
        roles: &[(&str, u32)],
    ) -> Result<(), CoreFault> {
        // The name index changes only after the property write has accepted the node.
        let (field, edge) = match self {
            Self::Border { ordinal, property } if STYLES => (
                Self::Style(
                    crate::style_ir::StylePropId(u16::from(property & 127)),
                    property & 128 != 0,
                ),
                Some(ordinal),
            ),
            field => (field, None),
        };
        match (field, value) {
            (Self::HostStyle(ordinal), Some(value)) if STYLES => {
                use crate::style_ir::literal::Literal;
                let value = match value {
                    Operand::Number(n) => Literal::Number(n),
                    Operand::Text(s) => Literal::Str(s),
                    _ => return Err(CoreFault::TypeMismatch),
                };
                let choice = turn
                    .session
                    .declaration(id)
                    .and_then(|declaration| turn.baked?.paint(declaration, ordinal, value))
                    .ok_or(CoreFault::MalformedStyle)?;
                turn.set_style_choice(id, ordinal, choice)
            }
            (Self::Border { .. } | Self::HostStyle(_), _) => Err(CoreFault::TypeMismatch),
            (Self::Heading, Some(Operand::Level(n))) => turn.set_heading_level(id, n),
            (Self::Style(property, written), Some(operand)) if STYLES => {
                use crate::style_ir::{
                    literal::{self, Literal},
                    StyleOperand,
                };
                let value = match operand {
                    Operand::Number(n) => Literal::Number(n),
                    Operand::Bool(b) => Literal::Bool(b),
                    Operand::Text(s) => Literal::Str(s),
                    _ => return Err(CoreFault::TypeMismatch),
                };
                let names = turn.session.layout.names();
                let scalar = literal::value_in(property, value, names);
                let declaration = if scalar.is_none() && turn.baked.is_some() {
                    turn.declaration(id)
                } else {
                    None
                };
                match scalar.or_else(|| turn.baked_style(declaration, property, written, value)) {
                    Some(typed) => {
                        if let Some(ordinal) = edge {
                            turn.set_style_choice(
                                id,
                                ordinal,
                                typed.edge_scalar().ok_or(CoreFault::TypeMismatch)?,
                            )?;
                        }
                        turn.set_style_value(
                            id,
                            property,
                            Some(StyleOperand::binding(typed, written)),
                        )
                    }
                    None if matches!(value, Literal::Str(s) if literal::clears(s))
                        || turn
                            .baked
                            .is_some_and(|b| b.clears(declaration, property, written, value)) =>
                    {
                        if let Some(ordinal) = edge {
                            turn.set_style_choice(id, ordinal, u32::MAX)?;
                        }
                        turn.set_style_value(id, property, None)
                    }
                    None => Err(CoreFault::MalformedStyle),
                }
            }
            (Self::Style(property, _), None) if STYLES => {
                if let Some(ordinal) = edge {
                    turn.set_style_choice(id, ordinal, u32::MAX)?;
                }
                turn.set_style_value(id, property, None)
            }
            (Self::Style(..), _)
            | (Self::Column(..), None)
            | (
                _,
                Some(Operand::Number(_) | Operand::Level(_) | Operand::Bool(_) | Operand::Other),
            ) => Err(CoreFault::TypeMismatch),
            (_, Some(Operand::Text(text))) => self.set_string(turn, id, text, roles),
            (Self::Heading, None) => turn.clear_heading_level(id),
            (Self::String(k), None) => turn.clear_string_property(id, k),
            (Self::Text | Self::Role, None) => self.set_string(turn, id, "", roles),
        }?;
        match (field, value) {
            (Self::HostStyle(_), _) => Ok(()),
            (Self::Border { .. }, _) => Err(CoreFault::TypeMismatch),
            (Self::Text, text) => {
                turn.text_present(id, text.is_some())?;
                names.show(id, text.is_some())
            }
            (Self::String(StringProperty::TestId), Some(Operand::Text(name))) => {
                names.rename(id, Some(name.into()))
            }
            (Self::String(StringProperty::TestId), None) => names.rename(id, None),
            _ => Ok(()),
        }
    }
}

/// Authored fields interpreted on a displayed text or input node.
pub struct DisplayFields {
    pub typography: Option<Typography>,
    pub role: Option<u32>,
    pub heading: Option<(u32, f32, u32)>,
    pub label: Option<alloc::string::String>,
    pub text: Option<alloc::string::String>,
}
impl super::TextNode {
    pub fn display_fields(&self, text: bool, input: bool) -> Result<DisplayFields, CoreFault> {
        let props = &self.properties;
        let heading = props
            .string_eq(StringProperty::RoleTokens, "heading")
            .then(|| {
                (
                    props.heading_level().unwrap_or(2),
                    self.layout.map_or(16., |l| l.text.size(l.font_size)),
                    self.layout
                        .filter(|l| l.text.start.weight != 0)
                        .map_or(400, |l| u32::from(l.text.start.weight)),
                )
            });
        let value = if text {
            Some(self.text.try_string()?)
        } else if input {
            props.owned(StringProperty::Value)?
        } else {
            None
        };
        Ok(DisplayFields {
            typography: if text || input {
                self.typography(heading.is_some())
            } else {
                None
            },
            role: props.role(),
            heading,
            label: props.owned(StringProperty::Label)?,
            text: value.filter(|s| !s.is_empty()),
        })
    }
    pub fn frame(&self) -> [f32; 4] {
        let [x, y, w, h, _] = self.layout.map_or([0.; 5], |l| l.points());
        [x, y, w, h]
    }
}

impl DisplayFields {
    pub fn authored_role(&self, default: u32, decorative: bool, none: u32) -> Option<u32> {
        if decorative
            && self.role.is_none_or(|r| r == default)
            && self.label.as_deref().is_none_or(str::is_empty)
        {
            Some(none)
        } else {
            self.role.filter(|r| *r != default)
        }
    }
}
pub struct ImageFields {
    pub kind: u32,
    pub source: alloc::string::String,
    pub tint: Option<[u32; 2]>,
}
impl super::TextNode {
    pub fn image(&self, resolve: fn(&str) -> &str) -> Result<Option<ImageFields>, CoreFault> {
        let Some(source) = self.properties.owned(StringProperty::ImageSource)? else {
            return Ok(None);
        };
        let symbol = source.strip_prefix("symbol:");
        let kind = if symbol.is_some() {
            2
        } else if source.starts_with("https://") || source.starts_with("http://") {
            0
        } else {
            1
        };
        let tint = symbol
            .and(self.layout)
            .filter(|l| l.text.colour())
            .map(|l| l.text.ink(l.color, l.dark));
        let source = symbol
            .map(resolve)
            .map(alloc::string::String::from)
            .unwrap_or(source);
        Ok(Some(ImageFields { kind, source, tint }))
    }
    fn typography(&self, heading: bool) -> Option<Typography> {
        let layout = self.layout?;
        let font = layout.text.size(layout.font_size);
        let leading = layout.text.start.line_height(font);
        Some(Typography {
            font: (layout.text.font() && !heading).then_some(font),
            color: layout
                .text
                .colour()
                .then(|| layout.text.ink(layout.color, layout.dark)),
            weight: layout.text.scene_weight(heading).into(),
            own_weight: layout.text.own_weight().into(),
            alignment: layout.text.alignment(layout.direction),
            direction: if layout.text.directed() {
                layout.direction as u32 + 1
            } else {
                0
            },
            #[cfg(exact_typography)]
            baseline: f32::from_bits(layout.content_baseline),
            #[cfg(not(exact_typography))]
            baseline: layout.points()[4],
            line_height: leading.unwrap_or_default(),
            has_line_height: leading.is_some(),
            #[cfg(exact_typography)]
            face: layout.text.face,
        })
    }
    pub fn paint_position(&self) -> Option<(bool, bool)> {
        self.paint_position_with_tint(false)
    }
    pub fn paint_position_with_tint(&self, tinted_image: bool) -> Option<(bool, bool)> {
        self.paint_position_for(tinted_image, true)
    }
    #[inline]
    pub fn paint_position_for(
        &self,
        host_policy: bool,
        authored_tag: bool,
    ) -> Option<(bool, bool)> {
        let l = self.layout?;
        l.parent?;
        if authored_tag
            && self
                .properties
                .string(StringProperty::SemanticTag)
                .is_some_and(|tag| tag == "dialog")
        {
            return None;
        }
        let policy = !l.sticky()
            && (host_policy
                || self
                    .properties
                    .string(StringProperty::ImageSource)
                    .is_some_and(|s| s.starts_with("symbol:")));
        (l.relative || policy).then_some((l.relative, policy))
    }
}

/// The resolved typography of one text row in point units.
pub struct Typography {
    pub font: Option<f32>,
    pub color: Option<[u32; 2]>,
    pub weight: u32,
    pub own_weight: u32,
    pub alignment: u32,
    pub direction: u32,
    pub baseline: f32,
    pub line_height: f32,
    pub has_line_height: bool,
    #[cfg(exact_typography)]
    pub face: crate::style_ir::TextFace,
}

impl crate::Turn<'_> {
    /// Collect mounted and in-turn staged split-pane sites (`NavigationKey` panes,
    /// `navigationSplit="placeholder"` boxes, and `NavigationBack` outlets) before
    /// `flush_layout()` so per-column width constraints apply in one layout turn
    /// (`LLP 1212.003` D1, `P1`).
    pub fn split_sites(&self, split_prop: u16, presentation: u16) -> crate::SplitSites {
        use crate::{journal::Write, SlotId};
        use alloc::collections::{BTreeMap, BTreeSet};
        use columns::Value as ColValue;
        let mut keyed = BTreeMap::<SlotId, u64>::new();
        let mut presentations = BTreeMap::new();
        let mut placeholders = BTreeSet::<SlotId>::new();
        let mut outlets = BTreeSet::<SlotId>::new();
        self.session.scene.reader.for_each_node(|node| {
            if let Some(Ok(visit)) = node
                .properties
                .with_string(StringProperty::NavigationKey, str::parse::<u64>)
            {
                keyed.insert(node.id, visit);
            }
            if node.properties.has_string(StringProperty::NavigationBack) {
                outlets.insert(node.id);
            }
            if let Some(set) = node.properties.carried() {
                if matches!(set.get(split_prop), Some(ColValue::Str(t)) if *t == "placeholder") {
                    placeholders.insert(node.id);
                }
                if let Some(ColValue::Str(text)) = set.get(presentation) {
                    presentations.insert(node.id, text.clone());
                }
            }
            true
        });
        for write in &self.session.scratch.writes {
            match write {
                Write::Remove(id) => {
                    keyed.remove(id);
                    presentations.remove(id);
                    placeholders.remove(id);
                    outlets.remove(id);
                }
                Write::Property(id, PropertyWrite::String(StringProperty::NavigationKey, text)) => {
                    match text
                        .as_ref()
                        .and_then(|t| t.with_str(|s| s.parse::<u64>().ok()))
                    {
                        Some(visit) => {
                            keyed.insert(*id, visit);
                        }
                        None => {
                            keyed.remove(id);
                        }
                    }
                }
                Write::Property(
                    id,
                    PropertyWrite::String(StringProperty::NavigationBack, text),
                ) => {
                    if text.is_some() {
                        outlets.insert(*id);
                    } else {
                        outlets.remove(id);
                    }
                }
                Write::Property(id, PropertyWrite::Section(change)) => {
                    if let Some((col, value)) = change.column() {
                        if col == presentation {
                            if let Some(ColValue::Str(text)) = value {
                                presentations.insert(*id, text.clone());
                            } else {
                                presentations.remove(id);
                            }
                        } else if col == split_prop {
                            if matches!(value, Some(ColValue::Str(t)) if *t == "placeholder") {
                                placeholders.insert(*id);
                            } else {
                                placeholders.remove(id);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        crate::SplitSites {
            keyed: keyed.into_iter().collect(),
            presentations,
            placeholders: placeholders.into_iter().collect(),
            outlets: outlets.into_iter().collect(),
        }
    }

    /// Resolve the first matching ID in document order before checking its role.
    pub fn has_dialog_target(
        &self,
        target_id: &str,
        popover_prop: u16,
        kind: crate::DialogTarget,
    ) -> bool {
        use crate::{journal::Write, DialogTarget};
        use alloc::collections::BTreeSet;
        if target_id.is_empty() {
            return false;
        }
        let reader = &self.session.scene.reader;
        let writes = &self.session.scratch.writes;
        let mut ids = BTreeSet::new();
        reader.for_each_node(|node| {
            if node.properties.string_eq(StringProperty::Id, target_id) {
                ids.insert(node.id);
            }
            true
        });
        for write in writes {
            match write {
                Write::Remove(slot) => {
                    ids.remove(slot);
                }
                Write::Property(slot, PropertyWrite::String(StringProperty::Id, value)) => {
                    if value.as_ref().is_some_and(|s| *s == target_id) {
                        ids.insert(*slot);
                    } else {
                        ids.remove(slot);
                    }
                }
                _ => {}
            }
        }
        let Some(slot) = ids
            .into_iter()
            .min_by_key(|&id| self.document_order(id).ok())
        else {
            return false;
        };
        if matches!(kind, DialogTarget::Anchor) {
            return true;
        }
        let props = reader.get(slot).map(|n| n.properties).unwrap_or_default();
        let mut dialog = props.string_eq(StringProperty::SemanticTag, "dialog");
        let mut alert = props.string_eq(StringProperty::RoleTokens, "alertdialog");
        let mut popover = props
            .carried()
            .is_some_and(|set| set.get(popover_prop).is_some());
        for write in writes {
            let Write::Property(id, field) = write else {
                continue;
            };
            if *id != slot {
                continue;
            }
            match field {
                PropertyWrite::String(StringProperty::SemanticTag, value) => {
                    dialog = value.as_ref().is_some_and(|s| *s == "dialog");
                }
                PropertyWrite::String(StringProperty::RoleTokens, value) => {
                    alert = value.as_ref().is_some_and(|s| *s == "alertdialog");
                }
                PropertyWrite::Section(change) => {
                    if let Some((_, value)) =
                        change.column().filter(|(col, _)| *col == popover_prop)
                    {
                        popover = value.is_some();
                    }
                }
                _ => {}
            }
        }
        match kind {
            DialogTarget::Modal => dialog || (popover && alert),
            DialogTarget::Popover => popover && !alert,
            DialogTarget::Anchor => true,
        }
    }
}

#[cfg(test)]
#[path = "scene_delta_properties_tests.rs"]
mod tests;
