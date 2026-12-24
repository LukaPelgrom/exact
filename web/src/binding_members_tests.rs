use super::*;

#[test]
fn seeded_viewport_members_refuse_missing_or_duplicate_hook() {
    assert!(viewport_members(include_str!("binding-members.js")).is_ok());
    assert!(viewport_members("").is_err());
    assert!(viewport_members(&PRUNED_CHILD.repeat(2)).is_err());
}

#[test]
fn seeded_membership_hooks_require_one_read_and_comparison() {
    for flat in [false, true] {
        let source = include_str!("binding-members.js");
        let read = "version()";
        assert!(membership_reader(source, flat, true).is_ok());
        for anchor in [read, MEMBER_EQUAL] {
            for replacement in [String::new(), anchor.repeat(2)] {
                assert!(
                    membership_reader(&source.replace(anchor, &replacement), flat, true).is_err()
                );
            }
        }
    }
}

#[test]
fn seeded_scopes_allocate_only_for_the_first_owner_of_each_kind() {
    let compiled =
        contract::compile(include_str!("../../apps/web-fixture/tabs/app.contract")).unwrap();
    let mut plan = Plan::new(&compiled);
    let source = include_str!("route-instances.js");
    let source = crate::routes::select_template(source, "mixed-kept", false);
    let instances = crate::routes::select_template(&source, "owner-kept", false);
    let counters = r#"
let sets=0,maps=0;
class Set extends globalThis.Set { constructor(...args){ super(...args); sets++; } }
class Map extends globalThis.Map { constructor(...args){ super(...args); maps++; } }
const routeDepth=[1],read=()=>[0],bindingCache=new Map([['row',1]]);
function check(s,m) {
  if(sets!==s||maps!==m)throw Error('scope collections: '+sets+' sets, '+maps+' maps');
}
"#;
    let checks = r#"
sets=maps=0;
routeSeen=scopeNew();
check(0,0);
const empty=scopeCapture('empty',()=>0).scope;
scopeKeep('again',empty);
check(0,1);
for(let i=0;i<2;i++)scopeCapture('child'+i,()=>{
  scopeUse('b','row');
  scopeUse('b','row');
  routeLocal(0,'[[0,1]]');
  routeLocal(0,'[[0,1]]');
});
check(4,1);
const first=routeSeen;
scopeRetire(null,first);
routeSeen=scopeNew();
scopeKeep('child0',first.children.get('child0'));
scopeRetire(first,routeSeen);
if(routeLocals.size!==1||bindingCache.size!==1)throw Error('lost shared owner');
scopeRetire(routeSeen,empty);
if(routeLocals.size||bindingCache.size||scopeRefs.size||cacheRefs.size)throw Error('leaked owner');
"#;
    for fast in [false, true] {
        plan.facts.release_single_session = fast;
        let runtime = scope_runtime(&plan, &instances, Some(1)).unwrap();
        assert_eq!(runtime.contains("function addAll("), fast);
        let run = |source: &str| crate::tests::bun::run(&format!("{counters}{source}{checks}"));
        let result = run(&runtime);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let mut eager = runtime;
        eager
            .patch("scopeNew=()=>({", "scopeNew=()=>({unused:new Set(),")
            .unwrap();
        let refused = run(&eager);
        assert!(
            String::from_utf8_lossy(&refused.stderr).contains("scope collections: 1 sets, 0 maps")
        );
    }
}

#[test]
fn seeded_scope_hooks_refuse_missing_and_duplicate_anchors() {
    for rows in [SCOPE_INSTANCE_HOOKS, SCOPE_COMMIT_HOOKS] {
        let source = rows
            .iter()
            .map(|(from, _)| *from)
            .collect::<Vec<_>>()
            .join(";");
        assert!(hooks(&source, rows).is_ok());
        for (from, _) in rows {
            for to in [String::new(), from.repeat(2)] {
                assert!(hooks(&source.replace(from, &to), rows).is_err());
            }
        }
    }
    for marker in [
        "return old.value;",
        "const value=compute();",
        "{inputs,value}",
        "if(!visible)return old?.value||[];",
    ] {
        let mut missing = RUNTIME.replacen(marker, "", 1);
        assert!(scoped_runtime(&missing).is_err());
        missing.push_str(marker);
        missing.push_str(marker);
        assert!(scoped_runtime(&missing).is_err());
    }
}

#[test]
fn cold_region_turns_have_no_instance_scope() {
    let compiled = contract::compile("component App\n  view\n    text \"Hello\"\n").unwrap();
    let mut plan = Plan::new(&compiled);
    plan.facts.binding_graph.set(true);
    plan.facts.cold_region = Some(crate::plan::ColdRegion {
        prelude: String::new(),
        module_url: false,
        has_url: true,
        slots: Vec::new(),
    });
    for journal in [false, true] {
        plan.facts.cache_journal.set(journal);
        let turn = cache_turn(&plan, include_str!("region-turn.js"), true, false).unwrap();
        assert!(!turn.contains("scopeNew()"));
        assert!(!turn.contains("routeSeen"));
    }
}

#[test]
fn cache_turn_hooks_are_selected_and_each_has_one_anchor() {
    let compiled = contract::compile("component App\n  view\n    text \"Hello\"\n").unwrap();
    let plan = Plan::new(&compiled);
    for template in [include_str!("mutation.js"), include_str!("region-turn.js")] {
        plan.facts.cache_journal.set(false);
        assert!(!cache_turn(&plan, template, false, false)
            .unwrap()
            .contains("cacheUndo"));
        plan.facts.cache_journal.set(true);
        let journal = cache_turn(&plan, template, false, false).unwrap();
        assert_eq!(journal.matches("cacheUndo=[];").count(), 1);
        assert_eq!(journal.matches("cacheUndo=null;").count(), 1);
        // Synchronous focus and blur on the changing tree must queue a new turn.
        assert!(
            journal.contains("commitView();cacheUndo=null;")
                || journal.contains("patch(r,prepared);cacheUndo=null;")
        );
        for marker in ["/*cache.entry*/", "/*cache.begin*/", "/*cache.accept*/"] {
            for replacement in [String::new(), marker.repeat(2)] {
                assert!(
                    cache_turn(&plan, &template.replace(marker, &replacement), false, false)
                        .is_err()
                );
            }
        }
    }
}
