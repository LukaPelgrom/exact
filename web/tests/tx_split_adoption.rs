use exact_static_web::{build, Build};
use std::path::PathBuf;

#[test]
fn build_tx_split_storefront_fixture() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let app = manifest_dir.join("tests/fixtures/storefront");
    let out = match std::env::var_os("EXACT_TX_SPLIT_OUT") {
        Some(dir) => PathBuf::from(dir),
        None => std::env::temp_dir().join(format!("exact-tx-split-{}", std::process::id())),
    };
    let _ = std::fs::remove_dir_all(&out);
    let built = build(&Build {
        app,
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(
        built.exit_code, 0,
        "storefront build failed: {:?}",
        built.findings
    );

    let about = std::fs::read_to_string(out.join("about/index.html")).unwrap();
    assert!(!about.contains("<script"), "/about must remain zero-script");

    let home = std::fs::read_to_string(out.join("index.html")).unwrap();
    let order = std::fs::read_to_string(out.join("order/index.html")).unwrap();
    assert!(
        home.contains("verifiedRegion") && order.contains("verifiedRegion"),
        "storefront fixture must activate tx_split"
    );
    if std::env::var_os("EXACT_TX_SPLIT_OUT").is_none() {
        let _ = std::fs::remove_dir_all(&out);
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(tag);
    out.extend_from_slice(payload);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn solid_png(w: u32, h: u32) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 3, 0, 0, 0]); // 8-bit indexed palette
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"PLTE", &[0x3b, 0x82, 0xf6]);
    let row_len = 1 + w as usize;
    let raw_len = row_len * h as usize;
    let mut raw = vec![0u8; raw_len];
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in &raw {
        s1 = (s1 + u32::from(b)) % 65_521;
        s2 = (s2 + s1) % 65_521;
    }
    let adler = (s2 << 16) | s1;
    let mut zlib = vec![0x78, 0x01]; // zlib stored deflate header
    let mut offset = 0;
    while offset < raw.len() {
        let take = (raw.len() - offset).min(65_535);
        let last = u8::from(offset + take == raw.len());
        zlib.push(last);
        let len16 = take as u16;
        zlib.extend_from_slice(&len16.to_le_bytes());
        zlib.extend_from_slice(&(!len16).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + take]);
        offset += take;
    }
    zlib.extend_from_slice(&adler.to_be_bytes());
    raw.clear();
    png_chunk(&mut out, b"IDAT", &zlib);
    png_chunk(&mut out, b"IEND", &[]);
    out
}

#[test]
fn build_tx_split_browser_fixtures() {
    let base = match std::env::var_os("EXACT_TX_BROWSER_OUT") {
        Some(dir) => PathBuf::from(dir),
        None => std::env::temp_dir().join(format!("exact-tx-browser-{}", std::process::id())),
    };
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();

    // 1. Mixed render=build (control-free Home) + render=request (PDP + live resource + controlled input + mutation).
    // Every page is under Home here. The storefront has several roots.
    let shop_app = base.join("_src_shop");
    std::fs::create_dir_all(&shop_app).unwrap();
    let mut shop_items = String::new();
    for i in 1..=12 {
        let feat = if i <= 4 { "true" } else { "false" };
        shop_items.push_str(&format!(
            "  Item(handle=\"item-{i}\", title=\"Jacket {i}\", desc=\"Technical alpine shell edition {i}\", price={}, featured={feat}),\n",
            100 + i * 10
        ));
    }
    std::fs::write(
        shop_app.join("app.json"),
        r#"{"name":"Shop","app":{"id":"test.shoptx","name":"Shop"},"grants":["net.fetch https://shop.example"]}"#,
    )
    .unwrap();
    std::fs::write(
        shop_app.join("app.contract"),
        format!(
            concat!(
                "type Item = {{ handle: string, title: string, desc: string, price: number, featured: bool }}\n",
                "type Cart = {{ qty: number, lastNote: string }}\n",
                "fn allItems() -> Item[] = [\n",
                "{items}",
                "]\n",
                "routes nav:\n",
                "  home \"/\" render=build\n",
                "    catalog \"/catalog\" render=build\n",
                "    product \"/products/:handle\" render=request\n",
                "  notfound render=build\n",
                "source fetchCart() -> Cart:\n",
                "  url \"https://shop.example/api/cart\"\n",
                "source addCart(handle: string, note: string) -> Cart:\n",
                "  url \"https://shop.example/api/cart/add\"\n",
                "  method \"POST\"\n",
                "  body json\n",
                "component App:\n",
                "  state sortAsc = false\n",
                "  state note = \"\"\n",
                "  state syncedQty = -1\n",
                "  state lastNote = \"\"\n",
                "  resource cart = fetchCart() as shape Cart else empty()\n",
                "  mutation addReply as shape Cart then afterAdd\n",
                "  derive items = allItems()\n",
                "  derive featured = items.filter(p => p.featured)\n",
                "  derive isPdp = top(nav).name == \"product\"\n",
                "  derive active = isPdp ? first(items.filter(p => p.handle == top(nav).params.handle)) : none\n",
                "  derive badgeQty = syncedQty >= 0 ? syncedQty : cart.qty\n",
                "  action follow(url: string):\n",
                "    nav = go(nav, url)\n",
                "  action toggleSort:\n",
                "    sortAsc = !sortAsc\n",
                "  action editNote(v: string):\n",
                "    note = v\n",
                "  action add(handle: string):\n",
                "    send addReply = addCart(handle, note)\n",
                "  action afterAdd:\n",
                "    match addReply:\n",
                "      case some(c):\n",
                "        syncedQty = c.qty\n",
                "        lastNote = c.lastNote\n",
                "      case none:\n",
                "        syncedQty = syncedQty\n",
                "  view:\n",
                "    column navigationKey=`${{top(nav).id}}` navigate=follow:\n",
                "      header:\n",
                "        link href=\"/\" testId=\"nav-home\":\n          text \"Home\"\n",
                "        link href=\"/catalog\" testId=\"nav-catalog\":\n          text \"Catalog\"\n",
                "        text `Bag (${{badgeQty}})` testId=\"cart-badge\"\n",
                "      for note in [\"ships\", \"returns\"] key=note:\n",
                "        text \"*Free* for members\" markup=\"markdown\"\n",
                "      Listed(names=[\"gift\", \"rush\"]):\n",
                "        text \"*Ask* us\" markup=\"markdown\"\n",
                "      Listed(names=[\"other\"]):\n",
                "        text \"Nothing\"\n",
                "      if top(nav).name == \"home\":\n",
                "        column:\n",
                "          h1 \"Storefront Home\" testId=\"home-heading\"\n",
                "          scroll height=120 testId=\"home-box\":\n",
                "            column:\n",
                "              for i in range(80) key=i:\n",
                "                text `Row ${{i}}`\n",
                "          for p in featured key=p.handle:\n",
                "            link href=path(\"product\", p.handle) testId=`go-${{p.handle}}`:\n",
                "              text p.title\n",
                "      elif top(nav).name == \"catalog\":\n",
                "        column:\n",
                "          h1 \"Full Catalog Route\"\n",
                "          image \"symbol:refresh\" alt=\"Refresh\"\n",
                "          button press=toggleSort testId=\"sort-btn\":\n",
                "            text (sortAsc ? \"Sorted Asc\" : \"Featured Order\")\n",
                "          for p in items key=p.handle:\n",
                "            column:\n",
                "              text p.title\n",
                "              text p.desc\n",
                "      elif isPdp:\n",
                "        match active:\n",
                "          case some(p):\n",
                "            column:\n",
                "              head title=`${{p.title}} — Shop` description=p.desc\n",
                "              h1 p.title testId=\"pdp-title\"\n",
                "              text p.desc testId=\"pdp-desc\"\n",
                "              link href=\"/products/item-2\" testId=\"go-item-2\":\n",
                "                text \"See Jacket 2\"\n",
                "              input type=\"text\" value=note input=editNote aria-label=\"Gift note\" testId=\"pdp-note\"\n",
                "              button press=add(p.handle) testId=\"add-btn\":\n",
                "                text \"Add To Cart\"\n",
                "              text lastNote testId=\"last-note\"\n",
                "          case none:\n",
                "            text \"Missing Product\"\n",
                "      else:\n",
                "        text \"404\"\n",
                "component Listed(names: string[]):\n",
                "  slot\n",
                "  view:\n",
                "    column:\n",
                "      for name in names key=name:\n",
                "        text name\n",
                "        children\n",
                "        children\n",
            ),
            items = shop_items,
        ),
    )
    .unwrap();
    let r1 = build(&Build {
        app: shop_app,
        out: base.join("shop"),
        development: false,
        fragment: None,
    });
    assert_eq!(r1.exit_code, 0, "shop build failed: {:?}", r1.findings);

    // 2. Dynamic fresh-mount board (/D2: scalar leaf elision, fresh patch, SVG, disabled).
    let board_app = base.join("_src_board");
    std::fs::create_dir_all(&board_app).unwrap();
    let pad: String = (0..45).map(|i| format!("      text \"M{i}\"\n")).collect();
    let rows_src: String = (0..100)
        .map(|i| {
            format!(
                "Task(id=\"t{i}\", title=\"Task {i}\", locked={})",
                i % 2 == 1
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    std::fs::write(
        board_app.join("app.json"),
        r#"{"name":"Board","app":{"id":"test.boardtx","name":"Board"}}"#,
    )
    .unwrap();
    std::fs::write(
        board_app.join("app.contract"),
        format!(
            concat!(
                "type Task = {{ id: string, title: string, locked: bool }}\n\n",
                "fn seedTasks() -> Task[] = [{rows}]\n\n",
                "component App:\n",
                "  state limit: number = 0\n",
                "  state query: string = \"\"\n",
                "  derive all = seedTasks()\n",
                "  derive shown = all.filter(t => query == \"\" || t.title.includes(query)).slice(0, limit)\n",
                "  action setLimit(n: number):\n",
                "    limit = n\n",
                "  action setQuery(v: string):\n",
                "    query = v\n",
                "  view:\n",
                "    column:\n",
                "{pad}",
                "      input type=\"text\" value=query input=setQuery aria-label=\"Query\" testId=\"q-input\"\n",
                "      button press=setLimit(100) testId=\"expand-100\":\n        text \"Show 100\"\n",
                "      button press=setLimit(0) testId=\"clear-rows\":\n        text \"Clear\"\n",
                "      column testId=\"row-list\":\n",
                "        for t in shown key=t.id:\n",
                "          row testId=`row-${{t.id}}`:\n",
                "            svg viewBox=\"0 0 10 10\" width=10 height=10:\n",
                "              circle cx=5 cy=5 r=4\n",
                "            text t.title\n",
                "            button press=setLimit(5) disabled=t.locked testId=`btn-${{t.id}}`:\n",
                "              text (t.locked ? \"Locked\" : \"Open\")\n",
            ),
            rows = rows_src,
            pad = pad,
        ),
    )
    .unwrap();
    let r2 = build(&Build {
        app: board_app,
        out: base.join("board"),
        development: false,
        fragment: None,
    });
    assert_eq!(r2.exit_code, 0, "board build failed: {:?}", r2.findings);

    // 3. Intrinsic <img> geometry preservation fixture with real 120x80 PNG (3:2 ratio).
    let imgs_app = base.join("_src_imgs");
    std::fs::create_dir_all(imgs_app.join("assets")).unwrap();
    std::fs::write(imgs_app.join("assets/photo.png"), solid_png(120, 80)).unwrap();
    std::fs::write(
        imgs_app.join("app.json"),
        r#"{"name":"Imgs","app":{"id":"test.imgstx","name":"Imgs"}}"#,
    )
    .unwrap();
    std::fs::write(
        imgs_app.join("app.contract"),
        concat!(
            "component App:\n",
            "  view:\n",
            "    column width=300 align-items=\"flex-start\":\n",
            "      image \"/assets/photo.png\" alt=\"Square\" testId=\"img-sq\" width=\"100%\" aspect-ratio=\"1 / 1\" display=\"block\"\n",
            "      image \"/assets/photo.png\" alt=\"Fluid\" testId=\"img-fluid\" width=\"100%\" display=\"block\"\n",
            "      image \"/assets/photo.png\" alt=\"FixedW\" testId=\"img-w\" width=96 object-fit=\"contain\" display=\"block\"\n",
            "      image \"/assets/photo.png\" alt=\"FixedH\" testId=\"img-h\" height=48 display=\"block\"\n",
            "      image \"/assets/photo.png\" alt=\"Both\" testId=\"img-both\" width=200 height=100 display=\"block\"\n",
        ),
    )
    .unwrap();
    let r3 = build(&Build {
        app: imgs_app,
        out: base.join("imgs"),
        development: false,
        fragment: None,
    });
    assert_eq!(r3.exit_code, 0, "imgs build failed: {:?}", r3.findings);

    // A single box and two private rows inside static wrappers on sleeping pages.
    let boxes_app = base.join("_src_boxes");
    std::fs::create_dir_all(&boxes_app).unwrap();
    let pad: String = (0..45)
        .map(|i| format!("        text \"Paragraph {i}, long enough for a file of its own.\"\n"))
        .collect();
    std::fs::write(
        boxes_app.join("app.json"),
        r#"{"name":"Boxes","app":{"id":"test.boxestx","name":"Boxes"}}"#,
    )
    .unwrap();
    std::fs::write(
        boxes_app.join("app.contract"),
        [
            "routes nav:\n",
            "  home \"/\"\n",
            "  secret \"/secret\"\n",
            "  other \"/other\"\n",
            "component App:\n",
            "  state total = 0\n",
            "  action count:\n",
            "    total = total + 1\n",
            "  action follow(url: string):\n",
            "    nav = go(nav, url)\n",
            "  view:\n",
            "    column navigationKey=`${top(nav).id}` navigate=follow:\n",
            "      if top(nav).name == \"home\":\n",
            "        link \"Secret\" href=\"/secret\"\n",
            "        link \"Other\" href=\"/other\"\n",
            "        column:\n",
            "          scroll height=200 testId=\"home\":\n",
            "            column:\n",
            "              for i in range(80) key=i:\n",
            "                text `Row ${i}`\n",
            // A component used twice is compiled once. Its text changes inside a static block.
            "        button \"Count\" press=count testId=\"count\"\n",
            "        column:\n",
            "          Pane(id=\"pane-a\", total=total)\n",
            "          Pane(id=\"pane-b\", total=total)\n",
            &pad,
            "      if top(nav).name == \"secret\":\n",
            "        link \"Home\" href=\"/\"\n",
            "        link \"Other\" href=\"/other\"\n",
            "        input type=\"password\" autocomplete=\"new-password\" aria-label=\"Secret\"\n",
            "        column:\n",
            "          column:\n",
            "            for name in [\"a\", \"b\"] key=name:\n",
            "              scroll height=200 testId=name:\n",
            "                column:\n",
            "                  for i in range(80) key=i:\n",
            "                    text `Row ${i}`\n",
            &pad,
            "      if top(nav).name == \"other\":\n",
            "        text#other \"Other\"\n",
            &pad,
            "component Pane:\n",
            "  props:\n",
            "    id: string\n",
            "    total: number\n",
            "  view:\n",
            "    column height=100 overflow-y=\"auto\" testId=id:\n",
            "      text `Total ${total}`\n",
            "      for i in range(40) key=i:\n",
            "        text `Line ${i}`\n",
        ]
        .concat(),
    )
    .unwrap();
    let r4 = build(&Build {
        app: boxes_app,
        out: base.join("boxes"),
        development: false,
        fragment: None,
    });
    assert_eq!(r4.exit_code, 0, "boxes build failed: {:?}", r4.findings);

    let lists = base.join("_src_lists");
    std::fs::create_dir_all(&lists).unwrap();
    std::fs::write(
        lists.join("app.json"),
        r#"{"app":{"id":"test.lists","name":"Lists"}}"#,
    )
    .unwrap();
    let source = format!(
        r#"routes nav:
  tab home "/"
  tab second "/second"
component App:
  state reverse = false
  action swap:
    reverse = !reverse
  action follow(url: string):
    nav = go(nav, url)
  view:
    column navigationKey=`${{top(nav).id}}` navigate=follow:
      if top(nav).name == "home":
        button "Reverse" press=swap
        for n in (reverse ? [2, 1, 1] : [1, 1, 2]) key=n:
          column:
            text `Item ${{n}}`
            input aria-label=`Entry ${{n}}`
{pad}      if top(nav).name == "second":
        link "Home" href="/"
        column:
          for i in range(5) key=i:
            text `row ${{i}}`
{pad}"#
    );
    std::fs::write(lists.join("app.contract"), source).unwrap();
    let built = build(&Build {
        app: lists,
        out: base.join("lists"),
        development: false,
        fragment: None,
    });
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    assert_eq!(built.result["regions"]["single_session"], true);

    let visits = base.join("_src_visits");
    std::fs::create_dir_all(&visits).unwrap();
    std::fs::write(
        visits.join("app.json"),
        r#"{"name":"Visits","app":{"id":"test.visits","name":"Visits"}}"#,
    )
    .unwrap();
    let source = r#"routes nav:
  tab home "/":
    a "/a"
    b "/b"
  tab away "/away"
  notfound render=build
component App:
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=`${top(nav).id}` navigate=follow:
      link "Home" href="/"
      link "B" href="/b"
      for visit in stack(nav) key=visit.id:
        column navigationKey=`${visit.id}`:
          scroll height=180 testId=`box-${visit.name}`:
            column:
              for i in range(80) key=i:
                text `Row ${i}`
"#;
    let pages: String = ["home", "a", "b"]
        .map(|name| {
            format!("      if top(nav).name == \"{name}\":\n        h1#{name} \"{name}\"\n{pad}")
        })
        .concat();
    std::fs::write(visits.join("app.contract"), source.to_owned() + &pages).unwrap();
    let built = build(&Build {
        app: visits,
        out: base.join("visits"),
        development: false,
        fragment: None,
    });
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);

    // Without a scroll box, the browser alone places the window of the next page.
    let pages = base.join("_src_pages");
    std::fs::create_dir_all(&pages).unwrap();
    std::fs::write(
        pages.join("app.json"),
        r#"{"name":"Pages","app":{"id":"test.pages","name":"Pages"}}"#,
    )
    .unwrap();
    let source = r#"routes nav:
  home "/"
  second "/second"
component App:
  state added = false
  action add():
    added = true
  action follow(url: string):
    nav = go(nav, url)
  view:
    column navigationKey=`${top(nav).id}` navigate=follow:
      if added:
        link "Cart" href="/second#cart"
      column:
        column:
          link "Second" href="/second"
          link "End" href="/second#end"
      column testId="shared":
        text "One"
        text "Two"
"#;
    let views = format!(
        "      if top(nav).name == \"home\":\n        text#home \"Home\"\n{pad}      \
         if top(nav).name == \"second\":\n        text#second \"Second\"\n        \
         button \"Add\" press=add testId=\"add\"\n        \
         for item in (added ? [\"In cart\"] : []) key=item:\n          text item\n        \
         column:\n          for label in [\"Home\", \"Start over\"] key=label:\n            \
         link label href=\"/\"\n{pad}        \
         text#end \"End\"\n{pad}"
    );
    std::fs::write(pages.join("app.contract"), source.to_owned() + &views).unwrap();
    let built = build(&Build {
        app: pages,
        out: base.join("pages"),
        development: false,
        fragment: None,
    });
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);

    // Without a `for`, only the use tells the boxes of a component compiled once apart.
    let panes = base.join("_src_panes");
    std::fs::create_dir_all(&panes).unwrap();
    std::fs::write(
        panes.join("app.json"),
        r#"{"name":"Panes","app":{"id":"test.panes","name":"Panes"}}"#,
    )
    .unwrap();
    let source = r#"routes nav:
  home "/"
  other "/other"
component App:
  state total = 0
  action count(key: string):
    total = total + 1
  action follow(url: string):
    nav = go(nav, url)
  view:
    column navigationKey=`${top(nav).id}` navigate=follow keycapture=count:
      if top(nav).name == "other":
        text#other "Other"
"#;
    let lines: String = (0..40)
        .map(|i| format!("      text \"Line {i}\"\n"))
        .collect();
    let views = format!(
        "{pad}      if top(nav).name == \"home\":\n        link \"Other\" href=\"/other\"\n        \
         Pane(id=\"pane-a\", total=total)\n        Pane(id=\"pane-b\", total=total)\n{pad}\
         component Pane:\n  props:\n    id: string\n    total: number\n  view:\n    \
         column height=100 overflow-y=\"auto\" testId=id:\n      text `Total ${{total}}`\n{lines}"
    );
    std::fs::write(panes.join("app.contract"), source.to_owned() + &views).unwrap();
    let built = build(&Build {
        app: panes,
        out: base.join("panes"),
        development: false,
        fragment: None,
    });
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    // No visit has a frame here, so no file reads one.
    for file in std::fs::read_dir(base.join("panes/regions")).unwrap() {
        let js = std::fs::read_to_string(file.unwrap().path()).unwrap();
        assert!(!js.contains("row.attrs?.['data-route-frame']"));
    }

    // 4. One page has the keyed list that needs leaf updates. The other shows the same string
    // without one: in alike columns beside a component, below a list whose role changes, and in a
    // text that both pages show.
    let list = concat!(
        "        for w in [\"x\", \"y\"] key=w:\n",
        "          text word testId=\"listed\"\n",
    );
    let pages = [
        (
            "columns",
            list,
            concat!(
                "        row:\n",
                "          column:\n",
                "            Badge(label=word)\n",
                "            button word press=next testId=\"next\"\n",
                "          column:\n",
                "            Badge(label=word)\n",
                "            button word press=next testId=\"next\"\n",
            ),
            "",
        ),
        (
            "grouped",
            list,
            concat!(
                "        button \"Next\" press=next testId=\"next\"\n",
                "        button \"Turn\" press=turn testId=\"turn\"\n",
                "        list listStyle=\"plain\" role=(on ? \"list\" : \"group\"):\n",
                "          section:\n",
                "            text word testId=\"word\"\n",
                "            text \"Other\"\n",
            ),
            "",
        ),
        (
            "shared",
            "",
            list,
            concat!(
                "      button \"Next\" press=next testId=\"next\"\n",
                "      text word testId=\"word\"\n",
            ),
        ),
    ];
    for (name, home, view, both) in pages {
        let app = base.join(format!("_src_{name}"));
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(
            app.join("app.json"),
            format!(r#"{{"name":"Words","app":{{"id":"test.{name}tx","name":"Words"}}}}"#),
        )
        .unwrap();
        std::fs::write(
            app.join("app.contract"),
            format!(
                concat!(
                    "routes nav:\n",
                    "  tab home \"/\"\n",
                    "  tab second \"/second\"\n\n",
                    "component App:\n",
                    "  state word = \"a\"\n",
                    "  state on = false\n",
                    "  action next:\n",
                    "    word = `${{word}}b`\n",
                    "  action turn:\n",
                    "    on = !on\n",
                    "  action follow(url: string):\n",
                    "    nav = go(nav, url)\n",
                    "  view:\n",
                    "    column navigationKey=`${{top(nav).id}}` navigate=follow:\n",
                    "      link \"Second\" href=\"/second\" testId=\"second\"\n",
                    "      if top(nav).name == \"home\":\n",
                    "{home}",
                    "{pad}",
                    "      if top(nav).name == \"second\":\n",
                    "        text \"Second page\" testId=\"opened\"\n",
                    "{view}",
                    "{pad}",
                    "{both}",
                    "component Badge(label: string):\n",
                    "  view:\n",
                    "    text label testId=\"word\"\n",
                ),
                pad = pad,
                home = home,
                view = view,
                both = both,
            ),
        )
        .unwrap();
        let built = build(&Build {
            app,
            out: base.join(name),
            development: false,
            fragment: None,
        });
        assert_eq!(
            built.exit_code, 0,
            "{name} build failed: {:?}",
            built.findings
        );
        assert!(
            base.join(name).join("regions").exists(),
            "{name} must be split"
        );
        // No row of `shared` updates a leaf, so its pages can wait to load their script.
        let home = std::fs::read_to_string(base.join(name).join("index.html")).unwrap();
        assert_eq!(home.contains("leafInputs"), name != "shared", "{name}");
        assert_eq!(home.contains("wake()"), name == "shared", "{name}");
    }

    if std::env::var_os("EXACT_TX_BROWSER_OUT").is_none() {
        let _ = std::fs::remove_dir_all(&base);
    }
}
