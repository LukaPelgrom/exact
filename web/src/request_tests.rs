use super::*;
use std::{io::Cursor, sync::Mutex, time::Duration};

const FIXTURE: &str = include_str!("../tests/route-requests/app.contract");
const MANIFEST: &str = include_str!("../tests/route-requests/app.json");
const DETAIL: &str = "/items/7?q=blue";
const SESSION: &str = "https://requests.example/api/secret";
const ITEM: &str = "https://requests.example/api/item/7";
const EXTRA: &str = "https://requests.example/api/extra/7?q=blue";

fn app(source: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.contract"), source).unwrap();
    std::fs::write(dir.path().join("app.json"), MANIFEST).unwrap();
    dir
}

fn edit(from: &str, to: &str) -> String {
    assert_eq!(FIXTURE.matches(from).count(), 1, "{from}");
    FIXTURE.replacen(from, to, 1)
}

const LIMITS: Limits = Limits {
    requests: 2,
    waves: 2,
    reply_bytes: 4096,
    total_bytes: 8192,
    fetch_timeout: Duration::from_secs(10),
    render_timeout: Duration::from_secs(30),
};

type Response = io::Result<Upstream<Cursor<Vec<u8>>>>;

fn response(status: u16, body: &[u8]) -> Response {
    Ok(Upstream {
        status,
        headers: vec![],
        body: Cursor::new(body.to_vec()),
    })
}

fn ok(value: &str) -> Response {
    response(
        200,
        serde_json::json!({"value":value}).to_string().as_bytes(),
    )
}

fn server(source: &str) -> Server {
    let dir = app(source);
    prepare(dir.path()).unwrap_or_else(|errors| panic!("{errors:?}"))
}

fn serve(
    server: &Server,
    url: &str,
    limits: Limits,
    reply: impl Fn(&str) -> Response + Sync,
) -> (Answer, Vec<String>) {
    let asked = Mutex::new(Vec::new());
    let answer = render_compiled(server, url, limits, |get| {
        asked.lock().unwrap().push(get.url.to_owned());
        reply(get.url)
    })
    .expect("request dispatch");
    let headers: BTreeMap<_, _> = answer.headers().collect();
    assert_eq!(headers["Cache-Control"], "no-store");
    assert_eq!(headers.get("Location").copied(), answer.location.as_deref());
    let mut asked = asked.into_inner().unwrap();
    asked.sort();
    (answer, asked)
}

fn answers(url: &str) -> Response {
    match url {
        ITEM => ok("first-answer"),
        EXTRA => ok("second-answer"),
        _ => panic!("unexpected request {url}"),
    }
}

fn never(get: Get<'_>) -> Response {
    panic!("unexpected request {}", get.url)
}

// Only the fixture's plain text between body tags counts toward this comparison.
fn body_text(html: &str) -> String {
    html.split_once("<body")
        .unwrap()
        .1
        .split('<')
        .filter_map(|tag| tag.split_once('>'))
        .flat_map(|(_, text)| text.split_whitespace())
        .collect::<Vec<_>>()
        .join(" ")
}

fn document(answer: Answer) -> (u16, String) {
    assert!(answer.refusal.is_none(), "{answer:?}");
    assert!(
        !answer.html.contains("<script"),
        "activation would repeat the GETs"
    );
    (answer.status, body_text(&answer.html))
}

#[test]
fn compiled_route_reuses_the_publication_but_never_a_previous_answer() {
    fn shareable<T: Send + Sync>() {}
    shareable::<Server>();
    let server = server(FIXTURE);
    let limits = Limits { waves: 1, ..LIMITS };
    for value in ["initial", "updated"] {
        let (answer, asked) = serve(&server, DETAIL, limits, |url| match url {
            ITEM => ok(value),
            _ => answers(url),
        });
        assert_eq!(
            document(answer),
            (200, format!("7 {value} second-answer List"))
        );
        assert_eq!(asked, [EXTRA, ITEM]);
    }
}

#[test]
fn settlement_drains_work_released_by_the_first_reply() {
    let source = edit(
        "extra(id, query) when detail",
        "extra(id, query) when detail && first.value == \"first-answer\"",
    );
    let server = server(&source);
    let (answer, asked) = serve(&server, DETAIL, LIMITS, answers);
    assert_eq!(document(answer).1, "7 first-answer second-answer List");
    assert_eq!(asked, [EXTRA, ITEM]);
    let (answer, asked) = serve(&server, DETAIL, Limits { waves: 1, ..LIMITS }, answers);
    assert_eq!(asked, [ITEM]);
    assert!(answer.refusal.unwrap().contains("wave"));
}

#[test]
fn cancelled_reply_in_the_same_wave_does_not_abort_the_page() {
    let source = edit(
        "extra(id, query) when detail",
        "extra(id, query) when detail && first.value != \"first-answer\"",
    );
    let (answer, asked) = serve(
        &server(&source),
        DETAIL,
        Limits { waves: 1, ..LIMITS },
        answers,
    );
    assert_eq!(asked, [EXTRA, ITEM]);
    assert_eq!(document(answer), (200, "7 first-answer List".into()));
}

#[test]
fn web_entry_filters_unrelated_parameters_and_refuses_duplicate_values() {
    let server = server(FIXTURE);
    let (answer, asked) = serve(&server, "/items/%37?other=ignore&q=bl%75e", LIMITS, answers);
    assert_eq!(answer.status, 200, "{answer:?}");
    assert_eq!(asked, [EXTRA, ITEM]);
    for url in [
        "/items/7?q=blue&q=green",
        "/items/7?q=%zz",
        "/items/%xx",
        "/items/7\r\n",
    ] {
        assert_eq!(
            render_compiled(&server, url, LIMITS, never).unwrap().status,
            400,
            "{url}"
        );
    }
    assert!(render_compiled(&server, "/", LIMITS, never).is_none());
}

#[test]
fn refused_delivery_is_a_server_error() {
    let server = server(FIXTURE);
    let mut engine = server
        .request
        .as_ref()
        .unwrap()
        .engine(snapshot::host())
        .unwrap();
    engine.open(DETAIL).unwrap();
    engine
        .test_identifiers(None, |_, _, name| panic!("mounted {name}"))
        .unwrap();
    let work = engine.take_work();
    assert!(server.request.as_ref().unwrap().project(&engine).is_err());
    let error = deliver(&mut engine, &work[0], Reply::Called(Ok(vec![]))).unwrap_err();
    assert_eq!(error.status, 500);
    assert!(error.refusal.unwrap().contains("ReplyRefused"));
}

#[test]
fn failed_answer_shows_its_fallback_beside_the_other_answer() {
    let source = edit(
        "text first.value testId=\"first\"",
        "text failed(first) ? \"Unavailable\" : first.value testId=\"first\"",
    );
    let handled = server(&source);
    let unhandled = server(FIXTURE);
    for failure in [0, 503, 404, 200, 302] {
        let fetch = |url: &str| match url {
            ITEM if failure == 0 => Err(io::Error::other("offline")),
            ITEM => response(failure, b"not JSON"),
            _ => answers(url),
        };
        let (answer, asked) = serve(&handled, DETAIL, LIMITS, fetch);
        assert_eq!(asked, [EXTRA, ITEM]);
        assert_eq!(
            document(answer),
            (200, "7 Unavailable second-answer List".into())
        );
        let (answer, _) = serve(&unhandled, DETAIL, LIMITS, fetch);
        assert_eq!(answer.status, 502, "{answer:?}");
    }
}

#[test]
fn authored_head_status_is_the_page_status() {
    let source = edit(
        "        if detail:\n",
        "        if detail:\n          head status=503\n",
    );
    let (answer, _) = serve(&server(&source), DETAIL, LIMITS, answers);
    assert_eq!(document(answer).0, 503);
}

#[test]
fn a_miss_with_an_ungated_root_read_never_fetches() {
    let source = edit("when false as shape", "as shape");
    let url = "/no/such/page";
    let missing = render_compiled(&server(&source), url, LIMITS, never).unwrap();
    assert_eq!(missing.status, 404);
    assert!(missing.html.is_empty());
    let source = source.replace("type Reply", "  notfound render=build\n\ntype Reply")
        .replace("          text privateAnswer.value", "          if route.name == \"notfound\":\n            head status=503\n            text \"Missing\"\n          text privateAnswer.value");
    let (answer, asked) = serve(&server(&source), url, LIMITS, answers);
    assert!(asked.is_empty(), "{asked:?}");
    assert_eq!(answer.status, 404);
    assert!(answer.html.contains(">Missing<"), "{answer:?}");
}

#[test]
fn guard_redirects_before_any_request() {
    let source = edit(
        "    detail \"/items/:id\" render=request\n",
        "    detail \"/items/:id\" render=request:\n      when signedIn else redirect list\n",
    )
    .replace(
        "  state count = 0\n",
        "  state count = 0\n  state signedIn = false\n",
    );
    let (answer, asked) = serve(&server(&source), DETAIL, LIMITS, answers);
    assert_eq!(
        (answer.status, answer.location.as_deref()),
        (302, Some("/"))
    );
    assert!(asked.is_empty());
}

#[test]
fn static_redirects_and_client_routes_bypass_the_engine() {
    let source = edit("type Reply", "  login \"/login\" render=client\n  redirect \"/old/:id: uint\" -> detail status = 301\n  redirect \"/gone\" -> list status = 308\n\ntype Reply");
    let source = source
        .replace(
            "detail \"/items/:id\" render",
            "detail \"/items/:id: uint\" ?edit: bool = false render",
        )
        .replace("route.params.id :", "`${route.params.id}` :");
    let server = server(&source);
    for (url, status, target) in [
        ("/old/7?q=blue", 301, DETAIL),
        (
            "/old/7?other=keep&q=bl%75e",
            301,
            "/items/7?other=keep&q=bl%75e",
        ),
        ("/gone", 308, "/"),
    ] {
        let (answer, asked) = serve(&server, url, LIMITS, answers);
        assert!(asked.is_empty());
        assert_eq!(
            (answer.status, answer.location.as_deref()),
            (status, Some(target))
        );
    }
    for url in [
        "/old/abc",
        "/old/7?q=%zz",
        "/old/7?x=a b",
        "/old/7?x=é",
        "/old/7?%zz=bad",
        "/old/7?x=%zz",
        "/old/7?fbclid",
        "/old/7?utm=a&utm=b",
        "/old/7?edit=wrong",
        "/old/7?q=one&q=two",
        "//old/7",
    ] {
        let answer = render_compiled(&server, url, LIMITS, never).unwrap();
        assert_eq!(answer.status, 400, "{url} {answer:?}");
        assert!(answer.location.is_none());
    }
    assert!(render_compiled(&server, "/login", LIMITS, never).is_none());
    let (answer, _) = serve(&server, DETAIL, LIMITS, answers);
    assert_eq!(document(answer).1, "7 first-answer second-answer List");
}

#[test]
fn a_redirect_cannot_leave_a_closed_set_of_pages() {
    let source = edit(
        "type Reply",
        r#"  article "/articles/:slug" render=build pages=["intro", "guide"]
  redirect "/old/:slug" -> article status = 301
  notfound render=build

type Reply"#,
    );
    let server = server(&source);
    let hit = render_compiled(&server, "/old/intro", LIMITS, never).unwrap();
    assert_eq!(
        (hit.status, hit.location.as_deref()),
        (301, Some("/articles/intro"))
    );
    let miss = render_compiled(&server, "/old/unknown", LIMITS, never).unwrap();
    assert_eq!((miss.status, miss.location), (404, None));
}

fn guarded() -> String {
    edit(
        "    detail \"/items/:id\" render=request\n",
        "    detail \"/items/:id\" render=request:\n      when session.value == \"open\" else redirect login\n",
    )
    .replace("type Reply", "  login \"/login\" ?next: string = \"\" render=client\n\ntype Reply")
    .replace("  state count", "  resource session = secret() as shape Reply else empty()\n  state count")
}

fn assert_guard_allows_detail(server: &Server) {
    let (answer, asked) = serve(
        server,
        DETAIL,
        Limits {
            requests: 3,
            ..LIMITS
        },
        |url| {
            if url == SESSION {
                ok("open")
            } else {
                answers(url)
            }
        },
    );
    assert_eq!(document(answer).1, "7 first-answer second-answer List");
    assert_eq!(asked, [EXTRA, ITEM, SESSION]);
}

#[test]
fn an_implicit_root_can_hold_the_requested_page() {
    let source = guarded();
    let (_, app) = source.split_once("type Reply").unwrap();
    let source = r#"routes nav:
  list "/" render=request:
    when session.value == "open" else redirect login
  detail "/items/:id" render=request
  protected "/protected" render=request
  login "/login" render=client

type Reply"#
        .to_owned()
        + app;
    assert_guard_allows_detail(&server(&source));
}

fn redirect_chain() -> String {
    guarded()
        .replace(
            "session.value == \"open\" else redirect login",
            "signedIn else redirect login",
        )
        .replace("  state count", "  state signedIn = false\n  state count")
        .replace(
            "render=client\n",
            "render=client:\n    when session.value == \"open\" else redirect list\n",
        )
}

#[test]
fn a_redirect_follows_the_target_row_even_for_a_closed_pattern() {
    let source = redirect_chain().replace(
        "type Reply",
        "  article \"/articles/:slug\" render=build pages=[\"intro\", \"guide\"]\n\ntype Reply",
    );
    let mut raw = contract::compile(&source).unwrap();
    // Contract rejects required parameters on a guard target. Seed the row
    // directly so the policy cannot use a pattern as a launch URL.
    let routes = Routes::new(&raw).unwrap();
    let article = exact_plan::RoutesId(routes.table.index_named("article").unwrap() as u32);
    raw.route_guards[0].redirect_to = article;
    raw.route_guards[1].route = article;
    let Policy::Render(inputs) = policy(&Plan::new(&raw), routes.tables(), DETAIL) else {
        panic!("walk the guard on the destination row");
    };
    assert_eq!(inputs, BTreeSet::from(["session".to_owned()]));
}

#[test]
fn a_redirect_target_can_hold_the_requested_page() {
    let server = server(&redirect_chain());
    for (value, target) in [("denied", "/"), ("open", "/login")] {
        let (answer, asked) = serve(&server, DETAIL, LIMITS, |_| ok(value));
        assert_eq!(asked, [SESSION], "{answer:?}");
        assert_eq!(answer.status, 302, "{answer:?}");
        assert_eq!(
            answer.location.unwrap(),
            format!("{target}?next=%2Fitems%2F7%3Fq%3Dblue")
        );
    }
}

#[test]
fn held_guard_must_decide_before_the_item_is_fetched() {
    let server = server(&guarded());
    for deny in [true, false] {
        let (answer, asked) = serve(&server, DETAIL, LIMITS, |_| {
            if deny {
                ok("denied")
            } else {
                Err(io::Error::other("offline"))
            }
        });
        assert_eq!(asked, [SESSION], "{answer:?}");
        assert_eq!(answer.status, 302, "{answer:?}");
        assert_eq!(
            answer.location.as_deref(),
            Some("/login?next=%2Fitems%2F7%3Fq%3Dblue")
        );
    }
    assert_guard_allows_detail(&server);
    let mut engine = server
        .request
        .as_ref()
        .unwrap()
        .engine(snapshot::host())
        .unwrap();
    engine.open(DETAIL).unwrap();
    let _unanswered = engine.take_work();
    let budget = &mut Budget::new(LIMITS, &Instant::now);
    assert!(
        settle(&mut engine, DETAIL, &BTreeSet::new(), budget, &never)
            .unwrap_err()
            .refusal
            .unwrap()
            .contains("guard")
    );
}

#[test]
fn a_background_tab_guard_holds_the_requested_page() {
    let source = edit("  list \"/\"", "  tab list \"/\"")
        .replace(
            "type Reply",
            r#"  tab account "/account" render=request:
    when session.value == "open" else redirect list

type Reply"#,
        )
        .replace(
            "  state count",
            "  resource session = secret() as shape Reply else empty()\n  state count",
        );
    let (answer, asked) = serve(&server(&source), DETAIL, LIMITS, |_| ok("denied"));
    assert_eq!(asked, ["https://requests.example/api/secret"], "{answer:?}");
    assert_eq!(
        (answer.status, answer.location.as_deref()),
        (302, Some("/"))
    );

    let browser = source
        .replace(
            "session = secret() as shape Reply else empty()",
            "session = exactTime()",
        )
        .replace("session.value", "session.locale");
    assert!(render_compiled(&server(&browser), DETAIL, LIMITS, never).is_none());
}

#[test]
fn guard_inputs_include_prerequisites_in_the_plan() {
    let http = "secret() as shape Reply else empty()";
    for source in [http, "exactTime()"] {
        let program = guarded()
            .replace(
                "  resource session",
                &format!("  resource key = {source}\n  resource session"),
            )
            .replace("closed(id) when false", "closed(id) when current(key)");
        let mut raw = contract::compile(&program).unwrap();
        let id = |name| {
            raw.resources
                .iter()
                .position(|r| raw.str(r.name) == name)
                .unwrap()
        };
        let (session, excluded) = (id("session"), id("excluded"));
        // Contract admits only ungated guard roots. Seed the prerequisite in the plan.
        raw.resources[session].gate = raw.resources[excluded].gate;
        let routes = Routes::new(&raw).unwrap();
        match policy(&Plan::new(&raw), routes.tables(), DETAIL) {
            Policy::Render(inputs) => {
                assert_eq!(source, http);
                assert_eq!(
                    inputs,
                    BTreeSet::from(["key".to_owned(), "session".to_owned()])
                );
            }
            Policy::Shell => assert_eq!(source, "exactTime()"),
            Policy::Refuse(why) => panic!("{why}"),
        }
    }
}

#[test]
fn seeded_third_get_stops_before_dispatch() {
    let source = edit(
        "closed(id) when false",
        "closed(id) when first.value == \"first-answer\"",
    );
    let server = server(&source);
    let (answer, asked) = serve(&server, DETAIL, LIMITS, answers);
    assert_eq!(asked, [EXTRA, ITEM]);
    assert!(answer.refusal.unwrap().contains("limit"));
    let (answer, asked) = serve(
        &server,
        DETAIL,
        Limits {
            requests: 3,
            ..LIMITS
        },
        |url| {
            if url.ends_with("/closed/7") {
                ok("third")
            } else {
                answers(url)
            }
        },
    );
    assert_eq!(asked.len(), 3);
    assert_eq!(
        document(answer).1,
        "7 first-answer second-answer third List"
    );
}

#[test]
fn seeded_post_never_reaches_the_fetcher() {
    let source = edit(
        "  url \"https://requests.example/api/item/{id}\"",
        "  url \"https://requests.example/api/item/{id}\"\n  method \"POST\"\n  body json",
    );
    let answer = render_compiled(&server(&source), DETAIL, LIMITS, never).unwrap();
    assert!(answer.refusal.unwrap().contains("GET"));
}

#[test]
fn keyed_members_can_share_a_source_with_another_resource() {
    let source = edit(
        "resource first = item(id) when detail as shape Reply else empty()",
        r#"resource first = item(k) for k in ["a", "b"] as shape Reply"#,
    )
    .replace("extra(id, query)", "item(id)")
    .replace(
        "          text first.value testId=\"first\"",
        "          for label in first key=label.value:\n            text label.value",
    );
    let limits = Limits {
        requests: 3,
        ..LIMITS
    };
    let (answer, asked) = serve(&server(&source), DETAIL, limits, |url| {
        ok(url.rsplit('/').next().unwrap())
    });
    assert_eq!(document(answer), (200, "7 a b 7 List".into()));
    assert_eq!(
        asked,
        [
            ITEM,
            "https://requests.example/api/item/a",
            "https://requests.example/api/item/b"
        ]
    );
}

#[test]
fn origins_ignore_host_case_and_the_default_port() {
    let source = edit("requests.example/api/item", "Requests.example/api/item").replace(
        "requests.example/api/extra",
        "requests.example:443/api/extra",
    );
    let (answer, asked) = serve(&server(&source), DETAIL, LIMITS, |_| ok("yes"));
    assert_eq!(document(answer), (200, "7 yes yes List".into()));
    assert_eq!(
        asked,
        [
            "https://Requests.example/api/item/7",
            "https://requests.example:443/api/extra/7?q=blue"
        ]
    );
}

#[test]
fn two_resources_may_share_the_same_url() {
    let source = edit(
        "  url \"https://requests.example/api/extra/{id}?q={query}\"",
        "  url \"https://requests.example/api/item/{id}\"",
    );
    let answer = render_compiled(
        &server(&source),
        DETAIL,
        Limits { waves: 1, ..LIMITS },
        |get| {
            assert_eq!(get.url, ITEM);
            ok(get.resource)
        },
    )
    .unwrap();
    assert_eq!(document(answer).1, "7 first second List");
}

#[test]
fn seeded_link_without_a_route_refuses_projection() {
    let source = edit(
        "href=\"/\" testId=\"list-link\"",
        "href=first.value testId=\"list-link\"",
    );
    let (answer, _) = serve(&server(&source), DETAIL, LIMITS, |_| ok("/missing"));
    let error = answer.refusal.unwrap();
    assert!(error.contains("Unreachable link"), "{error}");
}

#[test]
fn seeded_map_missing_a_visible_range_refuses_development_projection() {
    let dir = app(FIXTURE);
    let path = dir.path().join("app.contract");
    let (plan, _) = contract::compile_path_mapped(&path).unwrap();
    let shorter = edit(
        "          link href=\"/\" testId=\"list-link\":\n            text \"List\"\n",
        "",
    );
    std::fs::write(&path, shorter).unwrap();
    let (_, map) = contract::compile_path_mapped(&path).unwrap();
    let runner = projection::boot(plan, DETAIL).unwrap();
    let mut census = Census::default();
    census.development = true;
    census.native = true;
    let error = projection::project(&runner, &map, dir.path(), &[], &mut census, false, false)
        .err()
        .unwrap();
    assert!(error.message.contains("no development site"), "{error:?}");
}

#[test]
fn a_button_on_the_request_page_refuses_before_work() {
    let source = edit(
        "          text id",
        "          button press=increment:\n            text \"Click\"\n          text id",
    );
    let answer = render_compiled(&server(&source), DETAIL, LIMITS, never).unwrap();
    assert!(answer.refusal.unwrap().contains("handlers"));
}

#[test]
fn typed_query_rejects_bad_values_before_work() {
    let source = edit(
        "detail \"/items/:id\" render",
        "detail \"/items/:id\" ?edit: bool = false render",
    );
    let server = server(&source);
    let (answer, asked) = serve(&server, "/items/7?edit=wrong", LIMITS, |_| ok("yes"));
    assert_eq!(answer.status, 400, "{asked:?} {answer:?}");
    assert!(asked.is_empty());
    let (answer, _) = serve(&server, "/items/7?edit=true", LIMITS, |_| ok("yes"));
    assert_eq!(answer.status, 200, "{answer:?}");
}

#[test]
fn a_persisted_guard_stays_in_the_browser() {
    let source = edit(
        "    detail \"/items/:id\" render=request\n",
        "    detail \"/items/:id\" render=request:\n      when signedIn else redirect list\n",
    )
    .replace(
        "  state count",
        "  state signedIn = false persist\n  state count",
    );
    assert!(render_compiled(&server(&source), DETAIL, LIMITS, never).is_none());
    let unrelated = source.replace("when signedIn", "when count == 0");
    let answer = render_compiled(&server(&unrelated), DETAIL, LIMITS, never).unwrap();
    assert!(answer.refusal.unwrap().contains("client state"));
}

#[test]
fn browser_inputs_refuse_before_work() {
    for (name, source, value) in [
        (
            "exactViewport",
            "exactViewport() as shape Window",
            "`${local.width}`",
        ),
        ("exactTime", "exactTime()", "local.locale"),
        (
            "exactAccount",
            "exactAccount() as shape Account",
            "local.state",
        ),
        (
            "countLetters",
            "countLetters(\"abc\") as shape number",
            "`${local}`",
        ),
    ] {
        let source = edit("  state count", &format!("  resource local = {source}\n  state count"))
            .replace("component App:", "type Window = {\n  width: number,\n}\ntype Account = {\n  state: string,\n  subject: string,\n  error: string,\n}\ncomponent App:")
            .replace("          text id", &format!("          text {value}\n          text id"));
        let dir = app(&source);
        if name == "exactAccount" {
            std::fs::write(
                dir.path().join("app.json"),
                include_str!("../tests/auth-cookie/app.json"),
            )
            .unwrap();
        }
        if name == "countLetters" {
            std::fs::write(
                dir.path().join("app.ts"),
                include_str!("../../apps/web-fixture/data/app.ts"),
            )
            .unwrap();
            // Exercise the settlement check independently of the publication refusal.
            let raw = contract::compile_path(&dir.path().join("app.contract")).unwrap();
            let mut engine = snapshot::open_engine(&raw, DETAIL).unwrap();
            let error = settle(
                &mut engine,
                DETAIL,
                &BTreeSet::new(),
                &mut Budget::new(LIMITS, &Instant::now),
                &never,
            )
            .unwrap_err();
            assert!(error.refusal.unwrap().contains("app calls"));
        }
        let refusal = match render(dir.path(), DETAIL, LIMITS, never) {
            Err(d) if name == "countLetters" => d[0].message.clone(),
            answer => answer.unwrap().unwrap().refusal.unwrap(),
        };
        assert!(refusal.contains(name), "{name}: {refusal}");
    }
}

#[test]
fn a_request_uses_its_own_layer_order() {
    let source = edit(
        "          text privateAnswer.value",
        r#"          column color="ink":
            column -exact-mode="density=roomy":
              text privateAnswer.value"#,
    );
    let dir = app(&source);
    let design = "forma pins

axes
  density = compact | roomy

theme
  ink = #112233 scheme=fixed
    when density=roomy: #aabbcc
";
    std::fs::write(dir.path().join("app.forma"), design).unwrap();
    let server = prepare(dir.path()).unwrap();
    let (answer, _) = serve(&server, DETAIL, LIMITS, answers);
    assert_eq!(answer.status, 200);
    assert!(!answer.html.contains("data-exact-layers"), "{answer:?}");
}

#[test]
fn published_assets_and_metadata_survive_removing_the_sources() {
    let source = edit("          text id", "          image \"assets/picture.svg\" alt=\"Picture\" width=16 height=16\n          text id font-family=\"Book\" color=\"#123456\"");
    let source = source.replace(
        "main navigationKey",
        r##"main background-color="#102a43" navigationKey"##,
    );
    let source = source.replace(
        r#"            text "List""#,
        r##"            :hover:
              color="#345678"
            :focus-visible:
              outline="2px solid #abcdef"
            text "List""##,
    );
    let dir = app(&format!(
        "font \"Book\":\n  100 900 = \"assets/Book.ttf\"\n{source}"
    ));
    std::fs::write(
        dir.path().join("app.json"),
        MANIFEST.replace(
            "{\"name\"",
            "{\"lang\":\"fr\",\"userInterfaceStyle\":\"dark\",\"name\"",
        ),
    )
    .unwrap();
    let assets = dir.path().join("assets");
    std::fs::create_dir(&assets).unwrap();
    std::fs::write(
        assets.join("Book.ttf"),
        include_bytes!("../tests/fixtures/InterVariable.ttf"),
    )
    .unwrap();
    std::fs::write(assets.join("picture.svg"), r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="red"/></svg>"#).unwrap();
    let build = crate::Build {
        app: dir.path().into(),
        out: Default::default(),
        development: false,
        fragment: None,
    };
    let mut census = Census::default();
    census.prepare_requests = true;
    let mut prepared = crate::prepare_recorded(&build, &mut census).unwrap();
    let server = prepared.server.take().unwrap();
    let static_html = String::from_utf8(prepared.files["routes/1.html"].clone()).unwrap();
    let assets: Vec<_> = prepared
        .files
        .keys()
        .filter(|file| file.ends_with(".woff2") || file.ends_with(".svg"))
        .map(|file| format!("/{file}"))
        .collect();
    assert_eq!(assets.len(), 2);
    drop(prepared);
    dir.close().unwrap();
    let (answer, _) = serve(&server, DETAIL, LIMITS, answers);
    assert_eq!(answer.status, 200, "{answer:?}");
    for part in [
        "lang=\"fr\"",
        "color-scheme:dark",
        "@font-face",
        "#123456",
        "data-exact-control=",
        ":hover",
        ":focus-visible",
        "body{background-color:#102a43ff",
        "#345678",
        "#abcdef",
        &assets[0],
        &assets[1],
    ] {
        assert!(static_html.contains(part), "publication lacks {part}");
        assert!(
            answer.html.contains(part),
            "request lacks {part}: {answer:?}"
        );
    }
}

#[test]
fn independent_gets_overlap() {
    use std::sync::Condvar;
    let entered = Mutex::new(0);
    let ready = Condvar::new();
    let (answer, _) = serve(&server(FIXTURE), DETAIL, LIMITS, |url| {
        let mut count = entered.lock().unwrap();
        *count += 1;
        ready.notify_all();
        let (_guard, wait) = ready
            .wait_timeout_while(count, LIMITS.fetch_timeout, |n| *n < 2)
            .unwrap();
        assert!(!wait.timed_out(), "the second GET never started");
        answers(url)
    });
    assert_eq!(answer.status, 200);
}

#[test]
fn changing_destinations_cannot_reset_limits() {
    let server = server(FIXTURE);
    let mut engine = server
        .request
        .as_ref()
        .unwrap()
        .engine(snapshot::host())
        .unwrap();
    engine.open(DETAIL).unwrap();
    let mut request = engine.take_work().remove(0);
    for (waves, requests, limit) in [(2, 3, "wave"), (3, 2, "request")] {
        let mut budget = Budget::new(
            Limits {
                waves,
                requests,
                ..LIMITS
            },
            &Instant::now,
        );
        for id in 1..=3 {
            request.url = format!("https://requests.example/api/item/{id}");
            let result = budget.wave(&engine, std::slice::from_ref(&request), &|get| {
                assert!(id < 3, "unexpected GET {}", get.url);
                ok("value")
            });
            if id < 3 {
                result.unwrap();
            } else {
                assert!(result.err().unwrap().refusal.unwrap().contains(limit));
            }
        }
    }
}

#[test]
fn byte_limits_apply_to_each_stream_and_the_whole_render() {
    let server = server(FIXTURE);
    let size = ok("value").unwrap().body.into_inner().len();
    for (reply_bytes, total_bytes, status) in [
        (size, size * 2, 200),
        (size - 1, size * 2, 502),
        (size, size * 2 - 1, 502),
    ] {
        let limits = Limits {
            reply_bytes,
            total_bytes,
            ..LIMITS
        };
        let (answer, _) = serve(&server, DETAIL, limits, |_| ok("value"));
        assert_eq!(answer.status, status, "{answer:?}");
    }
}

#[test]
fn the_page_can_handle_a_fetch_timeout_before_the_render_deadline() {
    let source = edit(
        "text first.value testId=\"first\"",
        r#"text (match failure(first) { case some(f) => f.code, case none => first.value })"#,
    )
    .replace(
        "extra(id, query) when detail",
        "extra(id, query) when failed(first)",
    );
    let server = server(&source);
    let start = Instant::now();
    for late_success in [false, true] {
        let clock = Mutex::new(start);
        let answer = server
            .respond(
                DETAIL,
                LIMITS,
                |get| match get.url {
                    ITEM => {
                        *clock.lock().unwrap() = get.deadline;
                        if late_success {
                            ok("late")
                        } else {
                            Err(io::ErrorKind::TimedOut.into())
                        }
                    }
                    EXTRA => answers(EXTRA),
                    _ => never(get),
                },
                || *clock.lock().unwrap(),
            )
            .unwrap();
        assert_eq!(
            document(answer),
            (200, "7 timeout second-answer List".into())
        );
    }
}

#[test]
fn the_earlier_deadline_stops_a_stream_before_the_next_read() {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    struct Stream<'a>(&'a AtomicU64);
    impl Read for Stream<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            assert_eq!(self.0.swap(1, Relaxed), 0);
            buf[0] = b'{';
            Ok(1)
        }
    }
    let source = edit(
        "when detail as shape Reply else empty()\n  resource excluded",
        "when false as shape Reply else empty()\n  resource excluded",
    );
    let server = server(&source);
    let start = Instant::now();
    let second = Duration::from_secs(1);
    let render_limit = Limits {
        render_timeout: second,
        ..LIMITS
    };
    for (limits, status) in [
        (
            Limits {
                fetch_timeout: second,
                ..LIMITS
            },
            502,
        ),
        (render_limit, 504),
        // The byte refusal precedes the final clock check.
        (
            Limits {
                reply_bytes: 0,
                ..render_limit
            },
            502,
        ),
    ] {
        let seconds = AtomicU64::new(0);
        let answer = server
            .respond(
                DETAIL,
                limits,
                |get| {
                    assert_eq!(get.deadline, start + second);
                    Ok(Upstream {
                        status: 200,
                        headers: vec![],
                        body: Stream(&seconds),
                    })
                },
                || start + Duration::from_secs(seconds.load(Relaxed)),
            )
            .unwrap();
        assert_eq!(answer.status, status, "{answer:?}");
        assert_eq!(seconds.load(Relaxed), 1);
    }
    let answer = render_compiled(
        &server,
        DETAIL,
        Limits {
            render_timeout: Duration::ZERO,
            ..LIMITS
        },
        never,
    )
    .unwrap();
    assert_eq!(answer.status, 504);
}

#[test]
fn only_encoded_single_hop_destinations_reach_transport() {
    let server = server(FIXTURE);
    let mut engine = server
        .request
        .as_ref()
        .unwrap()
        .engine(snapshot::host())
        .unwrap();
    engine.open(DETAIL).unwrap();
    let mut work = engine.take_work();
    // A label change must leave the capability's declared origin intact.
    work[0].target = "member[a]".into();
    Budget::new(LIMITS, &Instant::now)
        .wave(&engine, &work, &|get| answers(get.url))
        .unwrap();
    for url in [
        "https://other.example/7",
        "https://requests.example/api/item/..",
        "https://user@requests.example/7",
    ] {
        work[0].url = url.into();
        let mut budget = Budget::new(LIMITS, &Instant::now);
        assert!(budget.wave(&engine, &work, &never).is_err());
    }
    work[0].url = ITEM.into();
    work[0]
        .headers
        .push(("test".into(), "x\r\nInjected: yes".into()));
    assert!(Budget::new(LIMITS, &Instant::now)
        .wave(&engine, &work, &never)
        .is_err());
    let (answer, asked) = serve(&server, DETAIL, LIMITS, |_| {
        Ok(Upstream {
            status: 302,
            headers: vec![("Location".into(), "https://other.example/7".into())],
            body: Cursor::new(Vec::new()),
        })
    });
    assert_eq!(asked, [EXTRA, ITEM]);
    assert_eq!(answer.status, 502);
}

#[test]
fn data_cannot_supply_markup_path_segments_or_headers() {
    let server = server(FIXTURE);
    for id in ["..", "%2E%2E", "a%2fb"] {
        let answer = render_compiled(&server, &format!("/items/{id}"), LIMITS, never).unwrap();
        assert!(matches!(answer.status, 400 | 404), "{answer:?}");
    }
    let (answer, asked) = serve(&server, "/items/%3C%22?q=%0D%0A%26x%3D%2F", LIMITS, |_| {
        ok("<img src=\"x\">\r\n")
    });
    assert_eq!(answer.status, 200, "{answer:?}");
    assert_eq!(
        asked,
        [
            "https://requests.example/api/extra/%3C%22?q=%0D%0A%26x%3D%2F",
            "https://requests.example/api/item/%3C%22"
        ]
    );
    assert!(!answer.html.contains("<img"));
    assert!(answer.html.contains("&lt;img src="));
}

#[test]
fn scoped_component_state_and_derives_stay_in_the_view() {
    let source = edit(
        "          text id testId=\"detail\"",
        "          Badge(label=id)",
    ) + r#"
component Badge(label: string):
  state prefix = "Item"
  derive title = `${prefix} ${label}`
  view:
    text title
"#;
    let (answer, _) = serve(&server(&source), DETAIL, LIMITS, answers);
    assert_eq!(document(answer).1, "Item 7 first-answer second-answer List");
}

#[test]
fn failure_detail_reaches_the_selected_view() {
    let source = edit(
        "text first.value testId=\"first\"",
        r#"text (match failure(first) { case some(f) => `${f.code}:${f.reason}`, case none => "none" })"#,
    );
    let source = source.replace(
        "source item(id: string) -> Reply:",
        "source item(id: string) -> Reply:\n  refusal \"error\"",
    );
    let server = server(&source);
    for (status, expected) in [(0, "offline:"), (404, "missing:missing")] {
        let (answer, _) = serve(&server, DETAIL, LIMITS, |url| match url {
            ITEM if status == 0 => Err(io::Error::other("disconnected")),
            ITEM => response(status, br#"{"error":"missing"}"#),
            _ => answers(url),
        });
        assert_eq!(
            document(answer).1,
            format!("7 {expected} second-answer List")
        );
    }
}

#[test]
fn a_root_failure_read_needs_a_shown_branch() {
    let source = retained_visits()
        + r#"  view:
    main:
      if failed(first):
        if query == "blue":
          text "Unavailable"
      text "Always"
"#;
    assert_selected_failure(&source, "Unavailable Always");

    let component = retained_visits()
        + r#"  view:
    Badge(flag=failed(first))
component Badge(flag: bool):
  view:
    text flag ? "Unavailable" : "OK"
"#;
    let (answer, _) = serve(&server(&component), DETAIL, LIMITS, first_offline);
    assert_eq!(document(answer), (200, "Unavailable".into()));
}

#[test]
fn only_a_selected_failure_read_handles_the_failure() {
    let source = edit(
        "  state count",
        "  derive unavailable = failed(first)\n  state count",
    )
    .replace(
        "        button press=increment",
        "        Badge(flag=unavailable)\n        button press=increment",
    )
    .replace(
        "          text first.value testId=\"first\"",
        "          text (query == \"blue\" && unavailable) ? \"Unavailable\" : first.value",
    ) + r#"
component Badge(flag: bool):
  state prior = flag
  view:
    text prior ? "Error" : "OK"
"#;
    let server = server(&source);
    for (url, status) in [(DETAIL, 200), ("/items/7?q=red", 502)] {
        let (answer, _) = serve(&server, url, LIMITS, |url| match url {
            ITEM => Err(io::Error::other("disconnected")),
            _ => ok("second-answer"),
        });
        assert_eq!(answer.status, status, "{answer:?}");
    }
}

#[test]
fn allowing_a_guard_drops_deferred_work_whose_gate_closed() {
    let source = guarded().replace(
        "extra(id, query) when detail",
        "extra(id, query) when session.value != \"open\"",
    );
    let (answer, asked) = serve(&server(&source), DETAIL, LIMITS, |url| {
        if url.ends_with("/secret") {
            ok("open")
        } else {
            answers(url)
        }
    });
    assert_eq!(
        asked,
        [ITEM, "https://requests.example/api/secret"],
        "{answer:?}"
    );
    assert_eq!(document(answer).1, "7 first-answer List");
}

fn retained_visits() -> String {
    FIXTURE
        .split_once("  view:")
        .unwrap()
        .0
        .replace("type Reply", "  notfound render=build\n\ntype Reply")
}

#[test]
fn failure_conditions_belong_to_the_visits_they_show() {
    let source = retained_visits()
        + r#"  derive unavailable = failed(first)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back":
      for visit in stack(nav) key=visit.id:
        if visit.name == "detail" || unavailable:
          column navigationKey=`${visit.id}`:
            if visit.name == "list":
              Badge(flag=unavailable)
            else:
              if query == "blue" && unavailable:
                text "Unavailable"
              else:
                text "Detail"
component Badge(flag: bool):
  view:
    text flag ? "Covered failure" : "List"
"#;
    assert_selected_failure(&source, "Unavailable");
    assert_selected_failure(
        &source.replace(" navigationBack=\"back\"", ""),
        "Unavailable",
    );
}

#[test]
fn covered_visits_do_not_handle_a_failed_read() {
    let source = retained_visits()
        + r#"  derive unavailable = failed(first)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back":
      for visit in stack(nav) key=visit.id:
        column navigationKey=`${visit.id}`:
          if visit.name == "list":
            text unavailable ? "Covered failure" : "List"
          else:
            text (query == "blue" && unavailable) ? "Unavailable" : "Detail"
"#;
    assert_selected_failure(&source, "Unavailable");
}

fn first_offline(url: &str) -> Response {
    match url {
        ITEM => Err(io::Error::other("offline")),
        _ => ok("second"),
    }
}

fn assert_selected_failure(source: &str, shown: &str) {
    let server = server(source);
    let render = |url| serve(&server, url, LIMITS, first_offline).0;
    assert_eq!(document(render(DETAIL)), (200, shown.into()));
    let covered = render("/items/7?q=red");
    assert_eq!(covered.status, 502, "{covered:?}");
}

#[test]
fn an_unselected_panel_does_not_handle_a_failed_read() {
    let source = retained_visits()
        .replace("  list \"/\"", "  tab list \"/\"")
        .replace("    protected", "  tab protected")
        + r#"  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow:
      row role="tablist":
        text "List" role="tab" aria-controls="panel-list"
        text "Private" role="tab" aria-controls="panel-protected"
      for tab in nav.tabs key=tab.name:
        column role="tabpanel" id=`panel-${tab.name}`:
          for visit in tab.stack key=visit.id:
            column navigationKey=`${visit.id}`:
              if visit.name == "protected":
                head title=(failed(first) ? "Unavailable" : "Private")
              text visit.name
"#;
    let (answer, _) = serve(&server(&source), DETAIL, LIMITS, first_offline);
    assert_eq!(answer.status, 502, "{answer:?}");
}

#[test]
fn development_snapshot_keeps_a_failure_without_a_failure_reader() {
    let plan = contract::compile(
        r#"type Reply = { value: string }
source read() -> Reply:
  url "https://requests.example/api/read"
component App:
  resource first = read() as shape Reply else empty()
  view:
    text failed(first) ? "Unavailable" : first.value testId="result"
"#,
    )
    .unwrap();
    let mut engine = snapshot::open_engine(&plan, "/").unwrap();
    let work = engine.take_work().remove(0);
    deliver(
        &mut engine,
        &work,
        Reply::Failed {
            kind: exact_engine_api::FailureKind::Network,
            message: "offline".into(),
        },
    )
    .unwrap();
    let snapshot = engine.style_snapshot().unwrap();
    // A development tool adds its expression after the app has opened.
    let mut program = exact_plan::builder::PlanBuilder::from_plan(plan);
    let mut asm = exact_plan::asm::Asm::new();
    asm.failure_resource(exact_plan::ResourcesId(0));
    let code = program.code(asm);
    let node = snapshot.find_by_test_id("result").unwrap();
    let record = snapshot
        .eval_at(node, &program.finish().unwrap(), code)
        .unwrap();
    assert_eq!(
        record,
        Value::some(Value::Record(exact_plan::Items::from([
            Value::str("error"),
            Value::str("offline"),
            Value::str(""),
        ])))
    );
}
