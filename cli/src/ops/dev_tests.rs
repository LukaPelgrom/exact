use super::*;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpStream};

fn temp_dir(tag: &str) -> PathBuf {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("exact3-dev-{tag}-{}-{now}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn dev_products_stay_out_of_gate_inputs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let runner = MacosRunner::new(root.join("apps/hello"));
    assert_eq!(
        runner.cache_dir,
        root.join("target/dev-macos/apps/hello/host")
    );
    let nested = root.join("apps/group/hello");
    assert_ne!(runner.cache_dir, dev_cache(&nested, "dev-macos"));
    let external = Path::new("other/apps/hello");
    assert_eq!(
        dev_cache(external, "dev-web"),
        external.join(".exact/dev-web")
    );
}

pub(super) fn replace_preserving_time(staged: &Path, path: &Path) {
    let before = fs::metadata(path).unwrap();
    let time = before.modified().unwrap();
    assert_eq!(before.len(), fs::metadata(staged).unwrap().len());
    fs::File::options()
        .write(true)
        .open(staged)
        .unwrap()
        .set_modified(time)
        .unwrap();
    fs::rename(staged, path).unwrap();
    assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), time);
}

pub(super) fn http_get(port: u16, path: &str) -> (u16, String, String) {
    http_request(
        TcpStream::connect(("127.0.0.1", port)).unwrap(),
        "GET",
        path,
        "",
    )
}

pub(super) fn http_request(
    mut stream: TcpStream,
    method: &str,
    path: &str,
    headers: &str,
) -> (u16, String, String) {
    let port = stream.peer_addr().unwrap().port();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n{headers}\r\n"
    )
    .unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status: u16 = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    (status, head.to_string(), body.to_string())
}

const SAMPLE_MANIFEST: &str =
    r#"{"name":"Example","app":{"id":"com.exact.example","name":"Example"}}"#;

const SAMPLE_APP: &str = r#"component Example
  view
    text "Hello dev" testId="greeting"
"#;

const ROUTED_APP: &str = r#"routes nav:
  home "/" render=build:
    about "/about" render=build
    item "/items/:id"
  notfound render=build
  redirect "/old/:id" -> item
  redirect "/info" -> about
  redirect "/about/index.html" -> home

component Example:
  view:
    main:
      if top(nav).name == "home":
        text "Home screen"
      elif top(nav).name == "about":
        text "About screen"
      elif top(nav).name == "item":
        text "Item detail"
      else:
        text "Not found"
"#;

#[test]
fn dev_refuses_missing_app_contract() {
    let dir = temp_dir("no-app");
    let env = crate::run(&["dev".into(), "--once".into()], &dir);
    assert_eq!(env.verdict, Verdict::Usage);
    assert_eq!(env.findings[0].id, "dev.no-app");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dev_refuses_pick_with_once_or_web() {
    let dir = temp_dir("pick-refused");
    fs::write(dir.join("app.contract"), SAMPLE_APP).unwrap();
    fs::write(dir.join("app.json"), SAMPLE_MANIFEST).unwrap();

    let env_once = crate::run(&["dev".into(), "--once".into(), "--pick".into()], &dir);
    assert_eq!(env_once.verdict, Verdict::Environment);
    assert_eq!(env_once.findings[0].id, "dev.refused");

    let env_web = crate::run(
        &["dev".into(), "web".into(), "--pick".into(), "--once".into()],
        &dir,
    );
    assert_eq!(env_web.verdict, Verdict::Environment);
    assert_eq!(env_web.findings[0].id, "dev.refused");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dev_once_builds_and_returns_valid_envelope() {
    let dir = temp_dir("once");
    fs::write(dir.join("app.contract"), SAMPLE_APP).unwrap();
    fs::write(dir.join("app.json"), SAMPLE_MANIFEST).unwrap();
    let env = crate::run(&["dev".into(), "--once".into()], &dir);
    assert_eq!(env.verdict, Verdict::Pass, "{:#?}", env.findings);
    assert_eq!(env.result["url"], Value::Null);
    assert_eq!(env.result["rebuilds"], json!(1));
    assert_eq!(env.result["interactive"], json!(false));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dev_server_serves_pages_routes_redirects_404_and_reload_script() {
    let dir = temp_dir("routes");
    fs::write(dir.join("app.contract"), ROUTED_APP).unwrap();
    fs::write(dir.join("app.json"), SAMPLE_MANIFEST).unwrap();
    let mut server = DevServer::bind(dir.clone(), Some(0), false).unwrap();
    let built = server.rebuild();
    assert!(built.passed, "{}", built.summary);

    let port = server.port();
    let (status, _, version1) = http_get(port, "/__exact_dev/version");
    assert_eq!(status, 200);
    assert_eq!(version1, built.revision);

    let (status, _, root_html) = http_get(port, "/");
    assert_eq!(status, 200);
    assert!(root_html.contains(&format!("/__exact_dev/version?{version1}")));

    let (status, _, item_html) = http_get(port, "/items/42");
    assert_eq!(status, 200);
    assert!(item_html.contains("/__exact_dev/version"));

    for (from, status, to) in [
        ("/%61%62%6F%75%74", 308, "/about"),
        ("/info", 302, "/about"),
        ("/about/index.html", 302, "/"),
        ("/old/red%20bag?q=2", 302, "/items/red%20bag?q=2"),
    ] {
        let (actual, headers, _) = http_get(port, from);
        assert_eq!(actual, status);
        assert!(headers
            .lines()
            .any(|line| line == format!("Location: {to}")));
    }

    let (status, _, not_found_html) = http_get(port, "/does/not/exist");
    assert_eq!(status, 404);
    assert!(not_found_html.contains("/__exact_dev/version"));

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dev_server_finishes_development_scripts_across_a_rebuild() {
    let app = tempfile::tempdir().unwrap();
    fs::write(app.path().join("app.json"), SAMPLE_MANIFEST).unwrap();
    let entry = app.path().join("app.contract");
    let mut server = DevServer::bind(app.path().into(), Some(0), false).unwrap();
    let port = server.port();
    let publish = |server: &mut DevServer, suffix: &str| {
        let rows = format!("      text \"Row{suffix}\"\n").repeat(800);
        fs::write(&entry, format!("{ROUTED_APP}{rows}")).unwrap();
        let built = server.rebuild();
        assert!(built.passed, "{}", built.summary);
        let (status, _, html) = http_get(port, "/about");
        assert_eq!(status, 200);
        let paths: Vec<_> = html
            .split(r#" src="/regions/"#)
            .skip(1)
            .map(|s| format!("/regions/{}", s.split_once('"').unwrap().0))
            .collect();
        assert_eq!(paths.len(), 3);
        paths
    };
    let first = publish(&mut server, "");
    let second = publish(&mut server, "s");
    // The first document reaches its script tags after the new routes take effect.
    let read = |path: &str| {
        let (status, headers, script) = http_get(port, path);
        assert_eq!(status, 200);
        assert!(headers.contains("text/javascript"));
        let digest = exact_static_web::chunk_api::digest(script.as_bytes());
        assert_eq!(path, format!("/regions/{digest}.js"));
        script
    };
    assert!(read(&first[0]).contains("exactInspector="));
    assert!(read(&first[1]).contains("r.sessionHost="));
    assert!(read(&first[2]).contains("location.reload()"));

    fs::write(&entry, "component").unwrap();
    assert!(!server.rebuild().passed);
    assert_eq!(http_get(port, "/about").0, 500);
    for path in first.iter().chain(&second) {
        read(path);
    }

    publish(&mut server, " 3");
    assert_eq!(first[2], second[2]);
    for old in &first[..2] {
        assert_eq!(http_get(port, old).0, 404);
    }
    for current in second {
        read(&current);
    }
}

#[test]
fn dev_server_serves_root_files_before_a_parameter_route() {
    let dir = tempfile::tempdir().unwrap();
    let app = r#"use dismiss from "@exact/keyboard"

routes nav:
  home "/" render=build
  item "/:id"
  notfound render=build

component Example:
  action hide:
    dismiss()
  view:
    main:
      if top(nav).name == "item":
        text "Item detail"
      else:
        text "Home screen"
      button "Dismiss" press=hide
"#;
    fs::write(dir.path().join("app.contract"), app).unwrap();
    fs::write(
        dir.path().join("app.json"),
        r#"{"app":{"id":"com.exact.example","name":"Example"},"packages":["@exact/keyboard"]}"#,
    )
    .unwrap();
    let mut server = DevServer::bind(dir.path().to_owned(), Some(0), false).unwrap();
    let built = server.rebuild();
    assert!(built.passed, "{}", built.summary);

    let get = |path: &str, mime: &str| {
        let (status, headers, body) = http_get(server.port(), path);
        assert_eq!(status, 200, "{path}");
        assert!(headers.contains(mime), "{path}: {headers}");
        body
    };
    for path in ["/routes.json", "/%72outes.json?v=1"] {
        let body = get(path, "application/json");
        let routes: Vec<Value> = serde_json::from_str(&body).unwrap();
        assert!(routes.iter().any(|row| row["pattern"] == "/:id"), "{path}");
    }
    for path in ["/exact-modules.mjs", "/exact-pkg/keyboard/keyboard.mjs"] {
        assert!(!get(path, "text/javascript").is_empty(), "{path}");
    }
    for path in [
        "/42",
        "/missing.mjs",
        "/exact-pkg%2Fkeyboard%2Fkeyboard.mjs",
        "/index.html",
        "/INDEX.HTML",
    ] {
        assert!(get(path, "text/html").contains(">Item detail<"), "{path}");
    }
}

#[test]
fn dev_server_decodes_an_asset_path() {
    let dir = temp_dir("encoded-asset");
    fs::create_dir(dir.join("assets")).unwrap();
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#;
    fs::write(dir.join("assets/café + tea.svg"), svg).unwrap();
    fs::write(
        dir.join("app.contract"),
        "component Example:\n  view:\n    image \"assets/café + tea.svg?v=1\" alt=\"Drinks\"\n",
    )
    .unwrap();
    fs::write(dir.join("app.json"), SAMPLE_MANIFEST).unwrap();
    let mut server = DevServer::bind(dir.clone(), Some(0), false).unwrap();
    let built = server.rebuild();
    assert!(built.passed, "{}", built.summary);

    let port = server.port();
    let (_, _, html) = http_get(port, "/");
    let start = html.find("/assets/").unwrap();
    let (src, _) = html[start..].split_once('"').unwrap();
    let path = exact_location::url::canonical(src);
    let (status, _, body) = http_get(port, &path);
    assert_eq!((status, body.as_str()), (200, svg), "{path}");
    let twice = path.replace("%20", "%2520");
    assert_eq!(http_get(port, &twice).0, 404, "{twice}");

    // Both paths would serve the existing home page if parent segments were allowed.
    for invalid in ["/assets/%2e%2e/index.html", "/assets%2f..%2findex.html"] {
        assert_eq!(http_get(port, invalid).0, 404, "{invalid}");
    }

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dev_server_advances_version_on_error_and_recovers_on_fix() {
    let dir = temp_dir("error-recover");
    fs::write(dir.join("app.contract"), SAMPLE_APP).unwrap();
    fs::write(dir.join("app.json"), SAMPLE_MANIFEST).unwrap();
    let mut server = DevServer::bind(dir.clone(), Some(0), false).unwrap();
    let ok1 = server.rebuild();
    assert!(ok1.passed, "{}", ok1.summary);

    // Introduce a compile error and verify revision advances and 500 error page serves with reload hook.
    fs::write(
        dir.join("app.contract"),
        "component Broken\n  view\n    unknown_tag\n",
    )
    .unwrap();
    let fail = server.rebuild();
    assert!(!fail.passed);
    assert_ne!(fail.revision, ok1.revision);

    let (status, _, err_body) = http_get(server.port(), "/");
    assert_eq!(status, 500);
    assert!(err_body.contains("Exact dev: build failed"));
    assert!(err_body.contains(&format!("/__exact_dev/version?{}", fail.revision)));

    let previous = format!("/__exact_dev/version?{}", ok1.revision);
    let (_, _, ver_fail) = http_get(server.port(), &previous);
    assert_eq!(ver_fail, fail.revision);

    // Repair the file and verify the server recovers with a third revision.
    fs::write(dir.join("app.contract"), SAMPLE_APP).unwrap();
    let ok2 = server.rebuild();
    assert!(ok2.passed, "{}", ok2.summary);
    assert_ne!(ok2.revision, fail.revision);

    let (status, _, ok_body) = http_get(server.port(), "/");
    assert_eq!(status, 200);
    assert!(ok_body.contains(&format!("/__exact_dev/version?{}", ok2.revision)));

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dev_watch_detects_edits_and_new_optional_files() {
    let dir = temp_dir("watch");
    fs::write(dir.join("app.contract"), SAMPLE_APP).unwrap();
    let mut inputs = InputWatch::new(&dir);
    let mut builds = 0;
    inputs.rebuild(true, |_| {
        builds += 1;
        if builds == 1 {
            // Adding an optional input during a manual build needs one follow-up.
            fs::write(dir.join("app.json"), SAMPLE_MANIFEST).unwrap();
        }
    });
    assert_eq!(builds, 2);

    let mut server = DevServer::bind(dir.clone(), Some(0), false).unwrap();
    let mut publications = Vec::new();
    fs::create_dir_all(dir.join("components/strings")).unwrap();
    inputs.rebuild(false, |_| panic!("unrelated empty directory rebuilt"));

    let locales = dir.join("strings");
    fs::create_dir(&locales).unwrap();
    inputs.rebuild(false, |_| publications.push(server.rebuild()));
    fs::remove_dir(locales).unwrap();
    inputs.rebuild(false, |_| publications.push(server.rebuild()));
    assert_eq!(publications.len(), 2);
    assert!(!publications[0].passed);
    assert!(publications[0].summary.contains("strings/en.json"));
    assert!(publications[1].passed, "{}", publications[1].summary);
    drop(server);

    fs::create_dir_all(dir.join(".exact/dev-web")).unwrap();
    let staged = dir.join(".exact/dev-web/marker");
    fs::write(&staged, SAMPLE_MANIFEST.replace("Example", "Updated")).unwrap();
    inputs.rebuild(false, |_| panic!("build output triggered a reload"));

    let path = dir.join("app.json");
    replace_preserving_time(&staged, &path);
    inputs.rebuild(false, |_| builds += 1);
    assert_eq!(builds, 3);

    fs::remove_file(dir.join("app.json")).unwrap();
    let before = builds;
    inputs.rebuild(false, |_| builds += 1);
    assert_eq!(builds, before + 1);

    let _ = fs::remove_dir_all(&dir);
}

fn request_status(port: u16, raw: &[u8]) -> u16 {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let _ = stream.write_all(raw);
    let mut resp = String::new();
    let _ = stream.read_to_string(&mut resp);
    resp.lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

#[test]
fn dev_server_enforces_host_origin_line_bounds_symlinks_and_concurrency() {
    let dir = temp_dir("hardened");
    fs::write(dir.join("app.contract"), SAMPLE_APP).unwrap();
    fs::write(dir.join("app.json"), SAMPLE_MANIFEST).unwrap();
    let mut server = DevServer::bind(dir.clone(), Some(0), false).unwrap();
    let built = server.rebuild();
    assert!(built.passed, "{}", built.summary);
    let port = server.port();

    let send_raw = |raw: &[u8]| request_status(port, raw);

    // 1. DNS-rebinding Host and cross-origin Origin headers are refused with 403.
    assert_eq!(
        send_raw(format!("GET / HTTP/1.1\r\nHost: evil.example:{port}\r\n\r\n").as_bytes()),
        403
    );
    assert_eq!(
        send_raw(
            format!(
                "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://evil.example\r\n\r\n"
            )
            .as_bytes()
        ),
        403
    );
    assert_eq!(send_raw(b"GET / HTTP/1.1\r\n\r\n"), 400);

    // 2. Oversized header line without newline is bounded and refused with 431.
    let mut huge = b"GET /".to_vec();
    huge.resize(16 * 1024, b'a');
    assert_eq!(send_raw(&huge), 431);

    // 3. Symlink inside gen-N pointing outside is refused (404).
    #[cfg(unix)]
    {
        let outside = dir.join("secret.txt");
        fs::write(&outside, "secret-data").unwrap();
        let gen1 = fs::read_dir(dir.join(".exact/dev-web"))
            .unwrap()
            .flatten()
            .map(|e| e.path().join("gen-1"))
            .find(|p| p.is_dir())
            .unwrap();
        std::os::unix::fs::symlink(&outside, gen1.join("leak.txt")).unwrap();
        let (status, _, body) = http_get(port, "/leak.txt");
        assert_eq!(status, 404);
        assert!(!body.contains("secret-data"));
    }

    // 4. An idle open TCP connection must not block another client for 2 seconds.
    let idle = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let t0 = std::time::Instant::now();
    let (status, _, version) = http_get(port, "/__exact_dev/version");
    assert_eq!(status, 200);
    assert_eq!(version, built.revision);
    assert!(
        t0.elapsed() < Duration::from_secs(1),
        "concurrent request stalled behind idle connection: {:?}",
        t0.elapsed()
    );
    // A browser can open a connection before an edit and send the request afterwards.
    let latest = server.rebuild();
    assert_eq!(
        http_request(idle, "GET", "/__exact_dev/version", "").2,
        latest.revision
    );

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn lan_dev_server_admits_only_a_private_ipv4_host() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::write(app.join("app.contract"), SAMPLE_APP).unwrap();
    fs::write(app.join("app.json"), SAMPLE_MANIFEST).unwrap();
    let private = Ipv4Addr::new(192, 168, 1, 20);
    let status = |port: u16, host: &str, origin: &str| {
        let request = format!("GET / HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\n\r\n");
        request_status(port, request.as_bytes())
    };
    let mut local = DevServer::bind(app.into(), Some(0), false).unwrap();
    let port = local.port();
    let host = format!("{private}:{port}");
    let origin = format!("http://{host}");
    assert_eq!(status(port, &host, &origin), 403);
    assert_eq!(status(port, &format!("localhost:{port}"), &origin), 403);
    local.shutdown();

    let mut lan = DevServer::bind(app.into(), Some(0), true).unwrap();
    assert!(lan.rebuild().passed);
    let port = lan.port();
    for ip in [
        private,
        Ipv4Addr::new(10, 0, 0, 5),
        Ipv4Addr::new(172, 16, 0, 7),
        Ipv4Addr::new(169, 254, 1, 2),
        Ipv4Addr::LOCALHOST,
    ] {
        let host = format!("{ip}:{port}");
        assert_eq!(
            status(port, &host, &format!("http://{host}")),
            200,
            "{host}"
        );
    }
    let host = format!("{private}:{port}");
    for invalid in [
        format!("phone.example:{port}"),
        format!("192.0.2.1:{port}"),
        format!("{private}:1"),
        private.to_string(),
    ] {
        let request = format!("GET / HTTP/1.1\r\nHost: {invalid}\r\n\r\n");
        assert_eq!(request_status(port, request.as_bytes()), 403, "{invalid}");
        assert_eq!(
            status(port, &host, &format!("http://{invalid}")),
            403,
            "{invalid}"
        );
    }
    assert_eq!(status(port, &host, &format!("https://{host}")), 403);
    let other = Ipv4Addr::new(10, 0, 0, 5);
    assert_eq!(status(port, &host, &format!("http://{other}:{port}")), 403);
}

#[test]
fn linux_dev_refuses_lan_before_launch() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("app.contract"), SAMPLE_APP).unwrap();
    let args = ["dev", "linux", "--lan", "--once"].map(String::from);
    let env = crate::run(&args, dir.path());
    assert_eq!(env.verdict, Verdict::Environment);
    assert_eq!(env.findings[0].id, "dev.refused");
    assert!(exact_diag::render(&env.findings[0]).contains("--lan"));
}

#[test]
fn macos_publication_explains_the_last_build_without_running_it() {
    let dir = temp_dir("why-mac");
    let why = || crate::run(&["why".into(), "macos/publication".into()], &dir);
    assert_eq!(why().findings[0].id, "session.why-unanswered");
    let cache = dev_cache(&dir, "dev-macos");
    fs::create_dir_all(&cache).unwrap();
    let record = cache.join("host-decision.json");
    for action in ["reused", "dedicated", "rebuilt"] {
        let build = json!({"action":action, "missing":["store"], "reason":"archive"});
        fs::write(&record, build.to_string()).unwrap();
        let out = why();
        assert_eq!(out.verdict, Verdict::Pass, "{:?}", out.findings);
        assert_eq!(out.result["why"]["build"], build);
        assert_eq!(fs::read_to_string(&record).unwrap(), build.to_string());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_inexpensive_mac_scans_use_the_terminal_tick() {
    assert_eq!(
        poll_interval(true, Duration::from_micros(500)).as_millis(),
        100
    );
    assert_eq!(
        poll_interval(true, Duration::from_millis(2)).as_millis(),
        300
    );
    assert_eq!(poll_interval(false, Duration::ZERO).as_millis(), 300);
}
