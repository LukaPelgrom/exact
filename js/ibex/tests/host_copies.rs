//! Host memory a guest call allocates, counted by this binary's global allocator: work that
//! repeats one long VM string keeps it on the heap instead of copying it to the host per use.
//! The binary holds one test, whose legs run in turn, so nothing else allocates while it counts.

use exact_js_api::{EngineConfig, JsEngine, RuntimeFault};
use exact_js_ibex::IbexEngine;
use exact_js_ibex_compile::compile_module;
use ibex_compile::CompileOptions;
use ibex_value::Value as JsValue;
use ibex_vm::collections::map_get;
use ibex_vm::object::{array_push, get_prop_result};
use ibex_vm::{Vm, VmConfig};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(live, Ordering::Relaxed);
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

/// Host memory a call may add to what was live before it: one copy of the 3 MiB string each
/// leg repeats would pass it 12 times over.
const HOST_GROWTH_LIMIT: usize = 256 << 10;

/// Call `f`, and say what it returned and by how many bytes the host's peak live allocation
/// passed what was live before it.
fn counted<T>(leg: &str, f: impl FnOnce() -> T) -> (T, usize) {
    let start = LIVE.load(Ordering::Relaxed);
    PEAK.store(start, Ordering::Relaxed);
    let out = f();
    let grew = PEAK.load(Ordering::Relaxed) - start;
    eprintln!("{leg}: host peak grew {grew} bytes");
    (out, grew)
}

fn global(vm: &mut Vm, name: &str) -> JsValue {
    let atom = vm.roots.atoms.intern(name);
    let g = JsValue::from_object(vm.roots.intrinsics.global_obj);
    get_prop_result(vm, g, atom, None).unwrap()
}

/// 64 references to a 3 MiB string, on a 4 MiB heap: sorted; and the string itself passed to
/// `String`, directly, as what an object's `toString` returns, and to `new String`, each of
/// which is the same string, where a copy would not fit the heap.
fn repeated_string_calls(wrong: &mut Vec<String>) {
    let source = r#"
        const s = "x".repeat(3 << 20);
        const many = new Array(64).fill(s);
        export function sorted() { return many.sort().length === 64 && many[63] === s; }
        export function coerced() {
            const boxed = new String(s);
            return String(s) === s
                && String({ toString() { return s; } }) === s
                && typeof boxed === "object"
                && boxed.valueOf() === s;
        }
    "#;
    let opts = CompileOptions {
        return_module_namespace: true,
        ..Default::default()
    };
    let ibc = ibex_compile::compile_module_with_exports(source, &opts).unwrap();
    let mut vm = Vm::new(VmConfig {
        max_heap_bytes: 4 << 20,
        ..VmConfig::default()
    })
    .unwrap();
    let exports = vm.run_module(ibc).unwrap();
    let r_exports = vm.push_root(exports);
    for export in ["sorted", "coerced"] {
        let atom = vm.roots.atoms.intern(export);
        let exports = vm.root_at(r_exports);
        let f = get_prop_result(&mut vm, exports, atom, None).unwrap();
        vm.set_fuel_budget(10_000_000);
        let (res, grew) = counted(export, || vm.call_value(f, JsValue::UNDEFINED, &[]));
        if res != Ok(JsValue::TRUE) || grew > HOST_GROWTH_LIMIT {
            wrong.push(format!("{export}: {res:?}, host peak grew {grew} bytes"));
        }
    }
}

/// 64 references to a 3 MiB string, on a 4 MiB heap, passed to `print`, `console.log` and
/// `print` through `Reflect.apply`: the sink receives one line per call, each bounded at its
/// diagnostic cap (`max_heap_bytes` for `print`, 32 KiB for `console.log`), and the host's
/// peak grows by at most three caps: one argument's text, the line, and the line's buffer as
/// it doubles.
fn printed_lines(wrong: &mut Vec<String>) {
    let source = r#"
        const s = "x".repeat(3 << 20);
        const many = new Array(64).fill(s);
        export function printed() {
            print(...many);
            console.log(...many);
            Reflect.apply(print, undefined, many);
            return true;
        }
    "#;
    let opts = CompileOptions {
        return_module_namespace: true,
        ..Default::default()
    };
    let ibc = ibex_compile::compile_module_with_exports(source, &opts).unwrap();
    let cap = 4 << 20;
    let mut vm = Vm::new(VmConfig {
        max_heap_bytes: cap,
        ..VmConfig::default()
    })
    .unwrap();
    let lines = Rc::new(RefCell::new(Vec::new()));
    let seen = lines.clone();
    vm.print_sink = Some(Box::new(move |line: &str| {
        seen.borrow_mut().push(line.len())
    }));
    let exports = vm.run_module(ibc).unwrap();
    let atom = vm.roots.atoms.intern("printed");
    let f = get_prop_result(&mut vm, exports, atom, None).unwrap();
    vm.set_fuel_budget(10_000_000);
    let (res, grew) = counted("printed", || vm.call_value(f, JsValue::UNDEFINED, &[]));
    let lines = lines.borrow().clone();
    if res != Ok(JsValue::TRUE) || lines != [3 << 20, 32 << 10, 3 << 20] || grew > 3 * cap {
        wrong.push(format!(
            "printed: {res:?}, lines {lines:?}, host peak grew {grew} bytes"
        ));
    }
}

/// The carrier's `console.log`, which records at most 64 KiB of lines per call, given 64
/// references to a 3 MiB string on a 4 MiB heap: the line is recorded as truncated, as is
/// everything after it, and formatting stops at the argument that passes what is left, so
/// the call's host peak stays within eight caps, the realm and the module's string included.
fn carrier_console(wrong: &mut Vec<String>) {
    let module = compile_module(
        "console_copies.js",
        r#"
        const s = "x".repeat(3 << 20);
        const many = new Array(64).fill(s);
        export function logged() {
            console.log("before");
            console.log(...many);
            console.log("after");
            return true;
        }
        "#,
    )
    .unwrap();
    let cap = 4 << 20;
    let mut engine = IbexEngine::new(EngineConfig {
        memory_limit_bytes: cap,
        ..EngineConfig::default()
    })
    .unwrap();
    let (out, grew) = counted("carrier console", || {
        engine.call_stateless(&module, "logged", &[], None)
    });
    let lines = out.as_ref().map(|o| o.console_lines.clone());
    let expected = ["[log] before", "[console truncated]"].map(String::from);
    if lines.as_ref().ok() != Some(&expected.to_vec()) || grew > 8 * cap {
        wrong.push(format!(
            "carrier console: {lines:?}, host peak grew {grew} bytes"
        ));
    }
}

/// A restored snapshot's `URLSearchParams` records, which a snapshot can carry however they
/// were made: one whose 16 pairs each repeat a 3 MiB string twice, 96 MiB of text on a 64 MiB
/// heap, and one of 65,537 pairs. Reading either is refused with `RangeError` before any of
/// its text is copied; its size, which reads no text, is still answered.
fn restored_pair_records(wrong: &mut Vec<String>) {
    let source = r#"
        globalThis.big = "x".repeat(3 << 20);
        globalThis.repeated = new URLSearchParams();
        globalThis.long = new URLSearchParams();
        globalThis.read = function () {
            const refusal = (f) => {
                try { f(); return "none"; } catch (e) { return e.constructor.name; }
            };
            return [
                refusal(() => repeated.get("k")),
                refusal(() => long.get("k")),
                repeated.size,
                long.size,
            ].join(" ");
        };
        export {};
    "#;
    let ibc =
        ibex_compile::compile_module_with_exports(source, &CompileOptions::default()).unwrap();
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    vm.run_module(ibc).unwrap();
    let big = global(&mut vm, "big");
    let r_big = vm.push_root(big);
    let k = vm.alloc_str("k").unwrap();
    let r_k = vm.push_root(JsValue::from_string(k));
    for (name, pairs, r_text) in [("repeated", 16, r_big), ("long", 65_537, r_k)] {
        for _ in 0..2 * pairs {
            // Each push may grow the record, so it is looked up again after each.
            let params = global(&mut vm, name);
            let rec = map_get(&vm, vm.roots.host_slots, params).unwrap();
            let text = vm.root_at(r_text);
            array_push(&mut vm, rec.as_ptr().unwrap(), text).unwrap();
        }
    }
    let bytes = ibex_vm::snapshot::save_snapshot(&mut vm).unwrap();
    drop(vm);
    let mut restored = ibex_vm::snapshot::restore_snapshot(&bytes, VmConfig::default()).unwrap();
    let (read, grew) = counted("restored records", || restored.call_global("read", &[]));
    let read = read.map(|v| restored.format_value(v));
    if read.as_ref().ok().map(String::as_str) != Some("RangeError RangeError 16 65537")
        || grew > HOST_GROWTH_LIMIT
    {
        wrong.push(format!(
            "restored records: {read:?}, host peak grew {grew} bytes"
        ));
    }
}

/// An array of 8, and one of 64, references to a 3 MiB string, and arrays nested 64 deep that
/// each hold the string and the next (`[s, [s, ...]]`), on a 4 MiB heap, joined, localized and
/// as a default `sort`'s key: each join counts each element's UTF-16 units before it copies
/// any, against the units every join still open on the VM holds, so each stops at the second
/// 3 MiB, the turn ends as out of memory, and the host holds at most the heap limit's worth of
/// joined text across all of them. Through the carrier, the fault is `MemoryLimitExceeded`.
fn joined_nests(wrong: &mut Vec<String>) {
    let source = r#"
        const s = "x".repeat(3 << 20);
        let deep = [s];
        for (let i = 1; i < 64; i++) deep = [s, deep];
        const nests = { small: new Array(8).fill(s), large: new Array(64).fill(s), deep };
        export function joined(size) { return nests[size].join().length; }
        export function sorted(size) { return [nests[size], 1].sort().length; }
        export function localized(size) { return nests[size].toLocaleString().length; }
    "#;
    let opts = CompileOptions {
        return_module_namespace: true,
        ..Default::default()
    };
    let ibc = ibex_compile::compile_module_with_exports(source, &opts).unwrap();
    let cap = 4 << 20;
    for export in ["joined", "sorted", "localized"] {
        for size in ["small", "large", "deep"] {
            // A turn that ends out of memory leaves its VM spent, so each call has its own.
            let mut vm = Vm::new(VmConfig {
                max_heap_bytes: cap,
                ..VmConfig::default()
            })
            .unwrap();
            let exports = vm.run_module(ibc.clone()).unwrap();
            let atom = vm.roots.atoms.intern(export);
            let f = get_prop_result(&mut vm, exports, atom, None).unwrap();
            let arg = JsValue::from_string(vm.alloc_str(size).unwrap());
            vm.set_fuel_budget(10_000_000);
            let leg = format!("{export} {size}");
            let (res, grew) = counted(&leg, || vm.call_value(f, JsValue::UNDEFINED, &[arg]));
            if res.is_ok() || !vm.memory_exhausted() || grew > cap + HOST_GROWTH_LIMIT {
                wrong.push(format!("{leg}: {res:?}, host peak grew {grew} bytes"));
            }
        }
    }
    let module = compile_module("joined_nests.js", source).unwrap();
    for export in ["joined", "sorted", "localized"] {
        for size in ["large", "deep"] {
            let mut engine = IbexEngine::new(EngineConfig {
                memory_limit_bytes: cap,
                ..EngineConfig::default()
            })
            .unwrap();
            let arg = exact_plan::Value::str(size);
            let out = engine.call_stateless(&module, export, &[arg], None);
            if !matches!(out, Err(RuntimeFault::MemoryLimitExceeded { .. })) {
                wrong.push(format!(
                    "carrier {export} {size}: {:?}",
                    out.map(|o| o.value_bytes.len())
                ));
            }
        }
    }
}

/// A pair init whose `ownKeys` trap returns a list of 65,537 distinct names, and one of eight
/// times as many, each name made as it is read, is refused with `RangeError` before any name is
/// read or interned: the host's peak grows by less than the limit, and the call spends the same
/// fuel at both sizes.
fn proxied_keys(wrong: &mut Vec<String>) {
    let source = r#"
        globalThis.inits = [65537, 8 * 65537].map((n) => {
            const keys = new Proxy({}, {
                get(t, k) { return k === "length" ? n : "k" + String(k); },
            });
            return new Proxy({}, { ownKeys() { return keys; } });
        });
        globalThis.init = function (i) {
            try { new Headers(inits[i]); return "none"; } catch (e) { return e.constructor.name; }
        };
        export {};
    "#;
    let ibc =
        ibex_compile::compile_module_with_exports(source, &CompileOptions::default()).unwrap();
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    vm.run_module(ibc).unwrap();
    let mut spent = Vec::new();
    for i in [0, 1] {
        vm.set_fuel_budget(10_000_000);
        let before = vm.fuel_spent();
        let leg = format!("proxied keys {i}");
        let (res, grew) = counted(&leg, || vm.call_global("init", &[JsValue::from_i32(i)]));
        let res = res.map(|v| vm.format_value(v));
        spent.push(vm.fuel_spent() - before);
        if res.as_ref().ok().map(String::as_str) != Some("RangeError") || grew > HOST_GROWTH_LIMIT {
            wrong.push(format!("{leg}: {res:?}, host peak grew {grew} bytes"));
        }
    }
    eprintln!("proxied keys: fuel spent {spent:?}");
    if spent[0] != spent[1] {
        wrong.push(format!("proxied keys: fuel spent {spent:?}"));
    }
}

fn warmed_budget_leases() {
    use exact_grants::policy::{AppGrantPolicy, ModuleGraphInput, APP_PRINCIPAL};
    use exact_grants::Operation;
    use exact_js_ibex::capsec::{BudgetDebit, CapSecSession};

    let policy = AppGrantPolicy::parse_json(r#"{
        "version": 1, "app": [{"cap": "env.read", "name": "MODE"}],
        "packages": {"sdk": {"allowImporters": ["app"], "grants": [{"cap": "env.read", "name": "MODE"}]}}
    }"#).unwrap();
    let mut graph = ModuleGraphInput::default();
    graph.packages.insert("sdk".into(), "sha256-sdk".into());
    graph.edges.insert("app".into(), ["sdk".into()].into());
    let session = CapSecSession::new(policy.resolve(&graph).unwrap().into());
    let op = Operation::EnvRead {
        name: "MODE".into(),
    };
    for principal in [APP_PRINCIPAL, "sdk"] {
        let call = || {
            let lease = session
                .authorize_op(principal, &op, BudgetDebit::one_call())
                .unwrap();
            assert_eq!(session.in_flight_count(principal, "env.read"), 1);
            drop(lease);
            assert_eq!(session.in_flight_count(principal, "env.read"), 0);
        };
        call();
        let (_, grew) = counted(principal, call);
        assert_eq!(grew, 0, "a warm lease allocated for {principal}");
    }
}

#[test]
fn seeded_repeated_long_strings_are_not_copied_to_the_host() {
    let mut wrong = Vec::new();
    warmed_budget_leases();
    repeated_string_calls(&mut wrong);
    printed_lines(&mut wrong);
    carrier_console(&mut wrong);
    restored_pair_records(&mut wrong);
    joined_nests(&mut wrong);
    proxied_keys(&mut wrong);
    assert!(wrong.is_empty(), "{wrong:#?}");
}
