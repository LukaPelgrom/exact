use super::*;
#[test]
fn covered_token_edits_match_fresh_rows_and_refuse_stale_and_excess_work() {
    let compiled = contract::compile(
        "component App\n  state count = 0\n  view\n    column\n      text `${count}`\n",
    )
    .unwrap();
    let mut plan = Plan::new(&compiled);
    plan.facts.development = true;
    plan.facts.binding_graph.set(true);
    let view = hidden(
        &plan,
        0,
        &Scope::default(),
        ",inert:covered",
        false,
        "sample()".into(),
        &mut Default::default(),
    )
    .unwrap();
    for seed in ["", "stale", "excess", "cold-mount"] {
        let view = if seed == "cold-mount" {
            crate::events::replace_once(&view, "visible||", "visible||!regionCache.size||").unwrap()
        } else {
            view.clone()
        };
        let runtime = if seed == "excess" {
            assert_eq!(RUNTIME.matches("const value=compute();").count(), 2);
            RUNTIME.replace(
                "const value=compute();",
                "const value=(compute(),compute());",
            )
        } else {
            RUNTIME.into()
        };
        let edit = include_str!("host-edit.js");
        let edit = if seed == "stale" {
            crate::events::replace_once(
                edit,
                "node.setAttribute('style',value+node._hostStyleSuffix);",
                "",
            )
            .unwrap()
        } else {
            edit.into()
        };
        let script = format!(
            r#"{EQUALITY}{runtime}
const $work={{}},hostStyles={{0:'blue'}},hidden=false;let hostSites=[],covered=false,k='',n=0,s0=0,visits=0,writes=0;
let nodes,hostApplied=0,hostStamp=1;
const self={{}},r={{contains:node=>node.isConnected,querySelectorAll:()=>nodes}};
{edit}
function hostAdvance(){{hostApplied++;}}
function sample(){{return Array.from({{length:n}},(_,id)=>{{visits++;return {{id,text:'row '+id,attrs:{{'data-site':0,style:'!'}}}};}});}}
const view=()=>{{s0=n;return {view};}};
for(const size of [8,64])for(const phase of ['warm','cold','delayed']){{bindingCache.clear();regionCache.clear();hostStyles[0]='blue';visits=0;covered=phase!=='warm';
 n=phase==='delayed'?0:size;if(view().length!==(covered?0:n))process.exit(3);
 n=size;if(covered&&view().length)process.exit(3);covered=false;
 if(view().length!==n)process.exit(3);covered=true;
 const rows=view();nodes=rows.map(row=>{{
   const node={{isConnected:true,dataset:{{site:'0'}},style:'',getAttribute(){{return this.style}},setAttribute(_,value){{this.style=value;writes++}}}};
   hostBindStyle(node,0,row.attrs.style);return node;
 }});
 const start=performance.now(),before=visits;writes=0;hostSetTokens({{0:'red'}},[]);
 if(nodes.some(node=>node.style!=='red!'))process.exit(1);
 for(let i=0;i<8;i++)view();
 if(before!==n||visits!==before||writes!==n)process.exit(2);
 console.log(JSON.stringify({{n,phase,visits:visits-before,writes,ms:performance.now()-start}}));
 for(const node of nodes)node.isConnected=false;}}
"#
        );
        let output = std::process::Command::new("bun")
            .args(["-e", &script])
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(match seed {
                "" => 0,
                "stale" => 1,
                "excess" => 2,
                _ => 3,
            }),
            "{seed}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        eprintln!(
            "covered token acceptance {seed:?}: {}{}",
            output.status,
            String::from_utf8_lossy(&output.stdout)
        );
    }
}
#[test]
fn covered_text_read_matches_fresh_with_one_changed_walk_and_no_repeat_work() {
    let compiled = contract::compile(
        "component App\n  state count = 0\n  view\n    column\n      text `${count}`\n",
    )
    .unwrap();
    let mut plan = Plan::new(&compiled);
    plan.facts.development = true;
    plan.facts.binding_graph.set(true);
    let view = hidden(
        &plan,
        0,
        &Scope::default(),
        ",inert:covered",
        false,
        "sample()".into(),
        &mut Default::default(),
    )
    .unwrap();
    for seed in ["", "stale-read", "excess"] {
        let hook = "||(typeof hostReading!=='undefined'&&hostReading&&regionCache.has(id+'|'+key))";
        assert_eq!(view.matches(hook).count(), 1);
        let view = if seed == "stale-read" {
            view.replace(hook, "")
        } else {
            view.clone()
        };
        let runtime = if seed == "excess" {
            RUNTIME.replace(
                "const value=compute();",
                "const value=(compute(),compute());",
            )
        } else {
            RUNTIME.into()
        };
        let script = format!(
            r#"{EQUALITY}{runtime}
const $work={{}},hostStyles={{0:''}},k='';let covered=false,hostReading=false,s0=0,n=0,visits=0;
function sample(){{return Array.from({{length:n}},(_,id)=>{{visits++;return {{text:String(s0),attrs:{{'data-site':0,style:''}}}};}});}}
const view=()=>{view};
for(n of [8,64]){{bindingCache.clear();regionCache.clear();covered=false;s0=0;view();covered=true;s0=1;
 const start=performance.now(),before=visits;view();if(visits!==before)process.exit(3);
 hostReading=true;const actual=view(),changed=visits-before;
 const fresh=sample();if(JSON.stringify(actual)!==JSON.stringify(fresh))process.exit(1);
 const after=visits;for(let i=0;i<8;i++)view();hostReading=false;
 if(changed>n||visits!==after)process.exit(2);
 console.log(JSON.stringify({{n,changed,repeat:visits-after,ms:performance.now()-start}}));}}
"#
        );
        let output = std::process::Command::new("bun")
            .args(["-e", &script])
            .output()
            .unwrap();
        assert_eq!(
            output.status.success(),
            seed.is_empty(),
            "{seed}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        eprintln!(
            "covered read law {seed:?}: {} {}",
            output.status,
            String::from_utf8_lossy(&output.stdout)
        );
    }
}
#[test]
fn viewport_rollback_leaves_list_captions_intact() {
    let caption =
        "const saved=snapshot();function cacheRefuse(){turn.error=error;}return verdict;}";
    let source =
        include_str!("../tests/route-loading/search/app.contract").replace("Pick", caption);
    let (_temp, mut request) = crate::regressions_tests::fixture(&source);
    for development in [false, true] {
        request.development = development;
        let site = crate::prepare(&request).unwrap();
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        assert!(html.contains(&format!(">{caption}<")));
        let emitted = |code: &str| {
            site.files
                .values()
                .any(|bytes| std::str::from_utf8(bytes).is_ok_and(|s| s.contains(code)))
        };
        assert!(emitted(&format!(r#"text:"{caption}""#)));
        assert!(emitted("const saved=snapshot();viewportBegin();"));
        assert!(emitted("function cacheRefuse(){viewportRollback();"));
        assert!(emitted("turn.error=error;}viewportEnd();return verdict;}"));
    }
}

#[test]
fn cache_refusal_requires_one_rollback_anchor() {
    assert!(rollback("function putBack(saved){", false).is_ok());
    assert!(rollback("restore(saved);turn.error=error;", true).is_ok());
    for source in ["", "function putBack(saved){function putBack(saved){"] {
        assert!(rollback(source, false).is_err());
        assert!(rollback(source, true).is_err());
    }
}
#[test]
fn seeded_binding_hooks_require_each_anchor_once() {
    let source = crate::control_emission::row_runtime();
    let pins = "if(row.pins)pinChildren(node,row);";
    let placement = crate::control_emission::ROW_PLACEMENT;
    assert!(dom(&source, true, pins, true, placement).is_ok());
    for from in [
        "const old=new Map(Array.from(parent.children,n=>[n.dataset.k,n]));",
        "function patch(parent,rows){",
        "for(const row of rows){let node=",
        "old.delete(row.key);if(!node)",
        "node._press=row.press;",
    ] {
        for to in [String::new(), from.repeat(2)] {
            assert!(dom(&source.replace(from, &to), true, pins, true, placement).is_err());
        }
    }
}

pub(crate) const TEXT_BUTTON: &str = r#"component App:
  state name = "Apple"
  action clear:
    name = ""
  view:
    column:
      text (name.startsWith("Ap") ? "starts" : "other") testId="start"
      text (name.endsWith("le") ? "ends" : "other") testId="end"
      text (name.isEmpty() ? "empty" : name) testId="empty"
      button "Clear" press=clear testId="run"
"#;

#[test]
fn live_text_predicates_publish_with_the_runners_labels() {
    use crate::expr_tests::{build, days::BUILD_ROUTE, engine};

    let ids = ["start", "end", "empty"].map(String::from);
    for route in ["", BUILD_ROUTE] {
        let source = format!("{route}{TEXT_BUTTON}");
        let html = build(&source).unwrap_or_else(|e| panic!("{e}\n{source}"));
        let labels = engine(&source, &ids);
        assert_eq!(labels["start"], "starts");
        assert_eq!(labels["end"], "ends");
        assert_eq!(labels["empty"], "Apple");
        for id in &ids {
            assert!(html.contains(&format!(">{}<", labels[id])), "{id}: {html}");
        }
        for call in [".startsWith(", ".endsWith(", ".length===0"] {
            assert!(html.contains(call), "{call} missing for {source}");
        }
    }
}

#[test]
fn scalar_handlers_check_the_division_once_before_writing() {
    let (_dir, mut request) = crate::regressions_tests::fixture(
        r#"component App:
  state denom = 1
  derive ratio = 10 / denom
  derive label = ratio == 5 ? "five" : "other"
  action zero:
    denom = 0
  view:
    column:
      button "Zero" press=zero
      text label
"#,
    );
    request.development = false;
    let site = crate::prepare(&request).unwrap();
    let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
    assert_eq!(html.matches("10/v0").count(), 1, "{html}");
}

#[test]
fn scroll_and_view_timeline_rows_print_as_css() {
    let (_dir, mut req) = crate::regressions_tests::fixture(
        r#"keyframes grow:
  from scale=0.5
  to scale=1

component App:
  view:
    column timeline-scope="--feed":
      scroll height=100 scroll-timeline-name="--feed":
        view height=400 view-timeline="--card y 10% auto"
      view animation="grow 1s linear both" animation-timeline="--feed" animation-range="0% 50%" width=10 height=10
"#,
    );
    req.development = false;
    let site = crate::prepare(&req).unwrap();
    let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
    assert!(!html.contains("<script"), "{html}");
    for css in [
        "timeline-scope:--feed;",
        "scroll-timeline-name:--feed;",
        "view-timeline-name:--card;",
        "view-timeline-axis:y;",
        "view-timeline-inset:10% auto;",
        "animation-timeline:--feed;",
        "animation-range:normal 50%;",
    ] {
        assert!(html.contains(css), "{css}: {html}");
    }
}

#[test]
fn named_clock_timelines_cannot_be_published_as_css() {
    let (_dir, req) = crate::regressions_tests::fixture(
        r#"timeline Pending
component App:
  view:
    view animation-timeline=Pending
"#,
    );
    let result = crate::build(&req);
    assert_eq!(
        result.verdict,
        exact_op::Verdict::Findings,
        "{:?}",
        result.findings
    );
    let diagnostic = &result.findings[0];
    assert_eq!(diagnostic.id, "web.static-required");
    assert!(
        diagnostic.message.contains("-exact-clock(Pending)"),
        "{diagnostic:?}"
    );
    assert!(!req.out.exists());
}

#[test]
fn a_scroll_timeline_range_can_change_without_changing_the_animation() {
    let (_dir, mut req) = crate::regressions_tests::fixture(
        r#"keyframes grow:
  from scale=0.5
  to scale=1
component App:
  state short = true
  action toggle:
    short = !short
  view:
    scroll height=100:
      button "Toggle" press=toggle
      view height=400 animation="grow 1s linear both" animation-timeline="scroll()" animation-range=(short ? "0% 50%" : "0% 100%")
"#,
    );
    req.development = false;
    let site = crate::prepare(&req).unwrap();
    let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
    assert!(html.contains("animation-range:normal 50%;"), "{html}");
    assert!(html.contains("animation-range:normal;"), "{html}");
}

#[test]
fn a_routed_link_takes_a_live_authored_colour() {
    let app = r##"theme:
  ink="#771177"
routes nav:
  home "/"
    about "/about"
component App:
  state c = "#ff0000"
  action follow(u: string):
    nav = go(nav, u)
    c = "#0000ff"
  view:
"##;
    let root = r#"    link navigationKey=top(nav).id.toString() navigate=follow href=path("about") color=c:
      text "About"
"#;
    let nested = r#"    column color="ink" navigationKey=top(nav).id.toString() navigate=follow:
      link href=path("about") color=c:
        text "About"
      link href=path("about") color=c:
        text "About" color-scheme="dark"
"#;
    let html = crate::expr_tests::build(&format!("{app}{nested}")).unwrap();
    let (snapshot, _) = html.rsplit_once("<script>").unwrap();
    assert!(snapshot.contains("color:#ff0000ff;"), "{snapshot}");

    let view = |body: &str| {
        let compiled = contract::compile(&format!("{app}{body}")).unwrap();
        crate::resource::children(&Plan::new(&compiled), None, None, &mut Default::default())
            .unwrap()
    };
    let root = view(root);
    let nested = view(nested);
    let probe = format!(
        r#"import assert from 'node:assert/strict';
const k = '';
const links = s0 => [({root})[0], ...({nested})[0].children];
for (const colour of ['#ff0000', '#0000FF']) {{
  const rows = links(colour);
  for (const link of rows) assert(link.attrs.style.includes('color:' + colour + ';'));
  assert(rows[2].attrs.style.includes('--exact-mode-c:initial;'));
}}
assert.throws(() => links('blue'), /Expected #RRGGBB/);
"#
    );
    let output = crate::tests::bun::run(&probe);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn rows_of_a_shared_component_follow_its_parameters() {
    let compiled = contract::compile(
        r#"component App:
  state n = 0
  action add(by: number):
    n = n + by
  view:
    column:
      Card(label=`p${n}`, add=add(n)):
        Caption(value=`c${n}`)
      Card(label="x", add=add(1)):
        Caption(value="y")
component Caption(value: string):
  view:
    text value
component Card(label: string, add: action):
  slot
  view:
    column:
      text label
      button "Add" press=add
      children
"#,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    plan.facts.binding_graph.set(true);
    let mut census = Default::default();
    let view = crate::resource::children(&plan, None, None, &mut census).unwrap();
    let functions = census.view_functions.take();
    let output = crate::tests::bun::run(&format!(
        r#"import assert from 'node:assert/strict';
{EQUALITY}{RUNTIME}{functions}
const k='',turn=run=>run();
let s0=0;
const rows=()=>{view};
const leaves=row=>row.children ? row.children.flatMap(leaves) : [row];
const read=()=>rows().flatMap(leaves);
const text=rows=>rows.map(row=>row.text).join(' ');
const first=read();
assert.equal(text(first), 'p0 Add c0 x Add y');
s0=3;
const next=read();
assert.equal(text(next), 'p3 Add c3 x Add y');
assert.strictEqual(next.at(-1), first.at(-1), 'reuse the unchanged caption');
"#
    ));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
