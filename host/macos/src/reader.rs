//! Local documents (LLP 1253.002). The resource key is the same
//! one-based declaration number returned by Core for a live frame.
use exact_apple_tool::swift_sources;
use exact_pkg_webview::artifact_jail::{ARTIFACT_SANDBOX_CSP, IOS_WK_BLOCK_ALL_RULE_LIST_JSON};
use exact_plan::{EventKind, Plan};
use std::{fmt::Write, fs, path::Path};

pub(crate) use exact_core_link::reader::selected;
use exact_schema::NodeType;

/// One-based declaration numbers, shared by all instances of a frame.
pub(crate) fn listeners(plan: &Plan, event: EventKind) -> Vec<usize> {
    exact_core_plan::native_tables::listeners(plan, event)
        .filter(|(_, node)| node.node_type == NodeType::WebView as u8)
        .map(|(id, _)| id.0 as usize + 1)
        .collect()
}

pub(crate) fn documents(
    plan: &Plan,
    app: &Path,
    origin: bool,
) -> Result<Vec<(usize, String)>, String> {
    exact_core_link::reader::documents(plan, app, origin, "macOS", true)
}

pub(crate) fn bundle(docs: &[(usize, String)], resources: &Path) -> Result<(), String> {
    let root = resources.join("WebViews");
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    for (key, body) in docs {
        fs::write(root.join(format!("{key}.html")), body).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(crate) fn emit(selected: &crate::build::SelectedPlan, header: &mut String, swift: &mut String) {
    let messages = &selected.reader_messages;
    let scripted = !messages.is_empty();
    let loads = !selected.reader_loads.is_empty();
    let links = selected.archive_plan.reader_links;
    swift_sources!(swift; links => [include_str!("../swift/ReaderLinkGate.swift")]);
    swift_sources!(swift; selected.prewarm_reader => [
        include_str!("../swift/ReaderPreparation.swift"),
        &format!(r#"
@MainActor struct AppReaderPreparation {{
  let next = ExactWebViewPreparation(scripts: {scripted}, rules: {IOS_WK_BLOCK_ALL_RULE_LIST_JSON:?})
  func start() {{ next.start() }}
  func close() {{ next.close() }}
}}
"#)
    ] else r#"
struct AppReaderPreparation {
  @inline(__always) func start() {}
  @inline(__always) func close() {}
}
"#);
    const STUB: &str = r#"
@inline(__always) func macReaderView(_ kind: UInt32, _ old: NSView?) -> NSView? { nil }
@inline(__always) func closeMacReaders(_ host: SessionView) {}
@inline(__always) func configureMacReader(
  _ view: NSView, _ id: UInt32, _ node: ExactSceneNode, _ snapshot: Snapshot, _ host: SessionView,
  _ testId: String?
) -> Bool { false }
"#;
    if !selected.webview {
        return swift.push_str(STUB);
    }
    let (owner, result) = if selected.worker_engine {
        ("exact_worker", "int32_t")
    } else {
        ("exact_session", "bool")
    };
    crate::links::bindings! { header, swift, owner;
        true, "uint32_t", "_webview_policy", "void *, uint64_t, const ExactSceneTarget *" => "let macReaderPolicy";
    }
    writeln!(header, "{result} {owner}_webview_sizes(void *, uint64_t, const ExactSceneTarget *, uint32_t, float, float);").unwrap();
    swift.push_str(r#"
@MainActor func macReaderView(_ kind: UInt32, _ old: NSView?) -> NSView? {
  guard kind == SceneKind.webview.rawValue else { return nil }
  return old as? ExactWebViewReader ?? ExactWebViewReader(frame: .zero)
}
@MainActor func closeMacReaders(_ host: SessionView) {
  host.readerPreparation.close()
  for case let reader as ExactWebViewReader in host.views.values { reader.detach() }
}
@MainActor func configureMacReader(
  _ view: NSView, _ id: UInt32, _ node: ExactSceneNode, _ snapshot: Snapshot, _ host: SessionView,
  _ testId: String?
) -> Bool {
  guard let reader = view as? ExactWebViewReader else { return false }
  guard let session = host.session, !host.retired else { reader.detach(); return true }
  let sessionID = snapshot.header.session
  var target = ExactSceneTarget(revision: snapshot.header.revision, node: id, generation: node.generation)
  let doc = macReaderPolicy(session, sessionID, &target)
  reader.setAccessibilityIdentifier(testId ?? "")
  reader.setAccessibilityLabel(snapshot.name(id))
  guard doc != 0 else { reader.detach(); return true }
  let source = snapshot.sideText(id, .webviewsource)
"#);
    swift_sources!(swift; loads || scripted || links => [r#"  let send: @MainActor (SceneNativeEvent, [UInt32]?, String, UInt64) -> Bool = { [weak host, weak reader] kind, listeners, value, request in
    guard let host, let reader, listeners?.contains(doc) != false,
      let current = host.session, !host.retired, host.views[id] === reader,
      let shown = host.snapshot, shown.header.session == sessionID,
      shown.node(id)?.generation == target.generation,
      macReaderPolicy(current, sessionID, &target) == doc else { return true }
    let event = ExactSceneTarget(revision: shown.header.revision, node: id, generation: target.generation)
    guard postAppNativeEventWithRequest(current, event, kind.rawValue, request, value, shown) else {
      return !macCoreOffMain
    }
    host.take()
    return true
  }
"#]);
    let close = || match selected.reader_closes.as_slice() {
        [] => "true".to_owned(),
        ids => format!(r#"send(SceneNativeEvent.close, {ids:?}, "", 0)"#),
    };
    let sizes = format!("{owner}_webview_sizes(current, sessionID, &target, doc, width, height)");
    swift_sources! { swift;
        scripted => [&format!(r#"  let scripted = [UInt32]({messages:?}).contains(doc)
  let receive: (@MainActor (String?) -> Bool)?
  if scripted {{
    receive = {{ value in
      guard let value else {{ return {} }}
      return send(SceneNativeEvent.message, nil, value, 0)
    }}
  }} else {{
    receive = nil
  }}
"#, close())];
        true => [r#"  reader.present(
    session: sessionID, node: id, generation: node.generation, document: doc,
    source: source, width: node.width,
    policy: { [weak host, weak reader] in
      guard let host, !host.retired, let reader, host.views[id] === reader,
        let current = host.session else { return false }
      return macReaderPolicy(current, sessionID, &target) == doc
    },
    resized: { [weak host, weak reader] width, height in
      guard let host, !host.retired, let reader, host.views[id] === reader,
        let current = host.session else { return true }
"#];
        selected.worker_engine => [&format!("      return {sizes} >= 0\n")]
            else &format!(r#"      if {sizes} {{
        host.take()
      }}
      return true
"#);
        true => ["    },\n"];
        loads => [&format!("    loaded: {{ send(SceneNativeEvent.load, {:?}, \"\", 0) }},\n", selected.reader_loads)];
        scripted && !loads => ["    loaded: nil,\n"];
        scripted => ["    receive: receive,\n"];
        links => [&format!(r#"    makeGate: {{ policy, height in
      guard [UInt32]({:?}).contains(doc) else {{
        return ExactWebViewNavigationGate(localPolicy: policy, height: height)
      }}
      let gate = ReaderLinkGate(localPolicy: policy, height: height)
      gate.report = {{ send(SceneNativeEvent.navigate, nil, $1, $0) }}
      return gate
    }},
"#, selected.reader_navigations)];
        selected.prewarm_reader => ["    prepared: host.readerPreparation.next.take,\n"];
    }
    let csp = ARTIFACT_SANDBOX_CSP.replace("script-src 'unsafe-inline'", "script-src 'none'");
    let policy = if scripted {
        format!("scripted ? {ARTIFACT_SANDBOX_CSP:?} : {csp:?}")
    } else {
        format!("{csp:?}")
    };
    let rules = IOS_WK_BLOCK_ALL_RULE_LIST_JSON;
    writeln!(
        swift,
        "    csp: {policy}, rules: {rules:?})\n  return true\n}}"
    )
    .unwrap();
}
