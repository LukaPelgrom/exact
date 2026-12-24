fn build_app(source: &str) -> (tempfile::TempDir, std::path::PathBuf, exact_op::Envelope) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("app.json"),
        r#"{"name":"Store","app":{"id":"test.store","name":"Store"}}"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("app.contract"), source).unwrap();
    let out = dir.path().join("out");
    let built = crate::build(&crate::Build {
        app: dir.path().into(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    (dir, out, built)
}

#[test]
fn seeded_tx_single_session_splitting_derive_pruning_tab_keys_and_guards() {
    let mut catalog_items = Vec::new();
    for i in 0..24 {
        let feat = if i < 2 { "true" } else { "false" };
        let tag = if i == 10 {
            "ORDER_ONLY_CATALOG_MARKER"
        } else {
            "Dish"
        };
        catalog_items.push(format!(
            "Dish(id=\"d{i}\", title=\"{tag} {i}\", featured={feat})"
        ));
    }
    let catalog_lit = format!("[{}]", catalog_items.join(", "));
    let src = format!(
        concat!(
            "type Dish = {{\n",
            "  id: string,\n",
            "  title: string,\n",
            "  featured: bool,\n}}\n",
            "routes nav\n",
            "  home \"/\" render=build\n",
            "  order \"/order\" render=build\n",
            "  about \"/about\" render=build\n",
            "  notfound render=build\n",
            "component App\n",
            "  state cart = []\n",
            "  state zero = 1\n",
            "  state tab = \"all\"\n",
            "  action follow(url: string)\n",
            "    nav = go(nav, url)\n",
            "  action add(id: string)\n",
            "    cart = cart.concat([id])\n",
            "  action setZero\n",
            "    zero = 0\n",
            "  action pickTab(t: string)\n",
            "    tab = t\n",
            "  derive catalog = {catalog}\n",
            "  derive featured = catalog.filter(d => d.featured)\n",
            "  derive guardCheck = 1 / zero\n",
            "  view\n",
            "    column navigationKey=`${{top(nav).id}}` navigate=follow\n",
            "      row\n",
            "        link href=\"/\"\n",
            "          text \"Home\"\n",
            "        link href=\"/order\"\n",
            "          text \"Order\"\n",
            "        link href=\"/about\"\n",
            "          text \"About\"\n",
            "      if cart.length > 0\n",
            "        text `${{cart.length}}`\n",
            "      if top(nav).name == \"home\"\n",
            "        column\n",
            "          text \"HOME_VIEW\"\n",
            "          for d in featured key=d.id\n",
            "            text d.title\n",
            "          button press=add(\"d0\")\n",
            "            text \"Quick Add\"\n",
            "      if top(nav).name == \"order\"\n",
            "        column\n",
            "          text \"ORDER_ONLY_MARKER\"\n",
            "          row role=\"tablist\"\n",
            "            button role=\"tab\" press=pickTab(\"all\")\n",
            "              text \"All\"\n",
            "            button role=\"tab\" press=pickTab(\"hot\")\n",
            "              text \"Hot\"\n",
            "          for d in catalog key=d.id\n",
            "            button press=add(d.id)\n",
            "              text d.title\n",
            "          button press=setZero\n",
            "            text \"Trip\"\n",
            "      if top(nav).name == \"about\"\n",
            "        column\n",
            "          text \"ABOUT_STATIC_VIEW\"\n",
            "      if top(nav).name == \"notfound\"\n",
            "        text \"Missing\"\n",
        ),
        catalog = catalog_lit,
    );
    let (_dir, out, built) = build_app(&src);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);

    // 1. Static /about route still ships 0 B JS!
    let about_html = std::fs::read_to_string(out.join("about/index.html")).unwrap();
    assert!(!about_html.contains("<script"), "/about must ship 0 B JS");

    // 2. Cold / ships single-session split: ZERO ORDER_ONLY_MARKER, ZERO 24-item catalog,
    // ZERO inline tab-keys, retains unread validation derive `1 / zero` (D_valid_all),
    // and carries SRI importmap + verifiedRegion + blob: CSP!
    let home_html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let (compiled, _) = contract::compile_path_mapped(&_dir.path().join("app.contract")).unwrap();
    let p = crate::plan::Plan::new(&compiled);
    let opts = crate::tests::options(_dir.path(), &out);
    let elig = super::check_eligible(&p, &opts, &Default::default(), false, false, false);
    assert!(
            !home_html.contains("ORDER_ONLY_MARKER"),
            "/ must prune sibling /order view; elig={elig} has_guards={} guarded_frames={} fwd={:?} regions={:?}",
            crate::regions::has_multi_route_guards(&p),
            crate::regions::guarded_frames(&p),
            p.handlers
                .iter()
                .map(|h| (h.event, crate::regions::forwards_link(&p, h)))
                .collect::<Vec<_>>(),
            built.result.get("regions")
        );
    assert!(
        !home_html.contains("ORDER_ONLY_CATALOG_MARKER"),
        "/ must fold featured and prune full 24-item catalog"
    );
    assert!(
        home_html.contains("Dish 0") && home_html.contains("Dish 1"),
        "/ must retain folded featured items"
    );
    assert!(
        !home_html.contains("ArrowRight"),
        "/ must emit 0 B tab-keys.js inline"
    );
    assert!(
        home_html.contains("verifiedRegion") && home_html.contains("<script type=\"importmap\">"),
        "/ must carry qualified verifiedRegion + SRI importmap"
    );
    // `setZero` is reachable only on `/order`,
    // so `1 / s1` is write-disjoint on cold `/` (omitted from `/`), retained eagerly on
    // cold `/order`, and registered permanently via `regionRegisterValidators` in `/order`'s
    // lazy sibling chunk!
    assert!(
        !(home_html.contains("(1/s1)") || home_html.contains("1/s1")),
        "/ must prune write-disjoint sibling validator `1 / zero`"
    );

    // 3. Cold /order DOES emit inline tab-keys.js, retains `1 / s1`, and omits HOME_VIEW.
    let order_html = std::fs::read_to_string(out.join("order/index.html")).unwrap();
    assert!(
        order_html.contains("ArrowRight"),
        "/order must emit inline tab-keys.js"
    );
    assert!(
        order_html.contains("(1/s1)") || order_html.contains("1/s1"),
        "cold /order must retain `1 / s1` since `setZero` is reachable there"
    );
    assert!(
        !order_html.contains("HOME_VIEW"),
        "/order must prune sibling / view"
    );

    // 4. Lazy /order template carries idempotent tab-keys installer, permanent validator
    // registration (`regionRegisterValidators` with `1 / s1`), and verified CSP blob:.
    let regions = built
        .result
        .get("regions")
        .expect("regions metadata emitted");
    let order_tpl_path = regions["templates"]["order"]
        .as_str()
        .unwrap()
        .trim_start_matches('/');
    let order_tpl = std::fs::read_to_string(out.join(order_tpl_path)).unwrap();
    assert!(
            order_tpl.contains("ORDER_ONLY_MARKER")
                && order_tpl.contains("ArrowRight")
                && order_tpl.contains("regionRegisterValidators")
                && (order_tpl.contains("(1/") && order_tpl.contains("s1")),
            "lazy /order template must carry its view, tab-keys installer, and `1 / s1` validator registration; got: {}",
            &order_tpl[..order_tpl.len().min(600)]
        );
    let home_csp = regions["policies"]["index.html"].as_str().unwrap();
    assert!(
        home_csp.contains("blob:"),
        "CSP must allow verifiedRegion blob: module loading: {home_csp}"
    );

    // 4b. Seeded W1: when `zero` IS written by a cold `/` action, cold `/`
    // MUST retain `1 / s1` eagerly; and `validator_disjoint_on_route` MUST return false for
    // any validator reading mutation lifecycle state (`PendingMutation`).
    let mut_life_src = concat!(
            "type Reply = {\n  ok: bool,\n}\n",
            "routes nav\n  home \"/\" render=build\n  other \"/other\" render=build\n  notfound render=build\n",
            "source postSave(v: string) -> Reply:\n  url \"https://example.test/save\"\n  method \"POST\"\n  body json\n",
            "component App\n",
            "  mutation saved as shape Reply\n",
            "  derive guardCheck = 1 / (pending(saved) ? 0 : 1)\n",
            "  action follow(u: string)\n    nav = go(nav, u)\n",
            "  action runSave\n    send saved = postSave(\"x\")\n",
            "  view\n",
            "    column navigationKey=\"main\" navigate=follow\n",
            "      if top(nav).name == \"home\"\n",
            "        button press=runSave\n          text \"Save\"\n",
            "      if top(nav).name == \"other\"\n",
            "        text \"Other\"\n",
            "      if top(nav).name == \"notfound\"\n",
            "        text \"404\"\n",
        );
    {
        let compiled_ml = contract::compile(mut_life_src).unwrap();
        let mut plan_ml = crate::plan::Plan::new(&compiled_ml);
        let runner_ml = plan_ml.boot("/").unwrap();
        plan_ml.facts.route_arms = Some(crate::regions::selection(&plan_ml, &runner_ml));
        plan_ml.facts.tx_split = true;
        let check_id = plan_ml
            .derives
            .iter()
            .position(|d| plan_ml.str(d.name) == "guardCheck")
            .unwrap() as u32;
        assert!(
            !crate::derive::validator_disjoint_on_route(&plan_ml, check_id),
            "validator reading PendingMutation must NOT be treated as write-disjoint"
        );
    }

    let cold_write_src = src.replace("button press=add(\"d0\")", "button press=setZero");
    let (_dir_cw, out_cw, built_cw) = build_app(&cold_write_src);
    assert_eq!(built_cw.exit_code, 0, "{:?}", built_cw.findings);
    let cw_home = std::fs::read_to_string(out_cw.join("index.html")).unwrap();
    let cw_boot = built_cw
        .result
        .get("regions")
        .and_then(|r| r["entries"]["index.html"]["boot"].as_str())
        .map(|p| std::fs::read_to_string(out_cw.join(p.trim_start_matches('/'))).unwrap())
        .unwrap_or_default();
    assert!(
        cw_home.contains("(1/s1)")
            || cw_home.contains("1/s1")
            || cw_boot.contains("(1/s1)")
            || cw_boot.contains("1/s1"),
        "validator whose slot is writable on cold / must stay eager in cold / activation"
    );

    // 5. Seeded programmatic button router write (`go(nav, "/order")`) refuses tx_split
    // and keeps all views inline so synchronous turn() never throws Region not loaded.
    let prog_src = src.replace(
        "action setZero\n    zero = 0",
        "action setZero\n    nav = go(nav, \"/order\")",
    );
    let (_dir2, out2, built2) = build_app(&prog_src);
    assert_eq!(built2.exit_code, 0, "{:?}", built2.findings);
    let prog_home = std::fs::read_to_string(out2.join("index.html")).unwrap();
    assert!(
        prog_home.contains("ORDER_ONLY_MARKER") && !prog_home.contains("verifiedRegion"),
        "programmatic non-link router write must refuse tx_split and keep views inline"
    );
}

#[test]
fn seeded_tx_plain_patch_tx_split_supports_cold_patch_keep_and_wake() {
    let mut big_static = String::new();
    for i in 0..30 {
        big_static.push_str(&format!(
                "          text \"Static marketing section paragraph {i} with enough bytes to split\"\n"
            ));
    }
    let src = format!(
        concat!(
            "routes nav\n",
            "  home \"/\" render=build\n",
            "  pricing \"/pricing\" render=build\n",
            "  notfound render=build\n",
            "component App\n",
            "  state annual = false\n",
            "  action follow(url: string)\n",
            "    nav = go(nav, url)\n",
            "  action toggle\n",
            "    annual = !annual\n",
            "  view\n",
            "    column navigationKey=`${{top(nav).id}}` navigate=follow\n",
            "      link href=\"/\"\n        text \"Home\"\n",
            "      link href=\"/pricing\"\n        text \"Pricing\"\n",
            "      if top(nav).name == \"home\"\n",
            "        column\n",
            "{big_static}",
            "      if top(nav).name == \"pricing\"\n",
            "        column\n",
            "          column\n            text \"Pricing Header\"\n",
            "          button press=toggle\n",
            "            text (annual ? \"$39/mo\" : \"$49/mo\")\n",
            "      if top(nav).name == \"notfound\"\n",
            "        text \"404\"\n",
        ),
        big_static = big_static,
    );
    let (_dir, out, built) = build_app(&src);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let pricing = std::fs::read_to_string(out.join("pricing/index.html")).unwrap();
    // zero-request routed plans emit the delivery-free local template
    // and interactive routes below MIN_WAKE_BOOT_BYTES stay 0-RTT inline with coldPatch + keep:1.
    assert!(
        built
            .result
            .get("regions")
            .and_then(|r| r["entries"]["pricing/index.html"]["boot"].as_str())
            .is_none(),
        "small pruned zero-request interactive pricing route must stay 0-RTT inline"
    );
    assert!(
        pricing.contains("coldPatch=true") && pricing.contains("if(row.keep)"),
        "plain patch() on tx_split must wire coldPatch and row.keep handling"
    );
    assert!(
        !pricing.contains("function deliver(")
            && !pricing.contains("function land(")
            && !pricing.contains("function decodeReply(")
            && !pricing.contains("function send(")
            && !pricing.contains("function each("),
        "zero-request routed plan must omit dead delivery and unused each helpers"
    );
    let authored = src.replace(
        "Pricing Header",
        "Pricing /*tx.cold.nav*/ /*tx.region.val*/",
    );
    let (_dir, out, built) = build_app(&authored);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let html = std::fs::read_to_string(out.join("pricing/index.html")).unwrap();
    assert!(html.contains("Pricing /*tx.cold.nav*/ /*tx.region.val*/"));
}

#[test]
fn seeded_tx_request_resource_tx_split_splits_routes() {
    let mut items = String::new();
    for i in 1..=12 {
        let feat = if i <= 3 { "true" } else { "false" };
        items.push_str(&format!(
                "    Item(handle=\"item-{i}\", title=\"Alpine Shell {i}\", price={p}, featured={feat}, desc=\"Technical weatherproof gear item {i} engineered for coastal alpine ascents.\"),\n",
                p = 12000 + i * 500
            ));
    }
    let src = format!(
            concat!(
                "type Item = {{\n",
                "  handle: string,\n",
                "  title: string,\n",
                "  price: number,\n",
                "  featured: bool,\n",
                "  desc: string,\n}}\n",
                "type Cart = {{\n",
                "  qty: number,\n}}\n",
                "fn allItems() -> Item[] = [\n",
                "{items}",
                "]\n",
                "routes nav\n",
                "  home \"/\" render=build\n",
                "  catalog \"/catalog\" render=build\n",
                "  product \"/products/:handle\" render=request\n",
                "  notfound render=build\n",
                "source fetchCart() as shape Cart\n",
                "  url \"https://shop.example/api/cart\"\n",
                "source addCart(handle: string, note: string) as shape Cart\n",
                "  url \"https://shop.example/api/cart/add\"\n",
                "  method \"POST\"\n",
                "  body json\n",
                "component App\n",
                "  state sortAsc = false\n",
                "  state note = \"\"\n",
                "  state syncedQty = -1\n",
                "  resource cart = fetchCart() as shape Cart else empty()\n",
                "  mutation addReply as shape Cart then afterAdd\n",
                "  derive items = allItems()\n",
                "  derive featured = items.filter(p => p.featured)\n",
                "  derive isPdp = top(nav).name == \"product\"\n",
                "  derive active = isPdp ? first(items.filter(p => p.handle == top(nav).params.handle)) : none\n",
                "  derive badgeQty = syncedQty >= 0 ? syncedQty : cart.qty\n",
                "  action follow(url: string)\n",
                "    nav = go(nav, url)\n",
                "  action toggleSort\n",
                "    sortAsc = !sortAsc\n",
                "  action editNote(v: string)\n",
                "    note = v\n",
                "  action add(handle: string)\n",
                "    send addReply = addCart(handle, note)\n",
                "  action afterAdd\n",
                "    match addReply\n",
                "      case some(c)\n",
                "        syncedQty = c.qty\n",
                "      case none\n",
                "        syncedQty = syncedQty\n",
                "  view\n",
                "    column navigationKey=`${{top(nav).id}}` navigate=follow\n",
                "      header\n",
                "        link href=\"/\"\n          text \"Home\"\n",
                "        link href=\"/catalog\"\n          text \"Catalog\"\n",
                "        text `Bag (${{badgeQty}})` testId=\"cart-badge\"\n",
                "      if top(nav).name == \"home\"\n",
                "        column\n",
                "          h1 \"Storefront Home\"\n",
                "          for p in featured key=p.handle\n",
                "            link href=path(\"product\", p.handle)\n",
                "              text p.title\n",
                "      elif top(nav).name == \"catalog\"\n",
                "        column\n",
                "          h1 \"Full Catalog Route\"\n",
                "          button press=toggleSort testId=\"sort-btn\"\n",
                "            text (sortAsc ? \"Sorted Asc\" : \"Featured Order\")\n",
                "          for p in items key=p.handle\n",
                "            column\n",
                "              text p.title\n",
                "              text p.desc\n",
                "      elif isPdp\n",
                "        match active\n",
                "          case some(p)\n",
                "            column\n",
                "              head title=`${{p.title}} — Shop` description=p.desc\n",
                "              h1 p.title testId=\"pdp-title\"\n",
                "              text p.desc testId=\"pdp-desc\"\n",
                "              text \"Product Detail Exclusive Banner\"\n",
                "              input type=\"text\" value=note input=editNote aria-label=\"Gift note\" testId=\"pdp-note\"\n",
                "              button press=add(p.handle) testId=\"add-btn\"\n",
                "                text \"Add To Cart\"\n",
                "          case none\n",
                "            text \"Missing Product\"\n",
                "      else\n",
                "        text \"404\"\n",
            ),
            items = items,
        );
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    std::fs::write(
            dir.path().join("app.json"),
            r#"{"name":"Shop","app":{"id":"test.shop","name":"Shop"},"grants":["net.fetch https://shop.example"]}"#,
        )
        .unwrap();
    std::fs::write(dir.path().join("app.contract"), &src).unwrap();
    let built = crate::build(&crate::Build {
        app: dir.path().into(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    assert!(
        built.result.get("regions").is_some(),
        "mixed build/request + live resource plan must activate tx_split"
    );
    let home = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(
        home.contains("<script type=\"importmap\">")
            && !home.contains("Product Detail Exclusive Banner")
            && !home.contains("Full Catalog Route"),
        "Home document must split sibling PDP and Catalog views out of cold HTML"
    );
    // Home has zero controls itself, yet must retain whole-plan control writer for sibling PDP!
    assert!(
        home.contains("controlEditor") && home.contains("controlPublish"),
        "control-free Home route must carry whole-plan control writer for sibling PDP"
    );
    // Check a generated head/*.html startup request document for /products/item-1
    let head_dir = out.join("head");
    let head_file = std::fs::read_dir(&head_dir)
        .expect("head/*.html generated from cold-URL closure")
        .filter_map(Result::ok)
        .find(|e| e.path().extension().is_some_and(|x| x == "html"))
        .expect("at least one head/*.html")
        .path();
    let head_html = std::fs::read_to_string(&head_file).unwrap();
    assert!(
        head_html.contains("<script type=\"importmap\">"),
        "startup head/*.html must receive importmap and tx_split boot initialization"
    );
    let pdp_js = if let Some(rel) = head_html
        .split("src=\"/")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .filter(|s| s.starts_with("regions/"))
    {
        std::fs::read_to_string(out.join(rel)).unwrap()
    } else {
        head_html.clone()
    };
    assert!(
        pdp_js.contains("const regionViews=new Map(")
            && !pdp_js.contains("Storefront Home")
            && !pdp_js.contains("Full Catalog Route"),
        "PDP cold script (inline or external) must initialize regionViews and omit sibling views"
    );
    std::fs::write(
        dir.path().join("app.contract"),
        src.replace("Storefront Home", ",keep:1}"),
    )
    .unwrap();
    let marker = dir.path().join("marker");
    let built = crate::build(&crate::Build {
        app: dir.path().into(),
        out: marker.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let marked = std::fs::read_to_string(marker.join("index.html")).unwrap();
    let paths = |html: &str| -> serde_json::Value {
        let js = html.split_once("const regionPaths=").unwrap().1;
        serde_json::from_str(js.split_once(",regionCss=").unwrap().0).unwrap()
    };
    assert!(paths(&home).get("home").is_none());
    assert_eq!(paths(&marked), paths(&home));
    // Seeded refusal 1: snapshot (`web.url_states`) plans remain excluded from `tx_split`.
    let compiled = contract::compile(&src).unwrap();
    let plan = crate::plan::Plan::new(&compiled);
    let opts = crate::Build {
        app: dir.path().into(),
        out: dir.path().join("out2"),
        development: false,
        fragment: None,
    };
    let census = crate::census::Census::default();
    assert!(
        !super::check_eligible(&plan, &opts, &census, true, false, false),
        "snapshot builds must remain excluded from tx_split"
    );
    // Seeded refusal 2: an unresolved session helper in a closed module is caught fail-closed.
    let missing = crate::chunk_api::missing_session_helpers(
        "export default $c=>{return controlEditor(1)+kept('k',[],()=>2);}",
        &["kept", "controlEditor", "controlPublish"],
    )
    .unwrap();
    assert_eq!(
        missing,
        vec!["controlEditor".to_string(), "kept".to_string()]
    );
}

#[test]
fn folded_strings_use_inline_script_escaping() {
    for text in ["plain", "-->", "</script>", "a\u{2028}b", "\"\\"] {
        let value = exact_plan::Value::str(text);
        assert_eq!(
            super::js_value(&value).unwrap(),
            crate::resource::quote(text)
        );
    }
}

/// Two pages long enough for a file each. `body` is on the second.
fn two_pages(tab: &str, declarations: &str, state: &str, body: &str) -> String {
    let fill = |page: &str| -> String {
        (0..45)
            .map(|i| format!("        text \"{page} paragraph {i}, long enough for a file.\"\n"))
            .collect()
    };
    format!(
        concat!(
            "{declarations}",
            "routes nav:\n  {tab}home \"/\"\n  {tab}second \"/second\"\n",
            "component App:\n",
            "  derive page = top(nav).name\n",
            "{state}",
            "  action follow(url: string):\n",
            "    nav = go(nav, url)\n",
            "  view:\n",
            "    column navigationKey=`${{top(nav).id}}` navigate=follow:\n",
            "      if page == \"home\":\n",
            "        link \"Second\" href=\"/second\"\n",
            "{home}",
            "      if page == \"second\":\n",
            "        link \"Home\" href=\"/\"\n",
            "{body}",
            "{second}",
        ),
        tab = tab,
        declarations = declarations,
        state = state,
        body = body,
        home = fill("Home"),
        second = fill("Second"),
    )
}

/// The names that a script reads and that neither it nor the browser defines. A read behind
/// `typeof` is safe.
fn undefined_names(script: &str) -> Vec<String> {
    const BROWSER: &str = "AbortController Array Blob Boolean CSS Date Element Error Event \
        Infinity JSON Map Math MouseEvent MutationObserver NaN Node Number Object Promise Request \
        ResizeObserver Set String Symbol TextDecoder URL URLSearchParams WeakMap WeakSet \
        addEventListener cancelAnimationFrame clearTimeout console crypto decodeURIComponent \
        document encodeURIComponent fetch getComputedStyle globalThis history innerHeight \
        innerWidth isFinite location matchMedia navigation navigator parseInt performance \
        queueMicrotask removeEventListener requestAnimationFrame scrollTo scrollX scrollY self \
        setTimeout structuredClone undefined window";
    let allocator = oxc_allocator::Allocator::default();
    let parsed = oxc_parser::Parser::new(&allocator, script, oxc_span::SourceType::mjs()).parse();
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let built = oxc_semantic::SemanticBuilder::new().build(&parsed.program);
    let names = built.semantic.scoping().root_unresolved_references();
    let names = names.iter().map(|(name, _)| name.as_str().to_owned());
    names
        .filter(|name| !BROWSER.split_whitespace().any(|known| known == name))
        .filter(|name| !script.contains(&format!("typeof {name}")))
        .collect()
}

/// A split prints each route from a selection of the app. The selection carries the app's
/// modules, media and control styles, and each document's patch can read all of its rows.
/// Every name that a published script reads is in reach.
#[test]
fn each_split_route_publishes_what_its_view_uses() {
    let manifest = r#"{"app":{"id":"test.store","name":"Store"},"grants":["clipboard.write"]}"#;
    let template = |source: &str| {
        let (dir, built) = crate::tests::build_app(manifest, source, false);
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
        let out = dir.path().join("out");
        let regions = &built.result["regions"];
        let read =
            |file: &str| std::fs::read_to_string(out.join(file.trim_start_matches('/'))).unwrap();
        for (file, entry) in regions["entries"].as_object().unwrap() {
            let script = read(entry["boot"].as_str().unwrap_or(file));
            assert!(
                !script.contains("keep:1") || script.contains("if(row.keep)"),
                "{file} leaves out rows that its patch needs"
            );
            let page = read(file);
            for inline in page.split("<script>").skip(1) {
                let script = inline.split_once("</script>").unwrap().0;
                assert_eq!(undefined_names(script), [""; 0], "{file}");
            }
        }
        for chunk in std::fs::read_dir(out.join("regions")).unwrap() {
            let path = chunk.unwrap().path();
            let script = std::fs::read_to_string(&path).unwrap();
            assert_eq!(undefined_names(&script), [""; 0], "{}", path.display());
        }
        let template = read(regions["templates"]["second"].as_str().unwrap());
        assert!(
            !template.contains("keep:1"),
            "a template must create every row"
        );
        template
    };

    let copy = two_pages(
        "",
        "",
        "  action copy:\n    copyText(\"ABC\")\n",
        "        button \"Copy\" press=copy\n",
    );
    let (dir, denied) = crate::tests::build_app(
        r#"{"app":{"id":"test.store","name":"Store"}}"#,
        &copy,
        false,
    );
    assert!(!dir.path().join("out").exists());
    assert_eq!(denied.findings.len(), 1, "{:?}", denied.findings);
    assert!(denied.findings[0].message.contains("clipboard.write"));
    assert!(denied.findings[0].range.is_some());
    let copy = template(&copy);
    let clipboard = exact_pkg_clipboard::PACKAGE_ID;
    let command = format!(r#"moduleCommand,["{clipboard}","writeText","#);
    assert!(copy.contains(&command), "{copy}");
    let video = template(&two_pages(
        "",
        "",
        "  state playing = false\n  action play:\n    playing = !playing\n",
        "        video src=\"/movie.mp4\" paused=!playing\n        button \"Play\" press=play\n",
    ));
    assert!(video.contains("media:{src:"));
    let material = template(&two_pages(
        "",
        "",
        "  state on = false\n  action toggle:\n    on = !on\n",
        "        button \"Toggle\" press=toggle\n        column backgroundMaterial=(on ? \"glass\" : \"none\"):\n          text \"Bar\"\n",
    ));
    assert!(material.contains("blur(20px) saturate(150%)"));
    let hover = template(&two_pages(
        "",
        "type Window = { pointer: string }\nstyle Tool:\n  :hover:\n    background-color=\"#ff0000\"\n",
        "  resource viewport = exactViewport() as shape Window\n",
        "        text \"Pointer\" color=(viewport.pointer == \"coarse\" ? \"red\" : \"blue\")\n        button \"Tool\" appearance=\"none\" class=Tool\n",
    ));
    assert!(hover.contains("'data-exact-control'"));
    assert!(hover.contains("'data-exact-pointer'"));
    // Restoration and focus both require complete rows.
    template(&two_pages(
        "",
        "",
        "  state saved = 0 persist\n  action save:\n    saved = saved + 1\n",
        "        button \"Save\" press=save\n        text `saved ${saved}`\n",
    ));
    template(&two_pages(
        "",
        "",
        "  state mail = \"\"\n  action edit(v: string):\n    mail = v\n  action jump:\n    focus(\"mail\")\n",
        "        input id=\"mail\" aria-label=\"Mail\" value=mail input=edit\n        button \"Go\" press=jump\n",
    ));
    // With a sum on the page, its derives check their numbers too.
    template(&two_pages(
        "",
        "",
        "",
        "        for word, i in [\"b\", \"a\"] key=word:\n          text `${i + 1}. ${word}`\n",
    ));
    // In tabs a list of numbers can have its own patch, which reads every row.
    template(&two_pages(
        "tab ",
        "",
        "  state count = 0\n  action next:\n    count = count + 1\n",
        "        button \"Next\" press=next\n        column:\n          for i in range(5) key=i:\n            text `row ${i} of ${count}`\n",
    ));
    // With every route under one root, the router names that root, and only the list asks for
    // the scope functions.
    let list = two_pages(
        "",
        "",
        "  state count = 0\n  action next:\n    count = count + 1\n",
        "        button \"Next\" press=next\n        for i in range(5) key=i:\n          text `row ${i} of ${count}`\n",
    );
    template(&list.replace("\n  second", "\n    second"));
    // Rows that show a writable string update through `leaf`, which only their page's view uses.
    let words = two_pages(
        "",
        "",
        "  state word = \"a\"\n  action next:\n    word = word + \"b\"\n",
        "        button \"Next\" press=next\n        for i in range(5) key=i:\n          text word\n",
    );
    for words in [words.replace("\n  second", "\n    second"), words] {
        template(&words);
    }
    // Without a resource, nothing asks which requests a send replaced.
    template(&two_pages(
        "",
        "type Saved = { ok: bool }\nsource save(count: number) -> Saved:\n  url \"https://api.example/save\"\n  method \"POST\"\n  body json\n",
        "  state count = 0\n  mutation liked as shape Saved\n  mutation seen as shape Saved parallel\n  action like:\n    send liked = save(count)\n    count = count + 1\n  action see:\n    send seen = save(count)\n",
        "        button \"Like\" press=like\n        button \"See\" press=see\n        text `${count}`\n",
    ));
    let mut selection = two_pages(
        "tab ",
        "",
        "  state count = 5\n  state selected = 0\n  action next:\n    selected = selected + 1\n",
        "        button \"Next\" press=next\n",
    );
    // A variable range can use the selection patch only outside the route guard.
    selection.push_str("      column:\n        for i in range(count) key=i:\n          text (selected == i ? \"Selected\" : \"Other\")\n");
    assert!(template(&selection).contains("pickRange("));
}

/// A page redraws for a string only where one of its own components takes it.
#[test]
fn a_page_ignores_what_the_components_of_other_pages_read() {
    let mut source = two_pages(
        "tab ",
        "",
        "  state word = \"a\"\n  action next:\n    word = word + \"b\"\n",
        "        button \"Next\" press=next\n        Badge(label=word)\n        Badge(label=\"fixed\")\n",
    );
    source.push_str("      if page == \"home\":\n        for i in range(5) key=i:\n          text word\ncomponent Badge(label: string):\n  view:\n    text label\n");
    let app = r#"{"app":{"id":"test.store","name":"Store"}}"#;
    let (dir, built) = crate::tests::build_app(app, &source, false);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let root_reads_word = |file: &str| {
        let page = std::fs::read_to_string(dir.path().join("out").join(file)).unwrap();
        let root = page.split("kept('n0',k,[").nth(1).unwrap();
        root.split(']')
            .next()
            .unwrap()
            .split(',')
            .any(|v| v == "s0")
    };
    assert!(!root_reads_word("index.html"));
    assert!(root_reads_word("second/index.html"));
}

/// Both pages show the string. Only the second repeats it in a list, so only its rows leave the
/// string to a leaf. The first page redraws for it.
#[test]
fn only_a_page_with_a_list_leaves_a_string_to_a_leaf() {
    let mut source = two_pages(
        "tab ",
        "",
        "  state word = \"a\"\n  action next:\n    word = word + \"b\"\n",
        "        for w in [\"x\", \"y\"] key=w:\n          text word\n",
    );
    source.push_str(
        "      button \"Next\" press=next\n      if page == \"home\":\n        text word\n",
    );
    let publish = |source: &str| {
        let app = r#"{"app":{"id":"test.store","name":"Store"}}"#;
        let (dir, built) = crate::tests::build_app(app, source, false);
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
        let out = dir.path().join("out");
        let read = |path| std::fs::read_to_string(path).unwrap();
        let regions = std::fs::read_dir(out.join("regions")).unwrap();
        (
            read(out.join("index.html")),
            read(out.join("second/index.html")),
            regions
                .map(|file| read(file.unwrap().path()))
                .collect::<String>(),
        )
    };
    let (first, second, _) = publish(&source);
    assert!(first.contains("function leaf("));
    assert!(!first.contains("leaf('n"));
    assert!(second.contains("leaf('n"));

    // Both pages show a row for it, so neither leaves it to a leaf, and the script stays out.
    source.push_str("      text word\n");
    let (first, second, regions) = publish(&source);
    for script in [&first, &second, &regions] {
        assert!(!script.contains("leafInputs"));
    }
    assert!(regions.contains("coldPatch"));

    // Each page has a list of its own, so the row is a leaf on both.
    source.push_str(
        "      if page == \"home\":\n        for i in range(2) key=i:\n          text word\n",
    );
    let (first, second, _) = publish(&source);
    assert!(first.contains("leaf('n") && second.contains("leaf('n"));
}

/// Only the second route shows the resource, and it starts the request on entry.
/// Neither route can show the Idle arm.
#[test]
fn a_split_publishes_a_resource_that_one_route_starts() {
    let source = two_pages(
        "",
        r#"type Item = { name: string }
source fetchItem(id: string) -> Item:
  url "https://shop.example/items/{id}"
"#,
        r#"  resource item = fetchItem("7") when page == "second"
  action retry:
    refresh item
"#,
        r#"        match item:
          Idle:
            text "Not asked yet" testId="idle"
            button "Retry" press=retry
          Pending:
            text "Loading"
          Failed(e):
            text "Failed"
          Ok(x):
            text x.name
"#,
    );
    let manifest =
        r#"{"app":{"id":"test.shop","name":"Shop"},"grants":["net.fetch https://shop.example"]}"#;
    let (dir, built) = crate::tests::build_app(manifest, &source, false);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let regions = &built.result["regions"];
    assert_eq!(regions["single_session"], true);
    let template = |name: &str| regions["templates"][name].as_str().unwrap();
    assert_ne!(template("home"), template("second"));
    let page = std::fs::read_to_string(dir.path().join("out/second/index.html")).unwrap();
    assert!(page.contains("Loading") && !page.contains("Not asked yet"));

    // With no sample for one route, the build cannot rule out the missing sites.
    let incomplete = source.replace(
        "component App:",
        "  empty \"/empty/:slug\" render=build pages=[]\ncomponent App:",
    );
    let (_, refused) = crate::tests::build_app(manifest, &incomplete, false);
    assert_ne!(refused.exit_code, 0);
    let reason = &refused.findings[0].message;
    assert!(
        reason.starts_with("Unaccounted plan items")
            && reason.contains("binding ")
            && reason.contains("handler "),
        "{reason}"
    );
}

#[test]
fn split_routes_keep_the_renderer_and_keys_their_lists_need() {
    let manifest =
        r#"{"app":{"id":"test.shop","name":"Shop"},"grants":["net.fetch https://shop.example"]}"#;
    let fixed = r#"        button "Next" press=next
        column:
          for i in range(5) key=i:
            text `row ${i}`
"#;
    let shop = two_pages(
        "",
        r#"type Item = { id: string, name: string }
type Shop = { name: string }
source items() -> Item[]:
  url "https://shop.example/items"
source shop() -> Shop:
  url "https://shop.example/shop"
source save() -> Shop:
  url "https://shop.example/save"
  method "POST"
"#,
        r#"  resource goods = items()
  resource store = shop()
  mutation saved as shape Shop
  action next:
    send saved = save()
"#,
        fixed,
    ) + r#"      if page == "home":
        text store.name
        for item in goods key=item.id:
          text item.name
"#;
    let plain = two_pages(
        "tab ",
        "",
        "  state count = 0\n  action next:\n    count = count + 1\n",
        fixed,
    );
    let ranges = plain.clone()
        + r#"      if page == "home":
        column:
          for j in range(3) key=j:
            text `item ${j} of ${count}`
"#;
    // Equal keys need distinct occurrences even when the list length is fixed.
    let repeated = ranges.replace("key=j", "key=j % 2");
    let indexed = ranges
        .replace("for j in", "for j, index in")
        .replace("item ${j}", "item ${index}");
    let component = plain.clone()
        + r#"      if page == "home":
        Batch()
        Batch()
component Batch:
  view:
    column:
      for i in range(3) key=i:
        text `item ${i}`
"#;
    for (source, needs_each, cache_keys) in [
        (plain, false, [true, false]),
        (ranges, false, [false, false]),
        (shop, true, [true, true]),
        (repeated, true, [true, true]),
        (indexed, true, [true, true]),
        (component, true, [true, true]),
    ] {
        let (dir, built) = crate::tests::build_app(manifest, &source, false);
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
        let regions = &built.result["regions"];
        assert_eq!(regions["single_session"], true);
        for (file, keyed) in ["index.html", "second/index.html"]
            .into_iter()
            .zip(cache_keys)
        {
            let boot = regions["entries"][file]["boot"].as_str().unwrap_or(file);
            let js =
                std::fs::read_to_string(dir.path().join("out").join(boot.trim_start_matches('/')))
                    .unwrap();
            let kept = js
                .lines()
                .find(|s| s.starts_with("function kept("))
                .unwrap();
            assert_eq!(js.contains("function each("), needs_each, "{file}");
            assert_eq!(kept.contains("id+'|'+key"), keyed, "{file}");
            assert_eq!(js.contains("function scopeRetire("), keyed, "{file}");
        }
    }
}

#[test]
fn split_routes_keep_the_decoders_their_mutations_call() {
    let source = two_pages(
        "",
        r#"source save() -> number[2]:
  url "https://shop.example/array(1)"
  method "POST"
"#,
        r#"  mutation first as shape number[2]
  mutation second as shape number[2]
  action sendFirst:
    send first = save()
  action sendSecond:
    send second = save()
"#,
        r#"        button "Save first" press=sendFirst
        button "Save second" press=sendSecond
"#,
    );
    let manifest =
        r#"{"app":{"id":"test.shop","name":"Shop"},"grants":["net.fetch https://shop.example"]}"#;
    for (src, list) in [
        (source.replace("number[2]", "number"), false),
        (source, true),
    ] {
        let (dir, built) = crate::tests::build_app(manifest, &src, false);
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
        let regions = &built.result["regions"];
        let read = |file: &str| {
            std::fs::read_to_string(dir.path().join("out").join(file.trim_start_matches('/')))
                .unwrap()
        };
        let boot = |file: &str| read(regions["entries"][file]["boot"].as_str().unwrap_or(file));
        let home = boot("index.html");
        let second = boot("second/index.html");
        let template = read(regions["templates"]["second"].as_str().unwrap());
        assert!(!home.contains("function array(") && !home.contains("function scalar("));
        assert!(second.contains("function scalar("));
        assert!(template.contains("regionRegisterMutations("));
        for script in [&second, &template] {
            assert_eq!(
                script.contains("function array("),
                list,
                "array in the URL is data"
            );
        }
        let missing =
            crate::chunk_api::missing_session_helpers(&template, &["array", "scalar", "$max"])
                .unwrap();
        assert!(missing.is_empty(), "unbound decoders {missing:?}");
    }
}
