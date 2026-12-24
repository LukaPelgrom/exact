//! Deadlines use the runner's gate/key transition (LLP 1172.011 E10).
use crate::control_emission::{choose, optional, pick};
use crate::events::Template;
use crate::{expr::Scope, plan::Plan, resource};
use exact_plan::{Opcode, Stdlib};

const HOOKS: [&str; 4] = [
    "/*clock.sample*/()=>performance.now()",
    "/*clock.prepare*/",
    "/*clock.release*/",
    "/*clock.retire*/",
];
const START: &str = "if(document.prerendering)document.addEventListener('prerenderingchange',startClock,{once:true});else startClock();";

pub(crate) fn enabled(plan: &Plan) -> bool {
    !plan.timers.is_empty()
}

pub(crate) fn requirement(plan: &Plan, snapshot: bool) -> Option<&'static str> {
    if snapshot && enabled(plan) {
        return Some("a timer in a build-time snapshot");
    }
    plan.timers.iter().find_map(|t| {
        if t.wait != 0 {
            Some("a timer with a wait policy")
        } else if t.tolerance_ms != 0 {
            Some("a timer with wake tolerance")
        } else {
            None
        }
    })
}

pub(crate) fn reads(plan: &Plan, body: exact_plan::Code) -> bool {
    crate::active::walk(plan, vec![body])
        .iter()
        .any(|op| op.op == Opcode::Call && op.args[0] == Stdlib::PerformanceNow as u64)
}

pub(crate) fn action_sample(reads_clock: bool, frame: bool) -> &'static str {
    if reads_clock && frame {
        "const $clockAt=frameNow-$clockOrigin;"
    } else {
        pick(reads_clock, "const $clockAt=c.now()-$clockOrigin;")
    }
}

pub(crate) fn action_clock(plan: &Plan) -> bool {
    *plan.facts.action_clock.get_or_init(|| {
        if !exact_plan::bytecode::instructions(&plan.code_bytes())
            .flatten()
            .any(|op| op.op == Opcode::Call && op.args[0] == Stdlib::PerformanceNow as u64)
        {
            return false;
        }
        plan.view_handlers()
            .map(|h| h.action)
            .chain(plan.mutation_actions())
            .any(|id| reads(plan, plan.action(id).body))
    })
}

pub(crate) fn cold_origin(plan: &Plan, timers: &[usize]) -> String {
    let reads = |timer: &exact_plan::TimersRow| reads(plan, plan.action(timer.action).body);
    optional(
        plan.timers.iter().any(reads) && !timers.iter().any(|&i| reads(&plan.timers[i])),
        || {
            format!(
            "{{function startClock(){{if(r._exactClockOrigin===undefined)r._exactClockOrigin=globalThis.exactClock?.now()??performance.now();}}{START}}}"
        )
        },
    )
}

pub(crate) fn handoff(indices: &[usize]) -> String {
    let indices = serde_json::to_string(indices).unwrap();
    format!(
        "regionState.clock=(A,K,n)=>{{const from=c.now();{indices}.forEach((j,i)=>{{A[j].k=T[i].k===null?null:K[j];A[j].at=n+Math.max(0,T[i].at-from)}});}};"
    )
}

pub(crate) fn wire(
    plan: &Plan,
    runtime: String,
    writes: bool,
    handoff: bool,
    after_history: bool,
) -> Result<String, String> {
    let runtime = elapsed_runtime(plan, runtime)?;
    if !enabled(plan) {
        return Ok(runtime
            .replace("/*clock.sample*/", "")
            .replace(HOOKS[1], "")
            .replace(HOOKS[2], "")
            .replace(HOOKS[3], ""));
    }
    for &anchor in &HOOKS[usize::from(!writes)..] {
        let count = runtime.matches(anchor).count();
        if count != 1 {
            return Err(format!(
                "Timer hook {anchor} occurs {count} times; restore exactly one hook in the emitted runtime"
            ));
        }
    }
    let mut rows = Vec::new();
    let mut keys = Vec::new();
    // Keep every timer visible to dependency and command analysis. Only root
    // rows are installed here. A component factory supplies its own closures.
    let root = plan.root_timers();
    let instances = !plan.component_def_timers.is_empty();
    let mut reads_clock = plan
        .timers
        .iter()
        .skip(root)
        .any(|t| reads(plan, plan.action(t.action).body));
    let frames = plan.timers.iter().any(|t| t.frame);
    for t in plan.timers.iter().take(root) {
        let body = plan.action(t.action).body;
        let timer_clock = reads(plan, body);
        reads_clock |= timer_clock;
        let mut scope = Scope::default();
        scope.timer_clock = timer_clock;
        rows.push(format!(
            "{{d:{},{}k:null,at:Infinity,f:({})=>{{{}{}}}}}",
            if t.frame {
                "Infinity".into()
            } else {
                t.interval_ms.to_string()
            },
            if t.frame {
                "frame:true,epoch:0,"
            } else if t.once || t.change {
                ""
            } else {
                "repeat:true,"
            },
            crate::window_mode::argument(plan),
            action_sample(timer_clock, t.frame),
            crate::expr::lower(plan, body, &scope)?
        ));
        let gate = resource::expr(plan, t.gate)?;
        keys.push(if t.keyed {
            format!("({gate})?({}):null", resource::expr(plan, t.key)?)
        } else {
            format!("({gate})||null")
        });
    }
    let runtime = if writes {
        runtime.replace(HOOKS[0], "c.now")
    } else {
        runtime
    };
    let keys = format!("[{}]", keys.join(","));
    let timing = if handoff { "clockKeys()" } else { &keys };
    // Prepare from candidate state. Do not change a live timer until the turn accepts.
    let mut prepare = format!("const timing={timing};");
    let mut release = String::new();
    for i in plan.timers.indices().take(root) {
        let Some(code) = plan.delay_code(i) else {
            continue;
        };
        let previous = if reads_clock {
            format!("(prerenderTiming?prerenderTiming[{i}]:T[{i}].k)")
        } else {
            format!("T[{i}].k")
        };
        let delay = resource::expr(plan, code)?;
        // A departing field can replace the enclosing turn's timing array before release.
        let (declaration, slot) = if plan.facts.route_blur.get() {
            ("", format!("timing.d{i}"))
        } else {
            ("const ", format!("delay{i}"))
        };
        prepare.push_str(&format!(
            "{declaration}{slot}=timing[{i}]!==null&&timing[{i}]!=={previous}?clockDelay({delay}):null;"
        ));
        release.push_str(&format!("if({slot}!==null)T[{i}].d={slot};"));
    }
    let computed = !release.is_empty()
        || plan
            .timers
            .iter()
            .skip(root)
            .any(|t| t.interval_ms == 0 && !t.frame && !t.change);
    if instances {
        release.insert_str(0, "clockApply(clockStaged);clockStaged=null;");
    }
    release.push_str(choose(reads_clock, "armClock(timing);", "tick(timing);"));
    // A field can put back the same router after the browser has already moved.
    if after_history {
        prepare.insert_str(0, "const beforeRoute=routeRevision;");
        release = format!("try{{{release}}}catch(error){{if(beforeRoute===routeRevision)throw error;console.error(error);}}");
    }
    let runtime = runtime
        .replace(HOOKS[2], &release)
        .replace(HOOKS[3], retire(frames))
        .replace(HOOKS[1], &prepare);
    let mut helper = if plan.timers.iter().any(|t| !t.once && !t.change && !t.frame) {
        interval(include_str!("clock.js"))?
    } else {
        include_str!("clock.js").into()
    };
    helper.push_if(computed, include_str!("clock-delay.js"));
    if frames {
        helper.before("t.k=k;", "if(t.frame)t.epoch++;")?;
        helper.before("const t=T.reduce", "syncFrames();")?;
        let mut frame = String::from(include_str!("clock-frame.js"));
        if plan.timers.iter().skip(root).any(|t| t.frame) {
            // Instances arm and drop their frame rows, so read them from T at each frame.
            frame.patch(
                "const frameTasks = T.filter(task => task.frame);",
                "const frameTasks = {some: f => T.some(t => t.frame && f(t)), filter: f => T.filter(t => t.frame && f(t))};",
            )?;
        }
        helper.push_str(&frame);
    }
    helper.push_if(instances, include_str!("clock-instances.js"));
    let origin = optional(reads_clock, || {
        format!(
            concat!(
                "let $clockOrigin,prerenderTiming;",
                "function startClock(){{if(prerenderTiming&&(hidden||!r.isConnected))return;",
                "$clockOrigin=r._exactClockOrigin??=c.now();",
                "if(prerenderTiming)tick(prerenderTiming);prerenderTiming=undefined;}}",
                "function armClock(timing){{if(document.prerendering)prerenderTiming=timing;else tick(timing);}}",
                "{}",
            ),
            START
        )
    });
    let bridge = optional(handoff, || format!("const clockKeys=()=>{keys};"));
    Ok(format!(
        "const T=[{}];{helper}{origin}{bridge}{runtime}",
        rows.join(",")
    ))
}

fn elapsed_runtime(plan: &Plan, mut runtime: String) -> Result<String, String> {
    let action = action_clock(plan);
    const ENTRY: &str = "/*clock.entry*/";
    if action {
        runtime.patch(ENTRY, "$turnElapsed=undefined;")?;
        runtime.push_str(
            "let $turnElapsed;function actionElapsed(){return $turnElapsed??=sessionElapsed();}\n",
        );
    } else {
        runtime = runtime.replace(ENTRY, "");
        if !crate::wall_time::reads(plan).contains("epochAtZero") {
            return Ok(runtime);
        }
    }
    let clock = if plan.facts.development {
        "globalThis.exactClock?.now()??(globalThis.exactSessionCold?0:performance.now())"
    } else {
        "globalThis.exactClock?.now()??performance.now()"
    };
    runtime.push_str(&format!("function sessionElapsed(){{const now={clock};return document.prerendering?0:now-(r._exactClockOrigin??=now);}}if(document.prerendering)document.addEventListener('prerenderingchange',sessionElapsed,{{once:true}});else sessionElapsed();\n"));
    Ok(runtime)
}

pub(crate) fn retire(frames: bool) -> &'static str {
    choose(frames, "c.clear(h);retireFrames();", "c.clear(h);")
}

fn interval(source: &str) -> Result<String, String> {
    crate::active::events::replace_once(
        source,
        "t.at=Infinity;turn(t.f);",
        "const at=t.at,key=t.k;t.at=t.repeat?at+t.d:Infinity;turn(t.f);if(t.repeat&&t.k===key&&t.at===at+t.d&&!globalThis.exactClock)t.at=at+(Math.floor((c.now()-at)/t.d)+1)*t.d;",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seeded_interval_hook_refuses_missing_and_duplicate_firing() {
        let source = include_str!("clock.js");
        let anchor = "t.at=Infinity;turn(t.f);";
        assert!(interval(source).is_ok());
        for replacement in [String::new(), anchor.repeat(2)] {
            assert!(interval(&source.replace(anchor, &replacement)).is_err());
        }
    }
    #[test]
    fn seeded_clock_hooks_refuse_missing_and_duplicate_anchors() {
        let plan = contract::compile_path(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .ancestors()
                .find(|p| p.join("apps/web-fixture/clock/app.contract").is_file())
                .expect("the repository's clock fixture")
                .join("apps/web-fixture/clock/app.contract")
                .as_path(),
        )
        .unwrap();
        let plan = crate::plan::Plan::new(&plan);
        let runtime = include_str!("mutation.js");
        assert!(wire(&plan, runtime.into(), true, false, false).is_ok());
        for &anchor in if plan.facts.cold_region.is_some() {
            &HOOKS[1..]
        } else {
            &HOOKS[..]
        } {
            for changed in [
                runtime.replace(anchor, ""),
                runtime.replace(anchor, &anchor.repeat(2)),
            ] {
                let error = wire(&plan, changed, true, false, false).unwrap_err();
                assert!(error.contains(anchor), "{error}");
                assert!(error.contains("exactly one"), "{error}");
            }
        }
    }
}
