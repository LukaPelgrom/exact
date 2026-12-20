//! A keyed region in the turn that delivers its list: the decoder of the reply named the
//! places at which the list differs from the one kept, and the occurrences kept there are the
//! only ones read (LLP 1190 C9.2).
use super::*;
use crate::{Item, Own};
use exact_core_eval::{instruction, ResourcePart};
use exact_plan::{bytes::Reader, Items, Stdlib};

/// The resource a body reads whole, when it does nothing else.
#[inline]
pub fn resource(body: &[u8]) -> Option<u32> {
    const RESOURCE: u8 = Opcode::LoadResource as u8;
    const RETURN: u8 = Opcode::Return as u8;
    match *body {
        [RESOURCE, a, b, c, d, RETURN] => Some(u32::from_le_bytes([a, b, c, d])),
        _ => None,
    }
}

/// Whether a key's body reads nothing but its item and that item's index, whatever the item:
/// each instruction, run in order, computes from those and from the body's constants, and no
/// instruction left out here is one. A route's entry reads the plan's routes and may journal
/// a refusal, and the clock is the session's. Asked when a product's links are made, and by
/// the links that load any plan.
#[inline]
pub fn own(body: &[u8]) -> bool {
    own_with(body, true)
}

/// Whether a key's body reads nothing but its item (not even its index), so shifting an
/// identical item to another position keeps its key and identity unchanged.
#[inline]
pub(crate) fn own_item_only(body: &[u8]) -> bool {
    own_with(body, false)
}

#[inline]
fn own_with(body: &[u8], allow_index: bool) -> bool {
    use Opcode::{
        Add, BindLocal, Bool, Call, Concat, Div, DropLocal, Eq, Field, Ge, Gt, Le, List, LoadIndex,
        LoadItem, LoadLocal, Lt, Mul, Ne, Neg, Not, Number, Pop, Record, Rem, Return, Str, Sub,
        Unit, Unwrap,
    };
    let mut r = Reader::new(body);
    while !r.is_empty() {
        match instruction(&mut r) {
            Ok((LoadItem, [0, ..])) => {}
            Ok((LoadIndex, [0, ..])) if allow_index => {}
            Ok((Call, [call, ..])) if Stdlib::from_wire(call as u8).is_some_and(pure) => {}
            Ok((
                Number
                | Str
                | Unit
                | Bool
                | Add
                | Sub
                | Mul
                | Div
                | Rem
                | Neg
                | Field
                | Concat
                | Eq
                | Ne
                | Lt
                | Le
                | Gt
                | Ge
                | Not
                | Pop
                | Unwrap
                | BindLocal
                | LoadLocal
                | DropLocal
                | Record
                | List
                | Opcode::Some
                | Opcode::None
                | Return,
                _,
            )) => {}
            _ => return false,
        }
    }
    true
}

/// Whether a library entry's answer is its arguments' alone.
#[inline]
fn pure(call: Stdlib) -> bool {
    use Stdlib::*;
    matches!(
        call,
        ToFixed
            | FormatTime
            | ToString
            | Length
            | Range
            | EncodeRouteSegment
            | Join
            | Slice
            | Includes
            | ParseNumber
            | Concat
            | At
            | First
            | Max
            | Trim
            | Min
            | Floor
            | IsEmpty
            | IndexOf
            | Round
            | Ceil
            | StartsWith
            | ReplaceAll
            | EscapeHtml
            | SortBy
            | Split
            | EncodeURIComponent
            | EndsWith
            | Flat
            | Sum
            | ToLowerCase
            | ToUpperCase
            | Sin
            | Cos
            | CalendarDiff
            | FormatDecimal
            | FormatDate
            | FormatNumber
            | FormatDay
    )
}

impl Forest {
    /// [`Self::occurrences`] of a region in a product whose links name, by `from`, the
    /// resource whose delivered list each of some regions matches at its places: from the
    /// places alone where [`Self::at_places`] answers.
    pub fn delivered(
        &self,
        region: u32,
        p: &Plan,
        scope: &mut dyn Scope,
        kept: &dyn Kept,
        from: fn(&Plan, u32) -> Option<u32>,
    ) -> Result<Occurrences, Trap> {
        match self.at_places(region, p, scope, kept, from) {
            Some(found) => Ok(found),
            None => self.occurrences(region, p, scope, kept),
        }
    }

    /// The occurrences of a region whose subject is the resource `from` names, read whole, and
    /// whose key is its item's own ([`own`]), in the turn that delivers that resource a list
    /// whose decoder named the places: at every other place the occurrence kept there stands,
    /// and at a named place whose key is the kept one that key's identity and bytes do. `None`
    /// for any other region and turn, none of whose keys has run, and where a key is another
    /// than the kept one: the region is then matched whole, and runs what ran here again.
    fn at_places(
        &self,
        region: u32,
        p: &Plan,
        scope: &mut dyn Scope,
        kept: &dyn Kept,
        from: fn(&Plan, u32) -> Option<u32>,
    ) -> Option<Occurrences> {
        // The landing: the source after those of the plan's mutations, which no instruction
        // reads, holds the delivered list, its places, and what it was decoded against, in
        // the turn that delivers it.
        let Ok(Value::Record(landing)) = scope.mutation(p.mutations.len(), false, 0) else {
            return None;
        };
        let resource = from(p, region)?;
        let Ok(Value::List(items)) = scope.resource(resource, ResourcePart::Value, 0) else {
            return None;
        };
        let reg = self.region_exec(p, region).ok()?;
        let key = reg.key.as_ref()?;
        let [Value::List(reply), Value::List(places), rest @ ..] = &landing[..] else {
            return None;
        };
        if !Items::ptr_eq(&items, reply) {
            return None;
        }
        let mut sorted = true;
        let runs = if let [_, _, Value::List(raw)] = rest {
            let old_len = kept.unique_len(false)?;
            let row = &p.regions[region as usize];
            if raw.len() % 3 != 0 || !own_item_only(&p.code_at(row.key)) {
                return None;
            }
            let mut runs = Vec::with_capacity(raw.len() / 3);
            let mut covered = places.len();
            let mut end = 0;
            for chunk in raw.chunks_exact(3) {
                let old = chunk[0].as_number()? as usize;
                let new = chunk[1].as_number()? as usize;
                let len = chunk[2].as_number()? as usize;
                if len == 0
                    || old.checked_add(len)? > old_len
                    || new.checked_add(len)? > items.len()
                {
                    return None;
                }
                sorted &= old >= end;
                end = old + len;
                covered = covered.checked_add(len)?;
                runs.push((old, new, len));
            }
            if covered != items.len() {
                return None;
            }
            Some(runs)
        } else if places.is_empty() {
            return None;
        } else {
            None
        };
        let mut keyed: Vec<(usize, Keyed)> = Vec::new();
        let mut seen = if runs.is_some() && places.len() > 16 {
            vec![0u32; (places.len() * 2).next_power_of_two()]
        } else {
            Vec::new()
        };
        let mut scratch = Default::default();
        for (pos, place) in places.iter().enumerate() {
            let index = place.as_number()? as usize;
            let item = items.get(index)?;
            if runs.is_none() && kept.stands(index, item).is_some() {
                continue;
            }
            if keyed.is_empty() {
                keyed.reserve(places.len() - pos);
            }
            let mut frame = Own {
                frame: Item::row(scope, Some(region), item, index),
                beyond: Default::default(),
            };
            let raw = key.run_with(&mut scratch, p, &mut frame).ok()?;
            debug_assert!(!frame.beyond.get(), "a key read beyond its item");
            let identity = if let Some(runs) = &runs {
                let identity = crate::typed(key.return_pc(), &raw).ok()?;
                if let Some(old) = kept.identity_index(&identity) {
                    let survives = if sorted && runs.len() > 8 {
                        let pos = runs.partition_point(|&(start, _, _)| start <= old);
                        pos > 0 && old < runs[pos - 1].0 + runs[pos - 1].2
                    } else {
                        runs.iter()
                            .any(|&(start, _, len)| old >= start && old < start + len)
                    };
                    if survives {
                        return None;
                    }
                }
                if seen.is_empty() {
                    if keyed.iter().any(|(_, k)| k.identity == identity) {
                        return None;
                    }
                } else {
                    // One-based positions leave zero for an empty slot. Compare the full key on collision.
                    let mask = seen.len() - 1;
                    let hash = identity.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
                        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
                    });
                    let mut slot = hash as usize & mask;
                    while seen[slot] != 0 {
                        if keyed[(seen[slot] - 1) as usize].1.identity == identity {
                            return None;
                        }
                        slot = (slot + 1) & mask;
                    }
                    seen[slot] = (keyed.len() + 1) as u32;
                }
                identity
            } else {
                kept.identity(index, &raw)?
            };
            keyed.push((
                index,
                Keyed {
                    identity,
                    bytes: raw.text_len().saturating_add(24),
                    key: raw,
                    item: item.clone(),
                    own: true,
                },
            ));
        }
        Some(Occurrences {
            len: items.len(),
            keyed,
            runs,
        })
    }
}

#[cfg(test)]
mod tests;
