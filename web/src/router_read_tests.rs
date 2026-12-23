use crate::{component_factories::component_dom, regressions_tests::fixture};

fn source(read: &str) -> String {
    format!(
        r#"routes nav:
  home "/" render=build
  about "/about" render=build
component App:
  state shown = false
  action show:
    shown = true
  view:
    column:
      button "Show" press=show
      if shown:
        text {read}
"#
    )
}

fn alias(read: &str) -> String {
    source(read).replace("  action show:", "  derive history = nav\n  action show:")
}

fn script(source: &str, path: &str, development: bool) -> String {
    let (_temp, mut request) = fixture(source);
    request.development = development;
    let site = crate::prepare(&request).unwrap();
    let file = format!("{}index.html", path.trim_start_matches('/'));
    let html = std::str::from_utf8(&site.files[&file]).unwrap();
    component_dom::extract_scripts(html)
}

fn page(source: &str, start: &str, dev: bool) -> String {
    let setup = r#"(()=>{
const location=new URL('https://example.orgPATH');
const history={replaceState(){},pushState(_,title,url){location.href=new URL(url,location)}};
globalThis.address=location;"#;
    script(source, start, dev).replacen("(()=>{", &setup.replace("PATH", start), 1)
}

fn press(source: &str, start: &str, expected: &str, destination: &str, dev: bool) {
    component_dom::run(
        &page(source, start, dev),
        &format!(
            r#"
const assert = require('node:assert/strict');
assert.deepEqual(walk(root), ['Show']);
buttons(root)[0].onclick(ev());
assert.deepEqual(walk(root), ['Show', '{expected}']);
assert.equal(address.pathname, '{destination}');
"#
        ),
    );
}

#[test]
fn reads_top_through_a_router_alias() {
    press(&alias("top(history).name"), "/", "home", "/", false);
}

#[test]
fn reads_router_fields_through_an_action_argument_and_a_saved_value() {
    let argument = source("title")
        .replace(
            "  action show:",
            r#"  state title = ""
  action show(history: Router):"#,
        )
        .replace(
            "shown = true",
            "shown = true\n    title = `${history.tab} ${history.tabs.length} ${history.next}`",
        )
        .replace("press=show", "press=show(nav)");
    let saved = source("`${saved.tab} ${saved.tabs.length} ${saved.next}`")
        .replace("  action show:", "  state saved = nav\n  action show:");
    for app in [argument, saved] {
        press(&app, "/", "home 1 1", "/", false);
        press(
            &app.replace("  about ", "    about "),
            "/",
            "home 1 1",
            "/",
            true,
        );
    }
}

#[test]
fn reads_selected_tab() {
    press(&source("nav.tab"), "/", "home", "/", false);
}

#[test]
fn reads_tabs() {
    press(&source("nav.tabs.length.toString()"), "/", "1", "/", false);
}

#[test]
fn reads_top_after_navigation() {
    let app = source("top(nav).name").replace(
        "shown = true",
        "shown = true\n    nav = go(nav, \"/about\")",
    );
    for dev in [false, true] {
        press(&app, "/", "about", "/about", dev);
    }
}

#[test]
fn reads_tab_fields_in_a_single_stack_session() {
    let app = source("`${nav.tab} ${nav.tabs.length}`").replace("  about ", "    about ");
    for dev in [false, true] {
        press(&app, "/", "home 1", "/", dev);
    }
}

#[test]
fn a_second_document_binds_its_own_stack_and_tab() {
    let app = alias("`${top(history).name} ${history.tab} ${history.tabs.length} ${depth(nav)} ${stack(nav).length}`");
    press(&app, "/about/", "about home 1 2 2", "/about/", false);
}

#[test]
fn unused_router_reads_and_moves_do_not_change_a_local_script() {
    let baseline = source("\"visible\"");
    let dead = baseline.replace(
        "  action show:",
        r#"  derive history = nav
  derive label = top(history).name
  derive tabs = nav.tabs
  action unused:
    nav = back(nav)
  action show:"#,
    );
    assert_eq!(script(&baseline, "/", false), script(&dead, "/", false));
    for body in [
        "if false:\n      nav = go(nav, \"/about\")",
        "let unused = go(nav, \"/about\")",
    ] {
        let app = baseline.replace("shown = true", &format!("shown = true\n    {body}"));
        assert!(!script(&app, "/", false).contains("function routeMove("));
    }
}

#[test]
fn a_push_with_no_back_button_commits_the_route() {
    let app = r#"routes nav:
  home "/"
    item "/item/:id"
component App:
  action more:
    nav = push(nav, "/item/7")
  action back:
    nav = back(nav)
  view:
    column:
      button "Show" press=more
      text top(nav).name
"#;
    for app in [
        app.to_owned(),
        app.replace("component App:", "  notfound\ncomponent App:"),
    ] {
        component_dom::run(
            &page(&app, "/", false),
            r#"
const assert = require('node:assert/strict');
assert.deepEqual(walk(root), ['Show', 'home']);
buttons(root)[0].onclick(ev());
assert.deepEqual(walk(root), ['Show', 'item']);
assert.equal(address.pathname, '/item/7');
"#,
        );
    }
}

#[test]
fn selecting_route_bindings_does_not_reenter_row_pruning() {
    let app = r#"routes nav:
  home "/" render=build
  about "/about" render=build
component App:
  state size = 20
  action grow:
    size = size + 1
  view:
    column:
      button "Show" press=grow width=size
      for x in [1] key=x:
        if x == 1:
          Value(size=size)
          Value(size=size)
component Value(size: number):
  view:
    text "Ready"
"#;
    component_dom::run(
        &page(app, "/", false),
        r#"
const assert = require('node:assert/strict');
const button = buttons(root)[0];
assert.equal(button.getAttribute('style'), 'width:20px;');
button.onclick(ev());
assert.equal(button.getAttribute('style'), 'width:21px;');
assert.deepEqual(walk(root), ['Show', 'Ready', 'Ready']);
"#,
    );
}
