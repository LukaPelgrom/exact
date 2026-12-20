//! The roster's list builders (LLP 1088 §9.1): `concat`, and `slice`,
//! `includes` and `indexOf` over a list, as JavaScript's `Array.prototype`
//! has them; `sum`, and `sortBy`'s order once its keys are known. What
//! each costs — its list steps and the extent of a list it builds — is the
//! VM's to charge (`vm.rs`, the `Call` arm), as it charges `join`'s, whose
//! text is built here too.

use alloc::{string::String, vec::Vec};
use exact_plan::Value;

/// Why `join` refused.
#[derive(Debug, PartialEq)]
pub enum JoinError {
    /// Not a list and a string, or an item that is not a string, number or bool.
    Type,
    /// The result would pass the limit.
    TooLong,
}

/// `join(items, separator)` (LLP 1017.003 D4), appended to `out`: the web's
/// `Array.prototype.join` over strings, numbers and bools, each printed as `toString`
/// prints it, in at most `limit` bytes.
pub fn join_into(
    items: &[Value],
    separator: &str,
    limit: usize,
    out: &mut String,
) -> Result<(), JoinError> {
    if items.len() >= 2 {
        let sample = match &items[0] {
            exact_plan::str_value!() => items[0].text_len(),
            Value::Number(_) => 6,
            Value::Bool(b) => 5 - usize::from(*b),
            _ => 0,
        };
        // Only the separator cost is certain. A long first item can precede empty strings.
        let separators = (items.len() - 1).saturating_mul(separator.len());
        let estimate = items.len().saturating_mul(sample).min(16 * 1024);
        out.reserve(
            separators
                .saturating_add(estimate)
                .min(limit.saturating_sub(out.len())),
        );
    }
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(separator);
        }
        match item {
            exact_plan::str_value!() => out.push_str(item.text()),
            Value::Number(n) => exact_num::push_js(*n, out),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            _ => return Err(JoinError::Type),
        }
        if out.len() > limit {
            return Err(JoinError::TooLong);
        }
    }
    Ok(())
}

/// `xs.concat(ys)`: the items of both, in order.
pub fn concat(xs: &[Value], ys: &[Value]) -> Vec<Value> {
    xs.iter().chain(ys).cloned().collect()
}

/// `xs.slice(start, end)`: the items from `start` up to `end`, each index
/// clamped as `String.prototype.slice` clamps (`strings::clamp`); an omitted
/// `end` is `Number.MAX_VALUE`, the list's end.
pub fn slice(xs: &[Value], start: f64, end: f64) -> &[Value] {
    let (from, to) = (
        crate::strings::clamp(start, xs.len()),
        crate::strings::clamp(end, xs.len()),
    );
    &xs[from..to.max(from)]
}

#[inline]
fn find_eq<const NAN_EQ: bool>(xs: &[Value], x: &Value) -> Option<usize> {
    match x {
        Value::Number(b) if b.is_nan() && !NAN_EQ => None,
        Value::Number(b) if b.is_nan() => xs
            .iter()
            .position(|item| matches!(item, Value::Number(a) if a.is_nan())),
        Value::Number(b) => xs
            .iter()
            .position(|item| matches!(item, Value::Number(a) if a == b)),
        Value::Bool(b) => xs
            .iter()
            .position(|item| matches!(item, Value::Bool(a) if a == b)),
        exact_plan::str_value!() => {
            let len = x.text_len();
            xs.iter()
                .position(|item| item.is_str() && item.text_len() == len && item == x)
        }
        _ => None,
    }
}

/// Where `xs.includes(x)` finds `x`: the first item SameValueZero equal to
/// it — strings and bools by value, numbers by `==` with NaN equal to NaN
/// (`-0` is `0`). The checker gives `includes` only strings, numbers and
/// bools.
pub fn position(xs: &[Value], x: &Value) -> Option<usize> {
    find_eq::<true>(xs, x)
}

/// Where `xs.indexOf(x)` finds `x`: the first item IsStrictlyEqual to it —
/// as [`position`], but NaN is never found (`-0` is still `0`).
pub fn index_of(xs: &[Value], x: &Value) -> Option<usize> {
    find_eq::<false>(xs, x)
}

/// How many items `xs.flat()` keeps; `None` when an item is not a list.
pub fn flat_len(xs: &[Value]) -> Option<usize> {
    xs.iter().try_fold(0usize, |n, x| match x {
        Value::List(ys) => Some(n.saturating_add(ys.len())),
        _ => None,
    })
}

/// `xs.flat()`: JavaScript's `Array.prototype.flat()` at depth 1, the lists'
/// items in order ([`flat_len`] has checked each is a list).
pub fn flat(xs: &[Value]) -> Vec<Value> {
    flat_with_cap(xs, flat_len(xs).unwrap_or(0))
}

pub(crate) fn flat_with_cap(xs: &[Value], cap: usize) -> Vec<Value> {
    let mut out = Vec::with_capacity(cap);
    for x in xs {
        if let Value::List(ys) = x {
            out.extend(ys.iter().cloned());
        }
    }
    out
}

/// `sum(xs)`: `xs.reduce((a, x) => a + x, 0)`, IEEE addition left to right
/// from +0; `None` when an item is not a number.
pub fn sum(xs: &[Value]) -> Option<f64> {
    xs.iter()
        .try_fold(0.0, |total, x| Some(total + x.as_number()?))
}

fn sort_pairs<'a, T: Copy>(
    xs: &[Value],
    keys: &'a [Value],
    get: impl Fn(&'a Value) -> Option<T>,
    order: impl Fn(T, T) -> core::cmp::Ordering,
) -> Option<Vec<Value>> {
    let mut prev = get(&keys[0])?;
    for key in &keys[1..] {
        let cur = get(key)?;
        if order(prev, cur).is_gt() {
            let mut pairs = Vec::with_capacity(keys.len());
            for (i, k) in keys.iter().enumerate() {
                pairs.push((get(k)?, i));
            }
            pairs.sort_by(|&(a, _), &(b, _)| order(a, b));
            return Some(pairs.into_iter().map(|(_, i)| xs[i].clone()).collect());
        }
        prev = cur;
    }
    Some(xs.to_vec())
}

/// @ref LLP 1116.016 §5 — `sortBy(xs, x => key, direction)` once its keys
/// are computed (`keys[i]` is item `i`'s): the items ordered by key,
/// descending when `descending`, equal keys in input order either way.
/// `None` when the lengths differ, a key is neither a number nor text, or
/// the keys mix the two.
pub fn sort_by(xs: &[Value], keys: &[Value], descending: bool) -> Option<Vec<Value>> {
    if xs.len() != keys.len() {
        return None;
    }
    let Some(first) = keys.first() else {
        return Some(Vec::new());
    };
    if first.as_number().is_some() {
        let norm = |k: &Value| {
            let n = k.as_number()?;
            Some(if n.is_nan() || n == 0.0 {
                0.0
            } else if descending {
                -n
            } else {
                n
            })
        };
        sort_pairs(xs, keys, norm, |a, b| a.total_cmp(&b))
    } else if first.is_str() {
        sort_pairs(xs, keys, Value::as_str, |a, b| {
            if descending {
                crate::strings::order(b, a)
            } else {
                crate::strings::order(a, b)
            }
        })
    } else {
        None
    }
}

#[cfg(test)]
#[path = "lists_tests.rs"]
mod tests;
