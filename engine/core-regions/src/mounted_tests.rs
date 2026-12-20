use super::*;

#[test]
fn repeated_bodies_share_steps_without_merging_distinct_programs() {
    use exact_plan::Opcode::{Bool, Return};
    let yes = [Bool as u8, 1, Return as u8];
    let no = [Bool as u8, 0, Return as u8];
    let mut plan = Plan::default();
    let code = plan.code.to_mut();
    let a = Code {
        offset: code.len() as u32,
        len: yes.len() as u32,
    };
    code.extend_from_slice(&yes);
    let b = Code {
        offset: code.len() as u32,
        len: no.len() as u32,
    };
    code.extend_from_slice(&no);
    let c = Code {
        offset: code.len() as u32,
        len: yes.len() as u32,
    };
    code.extend_from_slice(&yes);

    let bodies = Bodies::new(exact_core_eval::lower);
    assert_eq!(bodies.cache.borrow().by_span.len(), 0);
    let first = bodies.resolve(&plan, a).unwrap();
    let second = bodies.resolve(&plan, b).unwrap();
    let third = bodies.resolve(&plan, c).unwrap();
    assert!(!Rc::ptr_eq(&first, &second));
    assert!(Rc::ptr_eq(&first, &third));
    assert!(Rc::ptr_eq(&first, &bodies.resolve(&plan, a).unwrap()));
}

#[test]
fn bounded_body_cache_evicts_oldest_and_relowers_identically() {
    use exact_plan::Opcode::{Number, Return};
    let mut plan = Plan::default();
    let mut spans = Vec::with_capacity(BODY_CACHE_LIMIT + 32);
    for i in 0..(BODY_CACHE_LIMIT + 32) {
        let code = plan.code.to_mut();
        let offset = code.len() as u32;
        code.push(Number as u8);
        code.extend_from_slice(&(i as f64).to_le_bytes());
        code.push(Return as u8);
        spans.push(Code {
            offset,
            len: code.len() as u32 - offset,
        });
    }
    let bodies = Bodies::new(exact_core_eval::lower);
    let first = bodies.resolve(&plan, spans[0]).unwrap();
    for &span in &spans[1..] {
        let _ = bodies.resolve(&plan, span).unwrap();
    }
    assert_eq!(bodies.cache.borrow().by_span.len(), BODY_CACHE_LIMIT);
    let reloaded = bodies.resolve(&plan, spans[0]).unwrap();
    assert_eq!(first.len(), reloaded.len());
    assert_eq!(first[0].operand, reloaded[0].operand);
    assert_eq!(bodies.cache.borrow().by_span.len(), BODY_CACHE_LIMIT);
}

#[test]
fn step_budget_evicts_large_bodies_and_skips_oversized_entries() {
    use exact_plan::Opcode::{Number, Pop, Return};
    let mut plan = Plan::default();
    let mut push_body = |n: u32, pairs: usize| -> Code {
        let code = plan.code.to_mut();
        let offset = code.len() as u32;
        for _ in 0..pairs {
            code.push(Number as u8);
            code.extend_from_slice(&0.0f64.to_le_bytes());
            code.push(Pop as u8);
        }
        code.push(Number as u8);
        code.extend_from_slice(&(n as f64).to_le_bytes());
        code.push(Return as u8);
        Code {
            offset,
            len: code.len() as u32 - offset,
        }
    };
    let spans: Vec<_> = (0..120).map(|i| push_body(i, 20)).collect();
    let oversized = push_body(999, BODY_CACHE_STEP_LIMIT / 2 + 16);
    let full = push_body(1000, BODY_CACHE_STEP_LIMIT / 2 - 1);

    let bodies = Bodies::new(exact_core_eval::lower);
    for &sp in &spans {
        let steps = bodies.resolve(&plan, sp).unwrap();
        assert_eq!(steps.len(), 42);
    }
    let retained_entries = bodies.cache.borrow().by_span.len();
    let retained_steps = bodies.cache.borrow().steps;
    assert!(retained_steps <= BODY_CACHE_STEP_LIMIT);
    assert!(retained_entries < spans.len());
    assert_eq!(retained_steps, retained_entries * 42);
    assert_eq!(retained_entries, BODY_CACHE_STEP_LIMIT / 42);

    // Oversized body resolves cleanly without flushing the hot cache.
    let big = bodies.resolve(&plan, oversized).unwrap();
    assert!(big.len() > BODY_CACHE_STEP_LIMIT);
    assert_eq!(bodies.cache.borrow().by_span.len(), retained_entries);
    assert_eq!(bodies.cache.borrow().steps, retained_steps);
    bodies.resolve(&plan, full).unwrap();
    let cache = bodies.cache.borrow();
    assert_eq!(cache.steps, BODY_CACHE_STEP_LIMIT);
    assert_eq!(cache.by_span.len(), 1);
    assert!(cache.order.capacity() <= 64);
    #[cfg(not(exact_core_no_std))]
    {
        assert!(cache.by_span.capacity() <= 64);
        assert!(cache.by_hash.capacity() <= 64);
    }
}
