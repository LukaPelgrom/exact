use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
fn neutral(c: C) -> bool {
    matches!(c, B | S | WS | ON | FSI | LRI | RLI | PDI)
}
fn as_strong(c: C) -> C {
    if matches!(c, EN | AN) {
        R
    } else {
        c
    }
}
pub(super) async fn resolve_in_place(
    t: &mut [C],
    seq: Option<&[usize]>,
    original: &[C],
    chars: &[char],
    level: u8,
    (eos, initial): (C, C),
    work: &mut crate::work::Work,
) {
    let idx_at = |i| seq.map_or(i, |s| s[i]);
    // W1–W3 use the original strong class until the European digits resolve.
    let mut prev = initial;
    let mut strong = initial;
    for c in t.iter_mut() {
        charge!(work);
        if *c == NSM {
            *c = if isolate(prev) || prev == PDI {
                ON
            } else {
                prev
            };
        }
        prev = *c;
        match *c {
            EN if strong == AL => *c = AN,
            L | R | AL => strong = *c,
            _ => (),
        }
        if *c == AL {
            *c = R
        }
    }
    for i in 1..t.len().saturating_sub(1) {
        charge!(work);
        match (t[i - 1], t[i], t[i + 1]) {
            (EN, ES | CS, EN) => t[i] = EN,
            (AN, CS, AN) => t[i] = AN,
            _ => (),
        }
    }
    let mut i = 0;
    while i < t.len() {
        charge!(work);
        if t[i] != ET {
            i += 1;
            continue;
        }
        let start = i;
        while i < t.len() && t[i] == ET {
            charge!(work);
            i += 1
        }
        if start > 0 && t[start - 1] == EN || t.get(i) == Some(&EN) {
            t[start..i].fill(EN)
        }
    }
    let init_strong = if initial == AL { R } else { initial };
    strong = init_strong;
    for c in t.iter_mut() {
        charge!(work);
        match *c {
            ET | CS | ES => *c = ON,
            EN if strong == L => *c = L,
            L | R => strong = *c,
            _ => (),
        }
    }
    let embed = direction(level);
    // N0 visits matched pairs by opening position, including nested pairs.
    let mut stack = [(0usize, '\0'); 63];
    let mut stack_len = 0usize;
    let mut pairs = crate::work::Parts::default();
    for i in 0..t.len() {
        charge!(work);
        if t[i] != ON {
            continue;
        }
        let ch = chars[idx_at(i)];
        if let Some((partner, kind)) = char_bidi_bracket(ch) {
            match kind {
                BidiBracketType::Open => {
                    if stack_len == 63 {
                        pairs.discard(work).await;
                        pairs = Default::default();
                        break;
                    }
                    // Record the opening order now. A zero end marks an unmatched opener.
                    stack[stack_len] = (pairs.len(), canonical(partner));
                    pairs.push((i, 0));
                    stack_len += 1;
                }
                BidiBracketType::Close => {
                    let target = canonical(ch);
                    if let Some(j) = stack[..stack_len].iter().rposition(|&(_, c)| c == target) {
                        pairs.get_mut(stack[j].0).1 = i;
                        stack_len = j;
                    }
                }
            }
        }
    }
    let mut cursor = 0;
    let mut preceding = as_strong(init_strong);
    for &(open, close) in pairs.iter() {
        charge!(work);
        if close == 0 {
            continue;
        }
        for &c in &t[cursor..open] {
            charge!(work);
            if matches!(as_strong(c), R | L) {
                preceding = as_strong(c)
            }
        }
        cursor = open;
        let mut enclosed = None;
        for &c in &t[open + 1..close] {
            charge!(work);
            let c = as_strong(c);
            if c == embed {
                enclosed = Some(c);
                break;
            }
            if matches!(c, R | L) {
                enclosed = Some(c)
            }
        }
        if let Some(inner) = enclosed {
            let c = if inner == embed || preceding != inner {
                embed
            } else {
                inner
            };
            for pos in [open, close] {
                t[pos] = c;
                let mut j = pos + 1;
                while j < t.len() && original[idx_at(j)] == NSM {
                    charge!(work);
                    t[j] = c;
                    j += 1
                }
            }
        }
    }
    pairs.discard(work).await;
    i = 0;
    while i < t.len() {
        charge!(work);
        if !neutral(t[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < t.len() && neutral(t[i]) {
            charge!(work);
            i += 1
        }
        let before = start
            .checked_sub(1)
            .map_or(init_strong, |p| as_strong(t[p]));
        let after = as_strong(t.get(i).copied().unwrap_or(eos));
        t[start..i].fill(if before == after { before } else { embed });
    }
}
