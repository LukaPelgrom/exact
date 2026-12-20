use super::{publish, replace_fixture};

pub(super) fn deferred_fields(source: &str) {
    // The local field leaves with its page. The shared field survives the same link.
    let start = source.find(r#"            input type="email""#).unwrap();
    let end = source.find("            button press=submitVip").unwrap();
    let field = &source[start..end];
    let edit = "submit=submitVip";
    let submit = "submit=submitVip blur=submitVip";
    let local = replace_fixture(source, edit, submit);
    let shared = replace_fixture(field, edit, submit);
    let shared = shared
        .lines()
        .map(|line| line.strip_prefix("      ").unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    let home = r#"      if current.name == "home":"#;
    let source = replace_fixture(
        &replace_fixture(source, field, ""),
        home,
        &format!("{shared}\n{home}"),
    );
    let timed = replace_fixture(
        &source,
        "  action toggleFaq:",
        r#"  task later when vipEmail != "":
    after(300, toggleFaq)
  action toggleFaq:"#,
    );
    let window = replace_fixture(
        &timed,
        "  action submitVip:",
        r#"  action submitVip:
    openWindow("/order", reuse=true)"#,
    );
    let failure = replace_fixture(
        &source,
        r#"            if vipStatus != "":"#,
        r#"            text (match failure(vipReply) { case some(f) => f.code, case none => "none" }) testId="vip-failure"
            if vipStatus != "":"#,
    );
    for (name, app) in [
        ("blur-store", &failure),
        ("blur-store-local", &local),
        ("blur-store-timed", &timed),
        ("blur-window-store", &window),
    ] {
        super::publish_with(name, app, false, |out| {
            if name == "blur-window-store" {
                let home = std::fs::read_to_string(out.join("index.html")).unwrap();
                assert!(home.contains("verifiedRegion"));
                assert!(home.contains("function routeURL("));
                assert!(!home.contains("const loadNav="));
                return;
            }
            let mut navigation = false;
            for file in std::fs::read_dir(out.join("regions")).unwrap() {
                let body = std::fs::read_to_string(file.unwrap().path()).unwrap();
                if body.contains("function _routeCommit(") {
                    navigation = true;
                    assert!(body.contains("routeBlur.field=a"));
                    if name == "blur-store-timed" {
                        assert!(body.contains("$c.routeRevision++"));
                    } else {
                        assert!(!body.contains("routeRevision"));
                    }
                }
                assert!(!body.contains("routeBlur.arrival"));
                assert!(!body.contains("routeReceive("));
            }
            assert!(navigation);
        });
    }
}

pub(super) fn painted_leaves(source: &str) {
    let leaf = replace_fixture(
        source,
        "  state blurred = 0",
        "  state label = \"original\"\n  state title = \"initial\"\n  state blurred = 0",
    );
    let leaf = replace_fixture(
        &leaf,
        "  action pushDetail:",
        r#"  action pushDetail:
    title = "kept"
    label = "outer""#,
    );
    let leaf = replace_fixture(
        &leaf,
        "    blurred = blurred + 1",
        "    label = \"changed\"\n    blurred = blurred + 1",
    );
    let leaf = replace_fixture(
        &leaf,
        "      text top(nav).url",
        r#"      for row in [0, 1] key=row:
        column:
          text title testId=`title-${row}`
          text label testId=`label-${row}`
      text top(nav).url"#,
    );
    super::covered_publications("blur-leaf", &leaf);
}

pub(super) fn change_before_blur(source: &str) -> String {
    let edit = replace_fixture(source, "    showModal(\"notice\")\n", "");
    let edit = replace_fixture(
        &edit,
        "  state divisor = 0",
        r#"  state saved = "initial"
  action commit(value: string):
    saved = value
    showModal("notice")
  state divisor = 0"#,
    );
    let edit = replace_fixture(&edit, "storeDraft(\"redirect\")", "storeDraft(saved)");
    replace_fixture(
        &edit,
        "      input blur=redirect",
        r#"      text saved testId="saved"
      text (match failure(reply) { case some(f) => f.code, case none => "none" }) testId="failure"
      input value=saved change=commit blur=redirect"#,
    )
}

fn publish_embedded_fields() {
    let Some(dir) = std::env::var_os("EXACT_TURN_CASES").map(std::path::PathBuf::from) else {
        return;
    };
    let source = r#"routes nav:
  home "/"
  detail "/detail"
  notfound
component App:
  state saved = "initial"
  action commit(value: string):
    saved = value
  action leave:
    saved = "blurred"
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigate=follow navigationKey=`${top(nav).id}`:
      if top(nav).name == "home":
        input value=saved change=commit aria-label="Draft" testId="field"
      text saved testId="saved"
      text top(nav).url testId="route"
      link href="/detail":
        text "Detail"
"#;
    let blur = replace_fixture(source, "change=commit", "blur=leave");
    for (kind, app) in [("change", source), ("blur", &blur)] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        std::fs::write(root.join(super::MANIFEST.0), super::MANIFEST.1).unwrap();
        std::fs::write(root.join("app.contract"), app).unwrap();
        let build = exact_static_web::Build {
            app: root.into(),
            out: root.join("site"),
            development: false,
            fragment: None,
        };
        let result =
            exact_static_web::build_embed(&build, &exact_static_web::EmbedBuild::default());
        assert_eq!(result.exit_code, 0, "{kind}: {:?}", result.findings);
        let module = std::fs::read_to_string(build.out.join("index.js")).unwrap();
        assert!(!module.contains("</script"));
        std::fs::write(
            dir.join(format!("blur-embed-{kind}.html")),
            format!(
                r#"<!doctype html><input id="outside"><div id="host"></div>
<script type="module">{module}
window.mountEmbed=mount;</script>"#
            ),
        )
        .unwrap();
    }
}

pub(super) fn publish_redirects(source: &str, redirect: &str) {
    publish_embedded_fields();
    let retired = replace_fixture(
        &change_before_blur(source),
        "      input value=saved change=commit blur=redirect",
        concat!(
            "      for visit in [top(nav)] key=visit.id:\n",
            "        input value=saved change=commit blur=redirect",
        ),
    );
    super::covered_publications("blur-retired", &retired);
    let change = replace_fixture(&retired, " blur=redirect", "");
    let change = replace_fixture(&change, " blur=refuseBlur", "");
    let query = replace_fixture(
        &change,
        r#"    showModal("notice")"#,
        r#"    nav = replace(nav, "/?q=" + encodeURIComponent(value))"#,
    );
    let query = replace_fixture(
        &query,
        "      text top(nav).url",
        r#"      text searchParam(top(nav), "q") testId="query"
      text top(nav).url"#,
    );
    super::covered_publications("blur-query", &query);
    let live = replace_fixture(&query, "change=commit", "input=commit change=commit");
    super::covered_publications("blur-query-input", &live);
    for (name, app) in [
        ("blur-query-listens", &query),
        ("blur-query-input-listens", &live),
    ] {
        let listens = replace_fixture(app, "change=commit", "change=commit blur=receive");
        super::covered_publications(name, &listens);
    }
    let external = replace_fixture(
        &query,
        r#"nav = push(nav, "/detail")"#,
        r#"nav = replace(nav, "/?q=external")"#,
    );
    super::covered_publications("blur-query-external", &external);
    let change = replace_fixture(
        &change,
        "    saved = value",
        "    saved = value\n    send reply = storeDraft(value)",
    );
    super::covered_publications("blur-change-only", &change);
    let deferred = super::publish_files(
        "blur-continuation",
        include_str!("../fixtures/turn-blur-continuation.contract"),
        false,
        &[super::MANIFEST],
        exact_static_web::ColdEntries::CompareDeferred,
        |_| {},
    );
    assert!(deferred.result["regions"]["continuation"].is_string());
    let cold = replace_fixture(
        source,
        "    detail \"/detail\"",
        "    detail \"/detail\"\n    redirected \"/redirect\"",
    );
    let cold = replace_fixture(&cold, redirect, "    nav = push(nav, \"/redirect\")\n");
    // Give the redirect a view large enough for its own route module.
    let items = |indent: &str, count| {
        (0..count)
            .map(|i| format!(r#"{indent}text `Item {i} ${{blurred}}` testId="item-{i}""#))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (flat, _) = cold.split_once("      for t in nav.tabs").unwrap();
    let flat = format!(
        "{flat}      if top(nav).name == \"redirected\":\n{}\n",
        items("        ", 32)
    );
    publish("blur-coldflat-release", &flat, false);
    let items = items("              ", 9);
    let cold = replace_fixture(
        &cold,
        "            text e.name",
        &format!("            if e.name == \"redirected\":\n{items}\n            text e.name"),
    );
    publish("blur-coldview-release", &cold, false);
    let edit = change_before_blur(&cold);
    // The label includes each hook the split rewrites in generated code.
    let literal = replace_fixture(
        &edit,
        r#"aria-label="Redirect""#,
        r#"aria-label="))routeFocus(); return routeReceive(arguments); try{a?.blur()}finally{routeBlur.field=null}""#,
    );
    publish("blur-cold-edit-release", &literal, false);
    let window = replace_fixture(
        &edit,
        r#"showModal("notice")"#,
        "openWindow(value, reuse=true)",
    );
    publish("blur-window-release", &window, false);
    let warm = replace_fixture(&window, r#"nav = push(nav, "/redirect")"#, redirect.trim());
    publish("blur-window", &warm, true);
    for (name, source, action, target, dev) in [
        ("blur-window-reset", &warm, redirect.trim(), "/other", true),
        (
            "blur-window-reset-release",
            &window,
            r#"nav = push(nav, "/redirect")"#,
            "/redirect",
            false,
        ),
    ] {
        let reset = replace_fixture(
            &guarded_detail(source),
            action,
            &format!("nav = reset(nav, \"{target}\")"),
        );
        publish(name, &reset, dev);
    }
    let key = replace_fixture(&cold, "    showModal(\"notice\")\n", "");
    let scroll = replace_fixture(
        &key,
        "      text top(nav).url",
        r#"      link href="/detail" testId="link":
        text "Open"
      column height=76 overflow-y="auto" testId="shared":
        column height=610 flex-shrink=0:
          text "Scrollable"
      text top(nav).url"#,
    );
    super::covered_publications("blur-scroll", &scroll);
    let key = replace_fixture(
        &key,
        "  action pushDetail:",
        r#"  action viaKey(key: string):
    openWindow("/detail", reuse=true)
    nav = push(nav, "/detail")
  action pushDetail:"#,
    );
    let key = replace_fixture(
        &key,
        "input blur=redirect",
        "input keyup=viaKey blur=redirect",
    );
    publish("blur-key-window-release", &key, false);
    let plain = replace_fixture(&key, " blur=refuseBlur", "");
    let plain = replace_fixture(&plain, " blur=redirect", "");
    let plain = replace_fixture(
        &plain,
        "    openWindow(\"/detail\", reuse=true)\n    nav = push(nav, \"/detail\")",
        "    openWindow(\"/detail\", reuse=true)\n    nav = push(nav, \"/redirect\")",
    );
    assert!(!plain.contains("blur="));
    publish("blur-key-plain-release", &plain, false);
    publish("blur-guard-key-release", &guarded_detail(&plain), false);
    publish_link_focus(&cold);
    let follow = replace_fixture(
        source,
        "  action pushDetail:",
        r#"  action follow(url: string):
    openWindow("/other", reuse=true)
    nav = go(nav, url)
  action pushDetail:"#,
    );
    let follow = replace_fixture(
        &follow,
        "main navigationKey=",
        "main navigate=follow navigationKey=",
    );
    let follow = replace_fixture(
        &follow,
        "      text top(nav).url",
        r#"      link href="/detail" testId="link":
        text "Open"
      text top(nav).url"#,
    );
    super::covered_publications("blur-follow", &follow);
    let home = replace_fixture(&follow, "nav = go(nav, url)", r#"nav = go(nav, "/")"#);
    super::covered_publications("blur-follow-home", &home);
    let replace = replace_fixture(&follow, "nav = go(nav, url)", r#"nav = replace(nav, "/")"#);
    super::covered_publications("blur-follow-replace", &replace);
    let plain = replace_fixture(&home, " blur=redirect", "");
    let plain = replace_fixture(&plain, " blur=refuseBlur", "");
    super::covered_publications("blur-plain-home", &plain);
    let guarded = |source: &str, action: &str, target: &str| {
        let guard = guarded_detail(source);
        let guard = replace_fixture(&guard, "    showModal(\"notice\")\n", "");
        replace_fixture(
            &guard,
            action,
            &format!("    nav = reset(nav, \"{target}\")\n"),
        )
    };
    super::covered_publications("blur-guard", &guarded(source, redirect, "/other"));
    let guard = guarded(&cold, "    nav = push(nav, \"/redirect\")\n", "/redirect");
    publish("blur-guard-cold-release", &guard, false);
    let session = include_str!("../fixtures/turn-blur-guard.contract");
    publish("blur-guard-session", session, true);
    let controlled = replace_fixture(
        session,
        "  action signOut:",
        "  state draft = \"\"\n  action edit(value: string):\n    draft = value\n  action signOut:",
    );
    let sign_out = replace_fixture(
        &controlled,
        r#"  login "/login" Login"#,
        r#"    more "/more" Detail
  login "/login" Login"#,
    );
    let sign_out = replace_fixture(
        &sign_out,
        r#"nav = reset(nav, "/detail")"#,
        r#"blocked = true
    nav = reset(nav, "/login")
  action more:
    nav = push(nav, "/more")
  action previous:
    nav = back(nav)
  action signOutHere:
    blocked = true
    nav = reset(nav, "/")"#,
    );
    let sign_out = replace_fixture(
        &sign_out,
        r#"input blur=signOut aria-label="Sign out" testId="sign-out""#,
        r#"input value=draft input=edit aria-label="Draft"
      button press=more testId="more":
        text "More"
      button press=previous testId="back":
        text "Back"
      button press=signOutHere testId="reset":
        text "Return home"
      button press=signOut testId="sign-out":
        text "Sign out""#,
    );
    super::covered_publications("blur-guard-button", &sign_out);
    let external = replace_fixture(
        &sign_out,
        "  action visit:",
        r#"  action prime:
    openWindow("/detail", reuse=true)
  action visit:
    openWindow("/detail", reuse=true)"#,
    );
    let external = replace_fixture(
        &external,
        r#"button press=signOut testId="sign-out":
        text "Sign out""#,
        r#"input blur=signOut aria-label="Sign out" testId="sign-out"
      button press=prime testId="prime":
        text "Open""#,
    );
    super::covered_publications("blur-guard-window", &external);
    let saved = replace_fixture(
        &sign_out,
        "  action signOut:",
        r#"  state saved = nav
  action cancelReset:
    draft = "restored"
    blocked = false
    nav = saved
  action prepare:
    saved = reset(nav, "/login")
  action prepareVisit:
    saved = reset(nav, "/login")
    nav = push(nav, "/detail")
  action resetAndSave:
    blocked = true
    nav = reset(nav, "/login")
    saved = reset(saved, "/")
  action signOut:"#,
    );
    let saved = replace_fixture(
        &saved,
        "      button press=visit",
        r#"      input blur=cancelReset aria-label="Restore route" testId="cancel"
      input blur=edit("kept") aria-label="Keep route" testId="keep"
      text draft testId="decision"
      text top(saved).url testId="saved"
      button press=prepare testId="prepare":
        text "Prepare"
      button press=prepareVisit testId="prepare-visit":
        text "Prepare and visit"
      button press=resetAndSave testId="reset-save":
        text "Reset and save"
      button press=visit"#,
    );
    super::covered_publications("blur-guard-save", &saved);
    release_failures(&follow, &sign_out);
    let reader = replace_fixture(
        &controlled,
        r#"nav = reset(nav, "/detail")"#,
        "blocked = true",
    );
    let reader = replace_fixture(&reader, "input blur=", "input value=draft input=edit blur=");
    publish("blur-guard-reader-release", &reader, false);
    for (layout, first, indent, condition) in [
        ("flat", &flat, "      ", "top(nav)"),
        ("view", &cold, "            ", "e"),
    ] {
        let suspended = replace_fixture(
            &change_before_blur(first),
            "    nav = push(nav, \"/redirect\")\n",
            "",
        );
        let suspended = replace_fixture(
            &suspended,
            "    saved = value",
            r#"    saved = value
    divisor = value == "fresh" ? 1 : 0
    nav = push(nav, "/redirect")"#,
        );
        let suspended =
            replace_fixture(&suspended, "blurred = blurred + 1", "blurred = 1 / divisor");
        publish(&format!("blur-change-{layout}-release"), &suspended, false);
        let focus = replace_fixture(
            first,
            "focus=receive autofocus",
            "focus=pushDetail autofocus",
        );
        publish(&format!("blur-focus-{layout}-release"), &focus, false);
        let replace = replace_fixture(&focus, "focus=pushDetail", "focus=replaceDetail");
        let replace = replace_fixture(
            &replace,
            "  action receive:",
            "  action replaceDetail:\n    nav = replace(nav, \"/detail\")\n  action receive:",
        );
        publish(&format!("blur-replace-{layout}-release"), &replace, false);
        if layout == "view" {
            publish("blur-replace", &replace, true);
        }
        let two = replace_fixture(
            first,
            "    redirected \"/redirect\"",
            "    redirected \"/redirect\"\n    second \"/second\"",
        );
        let two = replace_fixture(
            &two,
            "  action refuseBlur:\n    blurred = 1 / divisor",
            r#"  mutation otherReply as shape SaveReply
  action refuseBlur:
    blurred = blurred + 10
    nav = push(nav, "/second")
    send otherReply = storeDraft("again")"#,
        );
        let two = replace_fixture(&two, "    showModal(\"notice\")\n", "");
        let two = replace_fixture(
            &two,
            "      input blur=refuseBlur",
            r#"      input blur=pick("other") aria-label="Select tab" testId="compete"
      input blur=refuseBlur"#,
        );
        let branch = format!("{indent}if {condition}.name == \"redirected\":");
        let rows = (0..32)
            .map(|i| format!("{indent}  text `Second {i} ${{blurred}}`"))
            .collect::<Vec<_>>()
            .join("\n");
        let both = format!("{indent}if {condition}.name == \"second\":\n{rows}\n{branch}");
        let two = replace_fixture(&two, &branch, &both);
        let two = replace_fixture(
            &two,
            "  action pushDetail:",
            r#"  state destination = ""
  action choose(value: string):
    destination = value
  action follow:
    nav = push(nav, destination == "next" ? "/second" : "/detail")
  action followHome:
    nav = go(nav, destination == "stay" ? "/" : "/detail")
  action repeatDetail:
    nav = replace(nav, "/detail")
  action middle:
    nav = push(nav, "/")
  action pushDetail:"#,
        );
        let two = replace_fixture(
            &two,
            "      text top(nav).url",
            r#"      input value=destination input=choose aria-label="Destination" testId="destination"
      button press=follow testId="follow":
        text "Follow"
      button press=followHome testId="follow-home":
        text "Follow home"
      button press=repeatDetail testId="same":
        text "Replace"
      button press=middle testId="middle":
        text "Middle"
      text `${top(nav).id}` testId="visit"
      text top(nav).url"#,
        );
        publish(&format!("blur-two-{layout}-release"), &two, false);
    }
}

fn publish_link_focus(source: &str) {
    let link = replace_fixture(source, "    showModal(\"notice\")", "    focus(\"next\")");
    let link = replace_fixture(
        &link,
        "      text top(nav).url",
        r#"      link href="/detail" testId="link":
        text "Open"
      input id="next" testId="next" aria-label="Continue"
      text top(nav).url"#,
    );
    let link = replace_fixture(
        &link,
        "            text e.name",
        r#"            text e.name role="heading" testId=`head-${e.name}`"#,
    );
    publish("blur-link-focus-release", &guarded_detail(&link), false);
}

fn guarded_detail(source: &str) -> String {
    let link = replace_fixture(
        source,
        "    detail \"/detail\"",
        "    detail \"/detail\":\n      when allowed else redirect login",
    );
    let link = replace_fixture(
        &link,
        "  notfound",
        "  login \"/login\" ?next: string = \"\"\n  notfound",
    );
    replace_fixture(
        &link,
        "  state divisor = 0",
        "  state allowed = true\n  state divisor = 0",
    )
}

fn release_failures(follow: &str, sign_out: &str) {
    let saved = replace_fixture(
        follow,
        "  action follow(url: string):",
        "  state saved = nav\n  action follow(url: string):\n    saved = nav",
    );
    let saved = replace_fixture(&saved, r#"nav = select(nav, "other")"#, "nav = saved");
    let saved = replace_fixture(&saved, "    showModal(\"notice\")\n", "");
    let saved = replace_fixture(
        &saved,
        "  view:\n    main",
        "  action count:\n    focused = focused + 1\n  task countLater when blurred > 0:\n    after(300, count)\n  view:\n    main",
    );
    super::covered_publications("blur-timer-same", &saved);
    let submit = replace_fixture(
        sign_out,
        "source sessionCheck() -> Auth:",
        r#"source submit(value: string) -> Auth:
  url "https://session.example/end"
  method "POST"
  body json
source sessionCheck() -> Auth:"#,
    );
    let submit = replace_fixture(
        &submit,
        "  action signOut:",
        r#"  mutation sent as shape Auth
  action pause:
    blocked = true
  task countLater when blocked:
    after(300, pause)
  action signOut:
    send sent = submit("end")"#,
    );
    let submit = replace_fixture(
        &submit,
        "      button press=visit",
        r#"      text (match failure(sent) { case some(f) => f.code, case none => "none" }) testId="failure"
      button press=pause testId="pause":
        text "Pause"
      button press=visit"#,
    );
    super::covered_publications("blur-guard-effects", &submit);
}
