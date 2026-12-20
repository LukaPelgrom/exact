//! Optional sections of a pooled field record in their wire order. A section
//! supplies its own equality and encoder, selected when its first value is set.
use super::{CoreFault, Fields};
use alloc::{boxed::Box, rc::Rc, vec::Vec};
use core::{any::Any, fmt};

pub(crate) const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

#[inline]
pub(crate) fn mix_u64(hash: u64, value: u64) -> u64 {
    let h = (hash.rotate_left(13) ^ value).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h ^ (h >> 31)
}

#[inline]
pub(crate) fn mix_bytes(hash: u64, bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(mix_u64(hash, bytes.len() as u64), |h, &b| {
            mix_u64(h, u64::from(b))
        })
}

pub(crate) trait Part: Any + fmt::Debug {
    fn bit(&self) -> u8;
    fn same(&self, other: &dyn Part) -> bool;
    fn digest(&self) -> u64;
    fn bytes(&self) -> usize;
    fn encode(&self, bytes: &mut Vec<u8>);
}
impl PartialEq for dyn Part {
    fn eq(&self, other: &Self) -> bool {
        self.same(other)
    }
}
impl Eq for dyn Part {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Retained {
    Plain(Fields),
    Extended {
        own: Option<Box<Fields>>,
        parts: Box<[Rc<dyn Part>]>,
    },
}

const _: () = assert!(size_of::<Retained>() == size_of::<Fields>());

impl Default for Retained {
    fn default() -> Self {
        Self::Plain(Fields::default())
    }
}

impl Retained {
    #[inline]
    pub(super) fn own(&self) -> Option<&Fields> {
        match self {
            Self::Plain(f) => Some(f),
            Self::Extended { own, .. } => own.as_deref(),
        }
    }
    #[inline]
    pub(super) fn own_mut(&mut self) -> &mut Fields {
        match self {
            Self::Plain(f) => f,
            Self::Extended { own, .. } => own.get_or_insert_with(Box::default),
        }
    }
    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        matches!(self, Self::Plain(f) if f.is_empty())
    }
    pub(super) fn compact(&mut self) {
        if let Self::Extended { own, .. } = self {
            if own.as_deref().is_some_and(Fields::is_empty) {
                *own = None;
            }
        }
    }
    pub(super) fn digest(&self) -> u64 {
        self.parts()
            .iter()
            .fold(self.own().map_or(FNV_OFFSET, Fields::digest), |h, part| {
                mix_u64(mix_u64(h, u64::from(part.bit())), part.digest())
            })
    }
    #[inline]
    pub(super) fn parts(&self) -> &[Rc<dyn Part>] {
        match self {
            Self::Plain(_) => &[],
            Self::Extended { parts, .. } => parts,
        }
    }
    #[inline]
    pub(super) fn parts_mut(&mut self) -> &mut [Rc<dyn Part>] {
        match self {
            Self::Plain(_) => &mut [],
            Self::Extended { parts, .. } => parts,
        }
    }
    pub(crate) fn part<T: Part>(&self) -> Option<&T> {
        self.parts()
            .iter()
            .find_map(|p| (&**p as &dyn Any).downcast_ref())
    }
    pub(crate) fn part_mut<T: Part>(&mut self) -> Option<&mut T> {
        self.parts_mut().iter_mut().find_map(|p| {
            let part: &mut dyn Any = Rc::get_mut(p)?;
            part.downcast_mut()
        })
    }
    pub(crate) fn replace(
        &mut self,
        bit: u8,
        value: Option<Rc<dyn Part>>,
    ) -> Result<(), CoreFault> {
        if let Self::Plain(fields) = self {
            let Some(value) = value else { return Ok(()) };
            let mut parts = Vec::new();
            parts.try_reserve_exact(1)?;
            parts.push(value);
            let own = (!fields.is_empty()).then(|| Box::new(core::mem::take(fields)));
            *self = Self::Extended {
                own,
                parts: parts.into_boxed_slice(),
            };
        } else if let Self::Extended { own, parts } = self {
            match (parts.binary_search_by_key(&bit, |p| p.bit()), value) {
                (Ok(i), Some(v)) => parts[i] = v,
                (Ok(_), None) if parts.len() == 1 => {
                    *self = Self::Plain(own.take().map(|f| *f).unwrap_or_default());
                }
                (Err(_), None) => {}
                (pos, val) => *parts = super::edited(parts, pos, val)?,
            }
        }
        Ok(())
    }
    pub(super) fn entry<V: EntryValue, const BIT: u8>(&self, field: u16) -> Option<V> {
        let rows = &self.part::<MapPart<V, BIT>>()?.0;
        rows.binary_search_by_key(&field, |p| p.0)
            .ok()
            .map(|i| rows[i].1)
    }
    pub(super) fn set_entry<V: EntryValue, const BIT: u8>(
        &mut self,
        field: u16,
        value: Option<V>,
    ) -> Result<(), CoreFault> {
        let old = self.part::<MapPart<V, BIT>>().map_or(&[][..], |v| &v.0);
        let at = old.binary_search_by_key(&field, |p| p.0);
        match (at, value) {
            (Ok(i), Some(v)) if old[i].1 == v => return Ok(()),
            (Err(_), None) => return Ok(()),
            (Ok(_), None) if old.len() == 1 => return self.replace(BIT, None),
            (Ok(i), Some(v)) => {
                if let Some(existing) = self.part_mut::<MapPart<V, BIT>>() {
                    existing.0[i].1 = v;
                    return Ok(());
                }
            }
            _ => {}
        }
        let old = self.part::<MapPart<V, BIT>>().map_or(&[][..], |v| &v.0);
        let boxed = super::edited(old, at, value.map(|v| (field, v)))?;
        if let Some(existing) = self.part_mut::<MapPart<V, BIT>>() {
            existing.0 = boxed;
            Ok(())
        } else {
            self.replace(BIT, Some(Rc::new(MapPart::<V, BIT>(boxed))))
        }
    }
}

pub(super) trait EntryValue: Copy + Eq + fmt::Debug + 'static {
    const ROW_BYTES: usize;
    fn digest(self, key: u16, hash: u64) -> u64;
    fn encode(self, bytes: &mut Vec<u8>);
}

impl EntryValue for u32 {
    const ROW_BYTES: usize = 6;
    fn digest(self, key: u16, hash: u64) -> u64 {
        mix_u64(hash, (u64::from(key) << 32) | u64::from(self))
    }
    fn encode(self, bytes: &mut Vec<u8>) {
        bytes.extend(self.to_le_bytes());
    }
}

impl EntryValue for [u32; 2] {
    const ROW_BYTES: usize = 10;
    fn digest(self, key: u16, hash: u64) -> u64 {
        mix_u64(
            mix_u64(hash, u64::from(key)),
            (u64::from(self[0]) << 32) | u64::from(self[1]),
        )
    }
    fn encode(self, bytes: &mut Vec<u8>) {
        bytes.extend(self[0].to_le_bytes());
        bytes.extend(self[1].to_le_bytes());
    }
}

#[derive(Debug, PartialEq, Eq)]
struct MapPart<V, const BIT: u8>(Box<[(u16, V)]>);

impl<V: EntryValue, const BIT: u8> Part for MapPart<V, BIT> {
    fn bit(&self) -> u8 {
        BIT
    }
    fn same(&self, other: &dyn Part) -> bool {
        (other as &dyn Any).downcast_ref() == Some(self)
    }
    fn digest(&self) -> u64 {
        self.0.iter().fold(FNV_OFFSET, |h, &(k, v)| v.digest(k, h))
    }
    fn bytes(&self) -> usize {
        4 + V::ROW_BYTES * self.0.len()
    }
    fn encode(&self, bytes: &mut Vec<u8>) {
        bytes.extend((self.0.len() as u32).to_le_bytes());
        for &(field, value) in &self.0 {
            bytes.extend(field.to_le_bytes());
            value.encode(bytes);
        }
    }
}
