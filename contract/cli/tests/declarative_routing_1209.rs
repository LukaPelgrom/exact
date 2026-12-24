//! End-to-end compiler & Plan IR verification for declarative typed routing (`LLP 1209` D2).

use exact_plan::{RouteParamKind, RoutePresentation};

#[test]
fn declarative_typed_routes_compile_params_queries_redirects_guards_modals_shell_and_reset() {
    let src = r#"
enum SortOrder = Relevance | Newest

routes nav shell=AppShell:
  notes "/" NotesList:
    newNote "/notes/new" modal NewNote detents="medium,large"
    preview "/notes/preview" fullscreen PreviewNote
    inspector "/notes/inspect" modal-on-compact InspectorNote
    note "/notes/:id: uint" ?edit: bool = false & sort: SortOrder = Relevance NoteDetail:
      when signedIn else redirect login
  login "/login" ?next: string = "/" Login
  redirect "/n/:id: uint" -> note status = 301
  notfound NotFound

component App:
  state signedIn = true
  action openNote(n: number):
    nav = push(nav, path("note", n))
  action signOut:
    signedIn = false
    nav = reset(nav, "/login")
  view:
    column:
      outlet

component AppShell:
  slot
  view:
    column testId="shell":
      children

component NotesList:
  view:
    text "Notes"

component NoteDetail:
  props:
    id: number
    edit: bool
    sort: string
  state draft = ""
  view:
    column:
      text `${id}` testId="note-id"
      text `${edit}` testId="note-edit"
      text sort testId="note-sort"

component NewNote:
  view:
    text "New"

component PreviewNote:
  view:
    text "Preview"

component InspectorNote:
  view:
    text "Inspect"

component Login:
  props:
    next: string
  view:
    text next

component NotFound:
  view:
    text "404"
"#;

    let plan = contract::compile(src).expect("declarative typed routes compile cleanly");
    // Re-decode through binary codec to verify wire round-trip.
    let bytes = plan.encode();
    let decoded = exact_plan::Plan::decode(&bytes).expect("plan wire decode succeeds");

    // Presentations & detents on routes.
    let find_route = |name: &str| {
        decoded
            .routes
            .iter()
            .find(|r| decoded.str(r.name) == name)
            .unwrap()
    };
    assert_eq!(find_route("notes").presentation, RoutePresentation::Push);
    assert_eq!(find_route("newNote").presentation, RoutePresentation::Sheet);
    assert_eq!(decoded.str(find_route("newNote").detents), "medium,large");
    assert_eq!(
        find_route("preview").presentation,
        RoutePresentation::FullScreen
    );
    assert_eq!(
        find_route("inspector").presentation,
        RoutePresentation::ModalOnCompact
    );

    // Route-scoped typed path & query params.
    let id_param = decoded
        .route_params
        .iter()
        .find(|p| decoded.str(p.name) == "id")
        .expect("id path param emitted");
    assert!(!id_param.is_query);
    assert_eq!(id_param.kind, RouteParamKind::SafeUint);
    assert!(id_param.identity);

    let edit_param = decoded
        .route_params
        .iter()
        .find(|p| decoded.str(p.name) == "edit")
        .expect("edit query param emitted");
    assert!(edit_param.is_query);
    assert_eq!(edit_param.kind, RouteParamKind::Bool);
    assert_eq!(decoded.str(edit_param.default_value), "false");

    let sort_param = decoded
        .route_params
        .iter()
        .find(|p| decoded.str(p.name) == "sort")
        .expect("sort enum query param emitted");
    assert!(sort_param.is_query);
    assert_eq!(sort_param.kind, RouteParamKind::Enum);
    assert_eq!(decoded.str(sort_param.enum_values), "Relevance,Newest");

    // Static redirect rule emitted.
    assert_eq!(decoded.redirects.len(), 1);
    assert_eq!(decoded.str(decoded.redirects[0].from_pattern), "/n/:id");
    assert_eq!(decoded.redirects[0].status, 301);
    assert_eq!(decoded.str(decoded.redirects[0].param_map), "id=id");

    // Synchronous route guard emitted.
    assert_eq!(decoded.route_guards.len(), 1);
    assert_eq!(decoded.str(decoded.route_guards[0].slot_name), "signedIn");
    let guard_target = &decoded.routes[decoded.route_guards[0].redirect_to.0 as usize];
    assert_eq!(decoded.str(guard_target.name), "login");
}

#[test]
fn seeded_invalid_typed_path_arg_redirect_overlap_and_guard_target_are_refused() {
    // 1. Seeded: passing string to `:id: uint` in `path("note", ...)` is refused.
    let bad_path_arg = r#"
routes nav
  notes "/" NotesList
    note "/notes/:id: uint" NoteDetail
  notfound NotFound

component App
  action goBad
    nav = push(nav, path("note", "not-a-number"))
  view
    outlet

component NotesList
  view
    text "Notes"

component NoteDetail
  props
    id: number
  view
    text `${id}`

component NotFound
  view
    text "404"
"#;
    let err = contract::compile(bad_path_arg).unwrap_err().to_string();
    assert!(
        err.contains("number") || err.contains("uint") || err.contains("type"),
        "expected typed path arg mismatch, got: {err}"
    );

    // 2. Seeded: redirect overlapping an existing route pattern is refused (acyclic by construction).
    let overlap_redirect = r#"
routes nav
  notes "/" NotesList
    note "/notes/:id: uint" NoteDetail
  redirect "/notes/:id: uint" -> note
  notfound NotFound

component App
  view
    outlet

component NotesList
  view
    text "Notes"

component NoteDetail
  props
    id: number
  view
    text `${id}`

component NotFound
  view
    text "404"
"#;
    let err = contract::compile(overlap_redirect).unwrap_err().to_string();
    assert!(
        err.contains("redirect") || err.contains("overlap") || err.contains("shadow"),
        "expected redirect overlap error, got: {err}"
    );

    // 3. Seeded: guard targeting an undeclared route is refused.
    let bad_guard = r#"
routes nav
  notes "/" NotesList
    when signedIn else redirect nonexistent
  notfound NotFound

component App
  state signedIn = true
  view
    outlet

component NotesList
  view
    text "Notes"

component NotFound
  view
    text "404"
"#;
    let err = contract::compile(bad_guard).unwrap_err().to_string();
    assert!(
        err.contains("nonexistent") || err.contains("guard") || err.contains("route"),
        "expected undeclared guard target error, got: {err}"
    );
}

/// Only a component added by the outlet can read the motion preference
/// through Still (LLP 1223.001 D2).
#[test]
fn components_the_outlet_adds_keep_reduced_motion_rows() {
    let shell = r#"routes nav shell=Frame:
  home "/" Home"#;
    let pending = r#"routes nav pending=Calm:
  home "/" Home:
    detail "/detail" Detail:
      when canEnter else redirect login"#;
    let route_pending = r#"routes nav:
  home "/" Home:
    detail "/detail" Detail pending=Calm:
      when canEnter else redirect login"#;
    let empty = r#"routes nav:
  home "/" split Home width=240 minWidth=600 empty=Calm:
    detail "/detail" Detail"#;
    let compile = |routes: &str, view: &str| {
        let src = format!(
            r#"
type Session = {{
  signedIn: bool,
}}

source getSession() -> Session:
  url "https://notes.example/session"

{routes}
  login "/login" Login
  notfound Missing

component App:
  resource session = getSession() as shape Session else empty()
  derive canEnter = session.signedIn
  fragment screens():
    outlet
  view:
    column:
      {view}

component Frame:
  slot
  view:
    column(class=Still):
      children

component Calm:
  view:
    column(class=Still):
      text "Waiting"

component Detail:
  view:
    text "Detail"

component Login:
  view:
    text "Login"

component Home:
  view:
    text "Home"

component Missing:
  view:
    text "Missing"

style Still:
  opacity=0.5
  when env.reducedMotion:
    opacity=1
"#
        );
        contract::compile(&src).unwrap_or_else(|e| panic!("{routes}: {e}"))
    };
    for (routes, view) in [
        (shell, "screens()"),
        (pending, "outlet"),
        (route_pending, "outlet"),
        (empty, "outlet"),
    ] {
        let plan = compile(routes, view);
        assert!(
            exact_plan_analysis::viewport_reads::Reads::of(&plan).reads("prefersReducedMotion"),
            "lost reduced-motion style in {routes}"
        );
    }

    let unguarded = r#"routes nav pending=Calm:
  home "/" Home"#;
    for (routes, view) in [(unguarded, "outlet"), (shell, "Home()")] {
        let plan = compile(routes, view);
        assert!(
            !plan
                .resources
                .iter()
                .any(|r| plan.str(r.source) == "exactViewport"),
            "unused component added a viewport resource in {routes}"
        );
    }
}

#[test]
fn the_shell_empty_pane_and_both_pending_views_can_key_a_call() {
    let src = r#"type Session = {
  signedIn: bool,
}
source getSession() -> Session:
  url "https://notes.example/session"
routes nav shell=Frame pending=Waiting:
  home "/" split Home width=240 minWidth=600 empty=Blank:
    detail "/detail" Detail pending=Reading:
      when canEnter else redirect login
  login "/login" Login
component App:
  resource session = getSession() as shape Session else empty()
  derive canEnter = session.signedIn
  view:
    main:
      outlet
component Frame:
  slot
  view:
    column:
      Header() key=1
      children
component Blank:
  view:
    column:
      EmptyCard() key=2
component Waiting:
  view:
    column:
      Splash() key=3
component Reading:
  view:
    column:
      LoadCard() key=4
component Home:
  view:
    text "Home"
component Detail:
  view:
    text "Detail"
component Login:
  view:
    text "Login"
component Header:
  view:
    text "Header"
component EmptyCard:
  view:
    text "EmptyCard"
component Splash:
  view:
    text "Splash"
component LoadCard:
  view:
    text "LoadCard"
"#;
    let plan = contract::compile(src).unwrap();
    for name in ["Header", "EmptyCard", "Splash", "LoadCard"] {
        assert!(
            plan.component_defs.iter().any(|d| plan.str(d.name) == name),
            "{name}"
        );
    }
}
