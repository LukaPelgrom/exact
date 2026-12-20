//! Guest exception inspection, throw-site frame formatting, and promise unwrapping for `IbexEngine`.

use exact_js_api::{EngineConfig, RuntimeFault};
use ibex_heap::{CellHeader, CellKind, PromiseCell};
use ibex_value::Value as JsValue;
use ibex_vm::promise::{PROMISE_FULFILLED, PROMISE_PENDING, PROMISE_REJECTED};
use ibex_vm::Vm;

/// The most throw-site frames a guest error's fault names, innermost first.
const FAULT_FRAMES: usize = 16;
/// The longest frame line a fault carries, in characters.
const FAULT_FRAME_CHARS: usize = 256;

pub(crate) struct ExcFacts {
    pub(crate) msg: String,
    pub(crate) source_code: Option<String>,
    pub(crate) timed_out: bool,
    pub(crate) oom: bool,
}

impl ExcFacts {
    pub(crate) fn contained(timed_out: bool, oom: bool) -> Self {
        Self {
            msg: String::new(),
            source_code: None,
            timed_out,
            oom,
        }
    }
}

pub(crate) fn reply_fault(detail: String) -> RuntimeFault {
    let mut escaped = String::with_capacity(detail.len());
    for ch in detail.chars() {
        if ch.is_control() {
            escaped.extend(ch.escape_debug());
        } else {
            escaped.push(ch);
        }
    }
    RuntimeFault::runtime_error(escaped)
}

/// The facts that classify a guest exception: its text, optional validated application `.code`,
/// whether fuel or the deadline stopped the turn, and whether memory did (`Vm::memory_exhausted`,
/// read before and after the text). Fuel left over is never one of them.
pub(crate) fn exc_facts(vm: &mut Vm, exc: JsValue) -> ExcFacts {
    let contained = vm.budget_exhausted() || vm.memory_exhausted();
    // Read before formatting: a guest `toString` that throws records frames of its own.
    let (frames, mut source_code) = if contained {
        (Vec::new(), None)
    } else {
        let report = vm.inspect_thrown(exc);
        let code = thrown_source_code(&report);
        (resolved_frame_lines(vm, report.vm_frames), code)
    };
    let text = if contained {
        vm.format_value_inert(exc)
    } else {
        vm.format_thrown(exc)
    };
    let (timed_out, oom) = (vm.budget_exhausted(), vm.memory_exhausted());
    let mut msg = one_line(&text);
    if timed_out || oom {
        source_code = None;
    } else {
        push_frames(&mut msg, &frames);
    }
    ExcFacts {
        msg,
        source_code,
        timed_out,
        oom,
    }
}

/// Extract a bounded explicit `.code` string from an application-thrown error report.
/// Capability-denial branded objects keep `None` so host denials stay generic failures.
fn thrown_source_code(report: &ibex_vm::diagnostics::ThrownReport) -> Option<String> {
    if report.cap_denied_branded {
        return None;
    }
    report
        .code
        .as_deref()
        .and_then(exact_engine_api::valid_call_failure_code)
        .map(str::to_owned)
}

/// Format the frames the VM recorded where an exception was thrown, one `name (file:line:col)`
/// line each, innermost first, at most `FAULT_FRAMES` of at most `FAULT_FRAME_CHARS` characters
/// with control characters removed, at the authored locations the module's line table holds
/// (mapped through its source map when it was compiled with one).
pub(crate) fn resolved_frame_lines(
    vm: &Vm,
    vm_frames: Vec<ibex_vm::inspect_hooks::ResolvedFrame>,
) -> Vec<String> {
    vm_frames
        .into_iter()
        .rev()
        .take(FAULT_FRAMES)
        .map(|mut frame| {
            // A frame names its module's entry file; the function's own file is the one it
            // was authored in when the module was compiled from a graph.
            let module = vm.modules.get(frame.mod_id as usize);
            if let Some(file) = module.and_then(|m| m.view().debug_func_source_file(frame.fn_id)) {
                frame.source_file = file;
            }
            ibex_vm::diagnostics::format_resolved_frame(&frame)
                .chars()
                .filter(|ch| !ch.is_control())
                .take(FAULT_FRAME_CHARS)
                .collect()
        })
        .collect()
}

/// Appends one `\n    at <frame>` line per frame to a fault's one-line text.
pub(crate) fn push_frames(msg: &mut String, frames: &[String]) {
    for frame in frames {
        msg.push_str("\n    at ");
        msg.push_str(frame);
    }
}

/// A thrown value's text on one line: each control character and line or paragraph separator
/// is written as its escape (`\n`, `\u{2028}`), so text the guest chose can never begin a
/// line of the fault and pass for a frame.
pub(crate) fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') {
            out.extend(ch.escape_default());
        } else {
            out.push(ch);
        }
    }
    out
}

/// The fault a guest exception's facts (`exc_facts`) classify as: a timeout when the budget is
/// exhausted, else a memory fault when the heap overflowed, else the guest's error.
pub(crate) fn exc_fault(config: &EngineConfig, facts: ExcFacts) -> RuntimeFault {
    if facts.timed_out {
        RuntimeFault::TurnTimeout {
            timeout_ms: config.runaway_timeout_ms,
        }
    } else if facts.oom {
        RuntimeFault::MemoryLimitExceeded {
            limit_bytes: config.memory_limit_bytes,
        }
    } else {
        RuntimeFault::RuntimeError {
            detail: facts.msg,
            source_code: facts.source_code,
        }
    }
}

/// The value an export settled to: a fulfilled promise's result, a rejected promise's reason
/// classified as a thrown value is (`exc_facts`, `exc_fault`), or `val` itself.
pub(crate) fn unwrap_promise(
    vm: &mut Vm,
    val: JsValue,
    export: &str,
    config: &EngineConfig,
) -> Result<JsValue, RuntimeFault> {
    if let Some(p_ptr) = val.as_ptr() {
        let hdr = unsafe { *(vm.heap.ptr_to_raw(p_ptr) as *const CellHeader) };
        if hdr.kind() == Some(CellKind::Promise) {
            let (state, sv) = unsafe {
                let p = &*(vm.heap.ptr_to_raw(p_ptr) as *const PromiseCell);
                (p.header.aux(), p.result)
            };
            let inner = vm.unpack_small_value(sv);
            return match state {
                PROMISE_FULFILLED => Ok(inner),
                PROMISE_REJECTED => {
                    let facts = exc_facts(vm, inner);
                    Err(exc_fault(config, facts))
                }
                PROMISE_PENDING | _ => Err(RuntimeFault::UnsettledMicrotask {
                    detail: format!("export `{export}` returned an unsettled Promise"),
                }),
            };
        }
    }
    Ok(val)
}
