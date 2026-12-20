//! Verifies that turn-allocated `ArrayBuffer`s on a pooled `RealmTemplate` VM are released
//! immediately when the turn returns instead of remaining pinned in idle heap memory.

use exact_js_api::{CallSignature, EngineConfig, JsEngine};
use exact_js_ibex::IbexEngine;
use exact_js_ibex_compile::compile_module;
use exact_js_value::Shape;
use exact_plan::Value;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};

struct CountingAlloc;

static LIVE_BYTES: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            LIVE_BYTES.fetch_add(layout.size() as isize, Ordering::Relaxed);
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) };
        LIVE_BYTES.fetch_sub(layout.size() as isize, Ordering::Relaxed);
    }

    unsafe fn realloc(&self, p: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, layout, new_size) };
        if !q.is_null() {
            LIVE_BYTES.fetch_add(
                new_size as isize - layout.size() as isize,
                Ordering::Relaxed,
            );
        }
        q
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[test]
fn turn_allocated_array_buffers_release_immediately_on_idle() {
    let module = compile_module(
        "idle_ab.ts",
        r#"
        const templateBuf = new Uint8Array([11, 22, 33, 44]);
        const growable = new ArrayBuffer(16, { maxByteLength: 4 << 20 });
        export function grow() {
            const before = growable.byteLength;
            growable.resize(4 << 20);
            return before;
        }
        export function detached() {
            const scratch = new Uint8Array(4 << 20);
            throw new Error("detached turn allocated " + scratch.length);
        }
        export function burst(size: number, failAfter: boolean): number {
            const scratch = new Uint8Array(size);
            scratch[0] = templateBuf[0];
            scratch[size - 1] = templateBuf[3];
            if (failAfter) throw new Error("fail after big alloc");
            return scratch[0] + scratch[size - 1];
        }
        "#,
    )
    .unwrap();
    let sig = CallSignature {
        args: vec![Shape::Number, Shape::Bool],
        result: Some(Shape::Number),
    };
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();

    let burst = |engine: &mut IbexEngine, size: usize, fail| {
        engine.call_stateless(
            &module,
            "burst",
            &[Value::Number(size as f64), Value::Bool(fail)],
            Some(&sig),
        )
    };
    let check_sum =
        |bytes: &[u8]| assert_eq!(Value::from_bytes(bytes).unwrap(), Value::Number(55.));
    check_sum(&burst(&mut engine, 16, false).unwrap().value_bytes);
    let baseline = LIVE_BYTES.load(Ordering::Relaxed);
    let check_idle = |leg: &str| {
        let retained = LIVE_BYTES.load(Ordering::Relaxed) - baseline;
        assert!(
            retained < (128 << 10),
            "{leg} retained {retained} bytes after a 4 MiB allocation"
        );
    };

    check_sum(&burst(&mut engine, 4 << 20, false).unwrap().value_bytes);
    assert!(engine.last_charged_bytes() >= (4 << 20));
    check_idle("return");

    let error = burst(&mut engine, 4 << 20, true).unwrap_err();
    assert!(
        error.to_string().contains("fail after big alloc"),
        "{error}"
    );
    check_idle("throw");

    for _ in 0..2 {
        let before = engine.call_stateless(&module, "grow", &[], None).unwrap();
        assert_eq!(
            Value::from_bytes(&before.value_bytes).unwrap(),
            Value::Number(16.)
        );
        check_idle("resize");
    }
    let error = engine
        .call_with_detached_buffer(&module, "detached", None, &[1])
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("detached turn allocated 4194304"),
        "{error}"
    );
    check_idle("detached throw");

    check_sum(&burst(&mut engine, 8, false).unwrap().value_bytes);
    assert_eq!(engine.template_captures(), 1);
    assert_eq!(engine.live_vm_count(), 1);
}
