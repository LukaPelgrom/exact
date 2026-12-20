//! Parity and edge-case tests for canonical URL checks, query decoding,
//! trie lookup, precomputed `LaunchIndex` bindings, and `Params` fast paths.

#[path = "../../layout/api/tests/support/allocations.rs"]
mod allocations;

use exact_route::{canonical, is_canonical, CheckedTable, Params, Route, Table};

#[test]
fn is_canonical_never_disagrees_with_canonical_roundtrip() {
    let samples = [
        "/",
        "/inbox",
        "/inbox/acme/thread/42",
        "/inbox/acme/thread/42?sort=asc&view=compact",
        "/inbox/acme/thread/42/diff/src%2Fmain.rs?tab=unified",
        "/src/main.rs",
        "/a//b",
        "/a/b/",
        "",
        "inbox",
        " /inbox",
        "/inbox ",
        " foo",
        "  /a",
        "\\foo",
        "/a\\b",
        "/a/b#frag",
        "/a/b?",
        "/a/.",
        "/a/..",
        "/a/./b",
        "/a/../b",
        "/a/%2e/b",
        "/a/%2E/b",
        "/a/.%2e/b",
        "/a/%2e./b",
        "/a/%2e%2e/b",
        "/a/%2E%2E/b",
        "/a/b c",
        "/a/b?x=1 2",
        "/a/b?x=1'2",
        "/a/b\tc",
        "/a/b\nc",
        "/a/café",
        "/a/{x}",
        "/a/\"q\"",
    ];
    let check = |s: &str| {
        let canon = canonical(s);
        assert_eq!(is_canonical(s), canon == s, "{s:?}");
        assert_eq!(
            canonical(&canon),
            canon,
            "canonical not idempotent for {s:?}"
        );
        assert!(
            is_canonical(&canon),
            "canonical output should satisfy is_canonical for {s:?} -> {canon:?}"
        );
    };
    for s in samples {
        check(s);
    }
    for c in (0..=127).map(char::from) {
        check(&format!("/a{c}b"));
        check(&format!("/a?q={c}b"));
    }
}

#[test]
fn location_canonical_and_query_edge_cases_match_whatwg() {
    assert_eq!(canonical(" foo"), "/%20foo");
    assert_eq!(canonical("  /a"), "/%20%20/a");
    assert_eq!(canonical("\\foo"), "//foo");
    assert_eq!(canonical("///posts/42"), "///posts/42");
    assert_eq!(canonical("/a/b/.."), "/a/");
    assert_eq!(canonical("/a//b\\..\\c/."), "/a//c/");
    assert_eq!(canonical("/a/%2e%2e/../b"), "/b");
    assert_eq!(canonical("/é/%2F/.."), "/%C3%A9/");
    assert_eq!(canonical("/a?x=1?"), "/a?x=1?");
    assert_eq!(canonical("/a/b/%2E%2e/c"), "/a/c");
    assert_eq!(
        exact_location::location_of("myapp://\\posts/42"),
        "//posts/42"
    );

    assert_eq!(exact_location::decode_url("plain_text", true), "plain_text");
    assert_eq!(exact_location::decode_url("a+b", false), "a+b");
    assert_eq!(exact_location::decode_url("a+b", true), "a b");
    assert_eq!(exact_location::decode_url("a%20b+c", true), "a b c");

    let url = "/p?first=1&second=two+words&k%2B1=val%201#frag?first=wrong";
    assert_eq!(exact_location::search_param_url(url, "first"), "1");
    assert_eq!(exact_location::search_param_url(url, "second"), "two words");
    assert_eq!(exact_location::search_param_url(url, "k+1"), "val 1");
    assert_eq!(exact_location::search_param_url(url, "missing"), "");
}

#[test]
fn indexed_and_linear_checked_tables_match_on_ambiguous_deep_and_constrained_routes() {
    let deep_segs: Vec<String> = (0..70).map(|i| format!("s{i}")).collect();
    let deep_pattern = format!("/{}/:leaf", deep_segs.join("/"));
    let deep_match_url = format!("/{}/ok", deep_segs.join("/"));
    let deep_miss_url = format!("/{}/nope", deep_segs.join("/"));

    let table = Table {
        routes: vec![
            Route {
                name: "home".into(),
                pattern: "/".into(),
                parent: None,
                tab: true,
                notfound: false,
                allowed_values: None,
            },
            Route {
                name: "literal_first".into(),
                pattern: "/items/special".into(),
                parent: Some(0),
                tab: false,
                notfound: false,
                allowed_values: None,
            },
            Route {
                name: "constrained".into(),
                pattern: "/items/:kind".into(),
                parent: Some(0),
                tab: false,
                notfound: false,
                allowed_values: Some(vec!["alpha".into(), "beta".into()]),
            },
            Route {
                name: "param_fallback".into(),
                pattern: "/items/:id".into(),
                parent: Some(0),
                tab: false,
                notfound: false,
                allowed_values: None,
            },
            Route {
                name: "deep_constrained".into(),
                pattern: deep_pattern,
                parent: Some(0),
                tab: false,
                notfound: false,
                allowed_values: Some(vec!["ok".into()]),
            },
            Route {
                name: "missing".into(),
                pattern: String::new(),
                parent: None,
                tab: false,
                notfound: true,
                allowed_values: None,
            },
        ],
    };

    let indexed = CheckedTable::new(table.clone(), true).expect("indexed");
    let linear = CheckedTable::new(table, false).expect("linear");

    let (row, lookups, _, _) =
        allocations::measure(|| indexed.matches_pattern_index("/items/special"));
    assert_eq!(row, Some(1));
    let (router, refusal) = indexed.launch("/items/special", false);
    assert_eq!(refusal, None);
    let ((router, refusal), reselects, _, _) =
        allocations::measure(|| exact_route::select(&indexed, router, "home"));
    assert_eq!(refusal, None);
    assert_eq!(exact_route::depth(&router), 1);
    assert_eq!((lookups, reselects), (0, 0));

    let urls = [
        "/",
        "/items/special",
        "/items/alpha",
        "/items/beta",
        "/items/gamma",
        "/items/gamma?q=1#top",
        "/items/a%20b",
        "/items/",
        deep_match_url.as_str(),
        deep_miss_url.as_str(),
        "/unknown/path",
    ];
    for u in urls {
        let m_idx = indexed.matches(u);
        let m_lin = linear.matches(u);
        assert_eq!(m_idx, m_lin, "matches mismatch for {u:?}");

        let p_idx = indexed.matches_pattern(u);
        let p_lin = linear.matches_pattern(u);
        assert_eq!(p_idx, p_lin, "matches_pattern mismatch for {u:?}");

        let i_idx = indexed.matches_pattern_index(u);
        let i_lin = linear.matches_pattern_index(u);
        assert_eq!(i_idx, i_lin, "matches_pattern_index mismatch for {u:?}");
        assert_eq!(
            i_idx.map(|i| indexed.routes[i].name.as_str()),
            p_idx.as_ref().map(|m| m.name.as_str())
        );

        let canon = canonical(u);
        assert_eq!(
            indexed.matches_canonical(&canon),
            m_idx,
            "matches_canonical mismatch for {u:?}"
        );

        assert_eq!(
            indexed.launch(u, false),
            linear.launch(u, false),
            "launch mismatch for {u:?}"
        );
    }
}

#[test]
fn params_sorted_and_unsorted_inserts_stay_identical() {
    let mut sorted = Params::with_capacity(4);
    sorted.insert("a".into(), "1".into());
    sorted.insert("b".into(), "2".into());
    sorted.insert("c".into(), "3".into());
    assert_eq!(sorted.insert("b".into(), "22".into()), Some("2".into()));

    let mut unsorted = Params::new();
    unsorted.insert("c".into(), "3".into());
    unsorted.insert("a".into(), "1".into());
    unsorted.insert("b".into(), "2".into());
    unsorted.insert("b".into(), "22".into());

    assert_eq!(sorted, unsorted);
}

#[test]
fn project_stacks_small_and_large_route_tables_preserve_last_duplicate_and_split_width() {
    use exact_route::{
        project_stacks_for_viewport, Entry, Router, SplitSpec, Tab, ViewportGeometry, WidthClass,
    };

    let mut routes = Vec::new();
    for i in 0..48 {
        routes.push(Route {
            name: format!("r{i}"),
            pattern: format!("/r{i}"),
            parent: (i > 0).then_some(0),
            tab: i == 0,
            notfound: false,
            allowed_values: None,
        });
    }
    // The second declaration of r5 has the one-based route number 49.
    routes.push(Route {
        name: "r5".into(),
        pattern: "/r5-dup".into(),
        parent: Some(0),
        tab: false,
        notfound: false,
        allowed_values: None,
    });
    let table = Table { routes };
    let splits = vec![SplitSpec {
        route: 0,
        width: 280,
        min_width: 720,
    }];
    let wide = ViewportGeometry::from_width_class(WidthClass::Regular);
    let narrow = ViewportGeometry::from_width_class(WidthClass::Compact);
    let entry = |id: u64, name: &str| Entry {
        id,
        name: name.into(),
        url: format!("/{name}"),
        tab: "r0".into(),
        params: Params::new(),
        fragment: String::new(),
    };

    let mut small_router = Router {
        tab: "r0".into(),
        tabs: vec![Tab {
            name: "r0".into(),
            stack: vec![entry(1, "r0"), entry(2, "r5")],
        }],
        next: 3,
    };
    let (small_proj, small_allocs, _, _) = allocations::measure(|| {
        project_stacks_for_viewport(&table, &small_router, &[], &splits, wide)
    });
    assert_eq!(small_proj.len(), 2);
    assert_eq!(small_proj[1].route, 49);
    assert_eq!(small_proj[1].column, 1);

    small_router.tabs[0].stack.pop();
    let root = project_stacks_for_viewport(&table, &small_router, &[], &splits, wide);
    let layout =
        exact_route::active_split_layout(&small_router, &root, &splits, wide, 0, 1024, false, true);
    assert_eq!(layout.placeholder, Some((1, 1)));
    assert_eq!(layout.columns[0].width_px, 280);
    assert_eq!(layout.columns[1].width_px, 744);

    let large_stack: Vec<Entry> = (0..12)
        .map(|i| {
            let name = if i == 11 {
                "r5".to_string()
            } else {
                format!("r{i}")
            };
            entry((i + 1) as u64, &name)
        })
        .collect();
    let large_router = Router {
        tab: "r0".into(),
        tabs: vec![Tab {
            name: "r0".into(),
            stack: large_stack,
        }],
        next: 13,
    };
    let (large_wide, large_allocs, _, _) = allocations::measure(|| {
        project_stacks_for_viewport(&table, &large_router, &[], &splits, wide)
    });
    // One output buffer and at most one index for a large stack.
    assert!(
        small_allocs <= 1 && large_allocs <= 2,
        "{small_allocs}, {large_allocs}"
    );
    let large_narrow = project_stacks_for_viewport(&table, &large_router, &[], &splits, narrow);
    assert_eq!(large_wide.len(), 12);
    assert_eq!(large_wide[11].route, 49);
    assert_eq!(large_wide[11].column, 1);
    assert_eq!(large_narrow[11].route, 49);
    assert_eq!(large_narrow[11].column, 0);
}
