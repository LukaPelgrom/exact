use super::*;

fn transaction_template(source: &str, local: bool) -> Checked<String> {
    reference_transaction(source, local, true)
}

pub(crate) fn plan_transaction(plan: &Plan) -> String {
    reference_transaction(
        include_str!("mutation.js"),
        false,
        !crate::resource::sources::read_only(plan),
    )
    .unwrap()
}

pub(crate) fn full_transaction() -> String {
    transaction_template(include_str!("mutation.js"), false).unwrap()
}

#[test]
fn seeded_omitted_style_hooks_refuse_absent_and_duplicate_anchors() {
    let runtime = include_str!("host-dev.js");
    for anchor in [STYLE_LOOKUP, STYLE_READ] {
        for replacement in [String::new(), anchor.repeat(2)] {
            let seeded = runtime.replace(anchor, &replacement);
            assert_ne!(runtime, seeded);
            let refusal = omitted_style_runtime(&seeded).unwrap_err();
            assert!(refusal.contains(&format!("{anchor:?}")), "{refusal}");
        }
    }
}

#[test]
fn seeded_member_target_hooks_refuse_absent_and_duplicate_anchors() {
    let runtime = include_str!("host-dev.js");
    for changed in [
        runtime.replace(MEMBER_TARGET, ""),
        runtime.replace(MEMBER_TARGET, &MEMBER_TARGET.repeat(2)),
    ] {
        assert!(
            crate::active::events::replace_once(&changed, MEMBER_TARGET, "member-family")
                .unwrap_err()
                .contains(MEMBER_TARGET)
        );
    }
}

#[test]
fn large_inspector_tables_preserve_inline_text_and_source_locations() {
    let site = serde_json::json!({"file":"it's\\quoted</script>\u{2028}漢.contract","line": 19});
    let sites = vec![site; 4096];
    let raw = crate::sanitize::escape_inline_script(&serde_json::to_string(&sites).unwrap());
    assert_eq!(inspector_sites("[]".into()), "[]");
    let script = inspector_sites(raw);
    assert!(script.starts_with("JSON.parse("));
    assert!(!script.contains("</script>"));
    let mut child = std::process::Command::new("bun")
        .arg("-")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    writeln!(
        child.stdin.take().unwrap(),
        "console.log(JSON.stringify({script}))"
    )
    .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<Vec<serde_json::Value>>(&output.stdout).unwrap(),
        sites
    );
}

#[test]
fn seeded_mount_admission_requires_one_template_point() {
    let compiled = contract::compile("component App\n  view\n    text \"Mount\"\n").unwrap();
    let plan = crate::plan::Plan::new(&compiled);
    let anchor = "/*resource.mount*/";
    for template in [include_str!("mutation.js"), include_str!("resource.js")] {
        for replacement in [String::new(), anchor.repeat(2)] {
            let seed = template.replacen(anchor, &replacement, 1);
            assert!(crate::resource::request_mount(&seed, &plan)
                .unwrap_err()
                .contains(anchor));
        }
    }
}

#[test]
fn seeded_checkpoint_requires_each_save_and_restore_once() {
    let source = include_str!("../tests/fixtures/covered-owned-version.contract");
    let compiled = contract::compile(source).unwrap();
    let plan = crate::plan::Plan::new(&compiled);
    let kept = crate::routes::InstanceSlots::select(&plan, true, true).unwrap();
    let slots = crate::routes::InstanceSlots::default();
    for writes in [false, true] {
        let template = request_template(include_str!("mutation.js"), writes, true);
        let wire = |source: &str| super::checkpoint(source, false, true, Some(&slots));
        let installed = wire(&template).unwrap();
        assert!(installed.contains(",instances:structuredClone(routeLocals)};"));
        assert!(installed.contains("routeLocals=saved.instances;}"));
        let retained = super::checkpoint(&template, false, false, Some(&kept)).unwrap();
        assert!(retained.contains("kept:keptBegin(),instances:structuredClone(routeLocals)};"));
        assert!(retained.contains("routeLocals=saved.instances;keptFinish(saved.kept,true);}"));
        let local = super::checkpoint(&template, true, false, Some(&kept)).unwrap();
        let local = crate::routes::select_template(&local, "delivery", false);
        assert!(local.contains("slots:read(),/*guard.save*//*hold.save*//*split-push.save*/kept:keptBegin(),instances:structuredClone(routeLocals)};"));
        let plain = super::checkpoint(&template, false, false, None).unwrap();
        assert!(!plain.contains("routeLocals"));
        for name in [
            "late-save",
            "late-restore",
            "instance-save",
            "instance-restore",
        ] {
            let anchor = format!("/*control.{name}*/");
            for replacement in [String::new(), anchor.repeat(2)] {
                let seed = template.replacen(&anchor, &replacement, 1);
                assert!(wire(&seed).unwrap_err().contains(&anchor));
            }
        }
    }
}

#[test]
fn a_deferred_publication_with_a_fetch_row_keeps_delivery_helpers() {
    let app = tempfile::tempdir().unwrap();
    let app_path = app.path().canonicalize().unwrap();
    let entry = app_path.join("app.contract");
    let source = include_str!("../tests/route-loading/app.contract").replace(
        "component App:\n",
        concat!(
            "type Answer = {\n  label: string,\n}\n",
            "source unused() -> Answer:\n  url \"https://effects.invalid/answer\"\n",
            "component App\n  resource unread = unused() when false as shape Answer else empty()\n"
        ),
    );
    std::fs::write(&entry, source).unwrap();
    std::fs::write(
        app_path.join("app.json"),
        include_str!("../tests/route-loading/app.json"),
    )
    .unwrap();
    let mut checked = contract::compile_path_mapped_with_omissions(&entry, false).unwrap();
    assert_eq!(checked.0.fetches.len(), 1);
    assert_eq!(checked.0.resources.len(), 1);
    assert!(checked.0.mutations.is_empty());
    // The source row is enough to require delivery selection, even with no consumer.
    checked.0.resources = Default::default();
    let mut plan = crate::plan::Plan::new(&checked.0);
    let incorrectly_local = local_request_rows(&plan).unwrap_err();
    assert!(
        incorrectly_local.contains("omits request delivery for unused"),
        "{incorrectly_local}"
    );
    plan.facts.development = true;
    plan.facts.covered_regions.set(true);
    check_fetch_only_turn(&plan);
    let site = crate::prepare_checked(
        &crate::Build {
            app: app_path.clone(),
            out: app_path.join("site"),
            development: false,
            fragment: None,
        },
        &mut crate::census::Census::default(),
        Some(&checked),
    )
    .unwrap_or_else(|findings| panic!("{findings:?}"));
    let regions = site
        .regions
        .expect("the scalar routes defer their templates");
    let path = regions["continuation"]
        .as_str()
        .unwrap()
        .trim_start_matches('/');
    let script = std::str::from_utf8(&site.files[path]).unwrap();
    for helper in ["routeGates", "deliver", "release", "land"] {
        assert!(
            script.contains(&format!("function {helper}(")),
            "continuation omits {helper}"
        );
    }
    assert!(!script.contains("schedule("));
}

fn check_fetch_only_turn(plan: &crate::plan::Plan) {
    let session = crate::routes::session(plan, Default::default()).unwrap();
    let gates = &session[session.find("function routeGates(){").unwrap()..];
    let gates = &gates[..gates.find("navigation.addEventListener(").unwrap()];
    let turn = route_turn(plan, plan_transaction(plan), false, false).unwrap();
    let runtime =
        crate::resource::sources::wire(plan, turn, &Default::default(), false, true).unwrap();
    let runtime = &runtime[..runtime.find("addEventListener('pagehide'").unwrap()];
    let check = r#"
let nav,commits=0;
const resources=[],read=()=>[],restore=()=>{},view=()=>{},patch=()=>{},r={};
function routeCommit(){commits++}
if(turn(()=>{})!=='Accepted')throw turn.error;
if(commits!==1)throw Error('the first turn did not commit once');
"#;
    let result = crate::tests::bun::run(&format!("{runtime}{gates}{check}"));
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn seeded_resource_delivery_keeps_replies_without_a_mutation_queue() {
    let emit = |writes| request_template(include_str!("mutation.js"), writes, true);
    let resources = emit(false);
    let mutations = emit(true);
    let direct = request_template(include_str!("mutation.js"), true, false);
    assert!(direct.contains("function send("));
    assert!(direct.contains("function land(){return verdict='Accepted';}"));
    assert!(!direct.contains("turn(m.then)"));
    for runtime in [&resources, &mutations, &direct] {
        for shared in [
            "function release(",
            "function deliver(",
            "row.value=answer.value",
        ] {
            assert!(runtime.contains(shared), "{shared}");
        }
    }
    for queued in [
        "function schedule(",
        "wake=null",
        "sample=",
        "function send(",
        "function basis(",
        "function sync(",
        "sync();gates();",
        "function scan(",
        "sequence=saved.sequence",
        "mutations:mutations.map",
        "function conclude(",
        "mutation.waiting",
        "mutation.due=sample()",
        "turn(m.then)",
    ] {
        assert!(!resources.contains(queued), "{queued}");
        assert!(mutations.contains(queued), "{queued}");
    }
}

#[test]
fn seeded_failure_handlers_need_unique_delivery_and_landing_hooks() {
    let source = request_template(include_str!("mutation.js"), true, true);
    assert!(!source.contains("recordReply("));
    for hook in [
        "if(success&&mutation.then)mutation.due=sample();",
        "result=turn(m.then);",
        "if(hidden)return verdict='Accepted';",
        "if(mutation.mode==='queue'",
        "mutation.active.length>=64",
        "head.request=requestFor(source,args);",
    ] {
        for replacement in [String::new(), hook.repeat(2)] {
            let mut seeded = source.replace(hook, &replacement);
            assert!(failure_actions(&mut seeded, true, true).is_err(), "{hook}");
        }
    }
}

#[test]
fn seeded_local_control_selection_requires_the_declared_delivery_alternatives() {
    let source = include_str!("mutation.js");
    let local = transaction_template(source, true).unwrap();
    let full = transaction_template(source, false).unwrap();
    for hook in [
        "function deliver(",
        "resources:resources.map",
        "resources.splice(0,resources.length,...saved.resources)",
        "mutations:mutations.map",
        "Object.assign(m,saved.mutations[i])",
    ] {
        assert!(!local.contains(hook), "{hook}");
        assert!(full.contains(hook), "{hook}");
    }
    for hook in ["slots:read()", "restore(saved.slots)"] {
        assert!(local.contains(hook), "{hook}");
        assert!(full.contains(hook), "{hook}");
    }
    for marker in DELIVERY_MARKERS {
        for replacement in [String::new(), marker.repeat(2)] {
            let seed = source.replacen(marker, &replacement, 1);
            assert!(transaction_template(&seed, true)
                .unwrap_err()
                .contains("delivery alternatives"));
        }
    }
}

#[test]
fn seeded_reply_recovery_requires_one_template_point() {
    let source = include_str!("mutation.js");
    let anchor = "/*reply.recovery*/";
    for reply_source in [false, true] {
        for reply_cause in [false, true] {
            let runtime = super::reply_recovery(source, reply_source, reply_cause).unwrap();
            assert_eq!(runtime.contains(",verdict=result):"), reply_source);
            assert_eq!(
                runtime.contains("reply.refused?.(turn.error)"),
                reply_source && reply_cause
            );
        }
        for replacement in [String::new(), anchor.repeat(2)] {
            let seed = source.replacen(anchor, &replacement, 1);
            assert!(super::reply_recovery(&seed, reply_source, false)
                .unwrap_err()
                .contains(anchor));
        }
    }
}

#[test]
fn seeded_host_reply_requires_one_template_point() {
    let source = include_str!("host-dev-end.js");
    let anchor = "/*reply.host*/";
    for reply_source in [false, true] {
        let runtime = super::host_reply(source, reply_source).unwrap();
        assert_eq!(runtime.contains("reply_commit_refused"), reply_source);
        for replacement in [String::new(), anchor.repeat(2)] {
            let seed = source.replacen(anchor, &replacement, 1);
            assert!(super::host_reply(&seed, reply_source)
                .unwrap_err()
                .contains(anchor));
        }
    }
}

#[test]
fn seeded_routed_turn_disallows_absent_and_duplicate_template_points() {
    let plan = contract::compile("component App\n  view\n    text \"Gate\"\n").unwrap();
    let runtime = transaction_template(include_str!("mutation.js"), false).unwrap();
    let mut plan = crate::plan::Plan::new(&plan);
    plan.facts.route_options.slide = true;
    for blur in [false, true] {
        plan.facts.route_blur.set(blur);
        assert!(route_turn(&plan, runtime.clone(), false, false).is_ok());
        for anchor in [
            "const saved=snapshot();",
            "gates();",
            "commitView();",
            "function commitView(){patch(r,prepared);}",
            "return {slots:read(),",
            "restore(saved.slots);",
        ] {
            for replacement in [String::new(), anchor.repeat(2)] {
                assert!(
                    route_turn(&plan, runtime.replace(anchor, &replacement), false, false)
                        .unwrap_err()
                        .contains(anchor)
                );
            }
        }
    }
}

#[test]
fn persisted_slots_need_one_commit_point() {
    let runtime = include_str!("mutation.js");
    let marker = "/*persist.commit*/";
    for replacement in [String::new(), marker.repeat(2)] {
        let changed = runtime.replace(marker, &replacement);
        let refusal = crate::web_persist::wire_commit(true, &changed).unwrap_err();
        assert!(refusal.contains(marker), "{refusal}");
    }
}

#[test]
fn seeded_window_turn_requires_the_draft_and_acceptance_points() {
    let compiled = contract::compile(
        "component App\n  state axis = \"density\"\n  action flip\n    setMode(axis, \"roomy\")\n  view\n    button \"Flip\" press=flip\n",
    )
    .unwrap();
    let plan = crate::plan::Plan::new(&compiled);
    let runtime = full_transaction();
    let wire = |template| crate::window_mode::turn(&plan, template, false);
    let installed = wire(runtime.clone()).unwrap();
    assert!(installed.contains("commitView();/*cache.accept*/publishMode(mode);"));
    for anchor in [
        "/*mode.begin*/",
        "/*mode.body*/",
        "/*mode.accept*/",
        "/*mode.restore*/",
        "/*mode.refuse*/",
        "/*mode.publish*/",
    ] {
        assert_eq!(runtime.matches(anchor).count(), 1);
        for replacement in [String::new(), anchor.repeat(2)] {
            let seed = runtime.replacen(anchor, &replacement, 1);
            let reason = wire(seed).unwrap_err();
            assert!(reason.contains(anchor), "{reason}");
        }
    }
}

mod admission {
    use crate::regressions_tests::{fixture, refused};

    #[test]
    fn mutation_assignments_only_conflict_with_sends_to_the_same_slot() {
        let source = r#"source save(id: string) -> string:
  url "https://requests.example/save/{id}"
  method "POST"
component App:
  state id = "draft"
  mutation first as shape string
  mutation second as shape string
  action submit:
    first = none
    send second = save(id)
  view:
    button "Submit" press=submit
"#;
        let conflict = source.replace("first = none", "second = none");
        for development in [false, true] {
            let (_app, mut request) = fixture(source);
            request.development = development;
            let result = crate::build(&request);
            assert_eq!(result.exit_code, 0, "{:?}", result.findings);

            let (_app, mut request) = fixture(&conflict);
            request.development = development;
            refused(
                &request,
                "cannot send and assign the same mutation (`second`)",
            );
        }
    }
}
