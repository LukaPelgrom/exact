use super::*;

#[test]
fn dev_binds_loopback_by_default_and_checks_peers_on_the_wildcard_listener() {
    let private = Ipv4Addr::new(172, 31, 0, 1);
    let link_local = Ipv4Addr::new(169, 254, 1, 2);
    let public = Ipv4Addr::new(172, 32, 0, 1);
    for lan in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let server = DevServer::bind(dir.path().into(), Some(0), lan).unwrap();
        let bound = server.bound;
        assert_eq!(bound.ip().is_loopback(), !lan);
        if lan {
            assert!(bound.ip().is_unspecified());
            assert!(accepts_peer(bound, Ipv4Addr::LOCALHOST.into()));
            assert!(accepts_peer(bound, private.into()));
            assert!(accepts_peer(bound, link_local.into()));
            assert!(!accepts_peer(bound, public.into()));
        }
    }
}

#[test]
fn lan_dev_accepts_an_implicit_port_only_for_http_port_80() {
    let ip = Ipv4Addr::new(192, 168, 1, 20);
    let mut bound = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 80));
    assert_eq!(dev_host(bound, &ip.to_string()), Some(ip.into()));
    assert_eq!(origin_host(bound, &format!("http://{ip}")), Some(ip.into()));
    assert_eq!(dev_host(bound, &format!("{ip}:80")), Some(ip.into()));
    assert_eq!(dev_host(bound, &format!("{ip}:81")), None);
    bound.set_port(8765);
    assert_eq!(dev_host(bound, &ip.to_string()), None);
}

fn serve_files(dir: &Path) -> DevServer {
    let server = DevServer::bind(dir.into(), Some(0), false).unwrap();
    *server.state.active.lock().unwrap() = Arc::new(ActiveState {
        retained: vec![dir.into()],
        ..ActiveState::default()
    });
    server
}

fn request(server: &DevServer, method: &str, path: &str, headers: &str) -> (u16, String, String) {
    let stream = TcpStream::connect(server.bound).unwrap();
    super::super::dev_tests::http_request(stream, method, path, headers)
}

#[test]
fn dev_server_serves_single_byte_ranges() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("film.mp4"), b"0123456789").unwrap();
    fs::write(dir.path().join("empty"), b"").unwrap();
    let server = serve_files(dir.path());
    let get = |range: &str| request(&server, "GET", "/film.mp4", &format!("rAnGe: {range}\r\n"));
    for (range, span, expected) in [
        ("bytes=0-", "0-9", "0123456789"),
        ("bytes=3-5", "3-5", "345"),
        ("bytes=7-", "7-9", "789"),
        ("bytes=-2", "8-9", "89"),
        ("bytes=-12", "0-9", "0123456789"),
        ("bytes=9-18446744073709551616", "9-9", "9"),
    ] {
        let (status, headers, body) = get(range);
        assert_eq!(status, 206, "{range}");
        assert!(headers.contains("Accept-Ranges: bytes"));
        assert!(headers.contains(&format!("Content-Range: bytes {span}/10")));
        assert!(headers.contains(&format!("Content-Length: {}\r\n", expected.len())));
        assert_eq!(body, expected);
    }
    for range in [
        "bytes=10-",
        "bytes=-0",
        "bytes=4-2",
        "bytes=18446744073709551616-",
    ] {
        let (status, headers, body) = get(range);
        assert_eq!(status, 416, "{range}");
        assert!(headers.contains("Content-Range: bytes */10"));
        assert!(headers.contains("Content-Length: 0\r\n"));
        assert!(body.is_empty());
    }
    let (status, headers, _) = request(&server, "GET", "/empty", "Range: bytes=0-\r\n");
    assert_eq!(status, 416);
    assert!(headers.contains("Content-Range: bytes */0"));
    for range in [
        "unknown=0-2",
        "bytes=+1-3",
        "bytes=-",
        "bytes=0-2,4-6",
        "bytes=0-2\r\nRange: bytes=4-6",
        "bytes=0-2\r\nIf-Range: \"old\"",
    ] {
        let (status, headers, body) = get(range);
        assert_eq!(status, 200, "{range}");
        assert!(!headers.contains("Content-Range:"));
        assert_eq!(body, "0123456789");
    }
    let (status, _, page) = request(&server, "GET", "/missing", "Range: bytes=1-2\r\n");
    assert_eq!(status, 404);
    assert!(page.contains("/__exact_dev/version"));
}

#[test]
fn dev_server_serves_files_over_32_mib() {
    use std::io::{Seek, SeekFrom};
    let dir = tempfile::tempdir().unwrap();
    let mut film = fs::File::create(dir.path().join("film.mp4")).unwrap();
    let offset = 32 * 1024 * 1024;
    film.seek(SeekFrom::Start(offset)).unwrap();
    film.write_all(b"end").unwrap();
    let server = serve_files(dir.path());
    let size = offset + 3;
    let (status, headers, body) = request(&server, "HEAD", "/film.mp4", "Range: bytes=1-2\r\n");
    assert_eq!(status, 200);
    assert!(headers.contains("Accept-Ranges: bytes"));
    assert!(headers.contains(&format!("Content-Length: {size}\r\n")));
    assert!(!headers.contains("Content-Range:"));
    assert!(body.is_empty());
    let (status, headers, body) = request(&server, "GET", "/film.mp4", "Range: bytes=-3\r\n");
    assert_eq!(status, 206);
    assert!(headers.contains(&format!(
        "Content-Range: bytes {offset}-{}/{size}",
        size - 1
    )));
    assert_eq!(body, "end");
}

#[test]
fn dev_server_streams_html_with_reload() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("index.html");
    let start = format!("<html><body>{}", "€".repeat(4096));
    let end = "</body></html>";
    fs::write(&path, format!("{start}{end}")).unwrap();
    let server = serve_files(dir.path());
    let (status, headers, body) = request(&server, "GET", "/", "Range: bytes=0-5\r\n");
    assert_eq!(status, 200);
    assert!(body.starts_with(&start));
    assert!(body.contains("/__exact_dev/version"));
    assert!(body.ends_with(&format!("</script>{end}")));
    assert!(headers.contains(&format!("Content-Length: {}\r\n", body.len())));
    let added = body.len() - start.len() - end.len();

    let size = 32 * 1024 * 1024 + 1;
    fs::File::create(path).unwrap().set_len(size).unwrap();
    let (status, headers, body) = request(&server, "HEAD", "/", "");
    assert_eq!(status, 200);
    assert!(headers.contains(&format!("Content-Length: {}\r\n", size + added as u64)));
    assert!(body.is_empty());
}
