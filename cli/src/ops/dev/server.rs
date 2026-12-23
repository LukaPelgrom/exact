//! Local HTTP dev server with run-unique generations, `routes.json` resolution,
//! and response-only reload injection so `exact-static-web` stays untouched (LLP 1199 D4).

use exact_op::Verdict;
use rustix::event::{poll, PollFd, PollFlags};
use std::{
    fs::{self, OpenOptions},
    io::{self, BufRead, BufReader, Cursor, ErrorKind, Read, Seek, SeekFrom, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Condvar, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[cfg(not(windows))]
use std::io::{pipe as shutdown_pair, PipeReader as Stop, PipeWriter as Wake};
#[cfg(windows)]
use std::net::{TcpStream as Stop, TcpStream as Wake};

// Winsock can wait only on sockets. Reserve both ends before serving so
// shutdown still works when the process can't open another descriptor.
#[cfg(windows)]
fn shutdown_pair() -> std::io::Result<(Stop, Wake)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let wake = TcpStream::connect(listener.local_addr()?)?;
    let (stop, peer) = listener.accept()?;
    if peer != wake.local_addr()? {
        return Err(std::io::Error::other("unexpected shutdown peer"));
    }
    Ok((stop, wake))
}

const MAX_CONNECTIONS: usize = 32;
const IO_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_HEADER_LINE: usize = 8 * 1024;
const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_HEADERS: usize = 64;
const MAX_RETAINED_SCRIPT_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Debug, serde::Deserialize)]
pub struct RouteRow {
    #[serde(alias = "url")]
    pub pattern: String,
    pub document: Option<String>,
    #[serde(default)]
    param_map: String,
    pub status: Option<u16>,
    pub redirect: Option<String>,
}

#[derive(Debug, Default)]
struct ActiveState {
    revision: String,
    retained: Vec<PathBuf>,
    routes: Vec<RouteRow>,
    error_html: Option<String>,
}

struct Publication {
    active: Mutex<Arc<ActiveState>>,
    changed: Condvar,
}

pub struct BuildOutcome {
    pub source_paths: Vec<PathBuf>,
    pub passed: bool,
    pub revision: String,
    pub summary: String,
    pub warnings: Vec<String>,
}

pub struct DevServer {
    app: PathBuf,
    run_id: String,
    run_root: PathBuf,
    bound: SocketAddr,
    generation: u64,
    session: exact_static_web::DevSession,
    state: Arc<Publication>,
    worker: Option<(Wake, JoinHandle<()>)>,
}

impl DevServer {
    pub fn bind(app: PathBuf, requested_port: Option<u16>, lan: bool) -> Result<Self, String> {
        let address = if lan {
            Ipv4Addr::UNSPECIFIED
        } else {
            Ipv4Addr::LOCALHOST
        };
        let listener = match requested_port {
            Some(port) => TcpListener::bind((address, port))
                .map_err(|e| format!("cannot bind {address}:{port}: {e}"))?,
            None => bind_range(address, 8765, 8864)?,
        };
        let bound = listener
            .local_addr()
            .map_err(|e| format!("read bound address: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("configure listener: {e}"))?;
        let (stop, wake) = shutdown_pair().map_err(|e| format!("create shutdown pair: {e}"))?;

        let run_id = super::run_id();
        let web_root = super::dev_cache(&app, "dev-web");
        super::prune_stale_runs(&web_root);
        let run_root = web_root.join(format!("run-{run_id}"));
        fs::create_dir_all(&run_root).map_err(|e| format!("create {}: {e}", run_root.display()))?;

        let state = Arc::new(Publication {
            changed: Condvar::new(),
            active: Mutex::new(Arc::new(ActiveState {
                revision: format!("{run_id}-0"),
                ..ActiveState::default()
            })),
        });
        let worker_state = Arc::clone(&state);
        let worker = thread::spawn(move || serve_loop(listener, bound, worker_state, stop));

        Ok(Self {
            app,
            run_id,
            run_root,
            bound,
            generation: 0,
            session: Default::default(),
            state,
            worker: Some((wake, worker)),
        })
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.bound.port())
    }

    #[cfg(test)]
    pub fn port(&self) -> u16 {
        self.bound.port()
    }

    pub fn rebuilds(&self) -> u64 {
        self.generation
    }

    pub fn rebuild(&mut self) -> BuildOutcome {
        self.generation += 1;
        let gen = self.generation;
        let revision = format!("{}-{gen}", self.run_id);
        let out = self.run_root.join(format!("gen-{gen}"));
        let (envelope, source_paths) = self.session.build_observed(&exact_static_web::Build {
            app: self.app.clone(),
            out: out.clone(),
            development: true,
            fragment: None,
        });
        let passed = envelope.verdict == Verdict::Pass;
        let mut warnings: Vec<_> = envelope.findings.iter().map(exact_diag::render).collect();
        let mut summary = envelope.text;
        let mut next = ActiveState {
            revision: revision.clone(),
            retained: self.state.active.lock().unwrap().retained.clone(),
            ..ActiveState::default()
        };
        if passed {
            next.routes = read_routes(&out);
            next.retained.push(out);
        } else {
            let _ = fs::remove_dir_all(&out);
            if !warnings.is_empty() {
                summary = warnings.join("\n\n");
                warnings.clear();
            }
            next.error_html = Some(render_error_page(&summary));
        }
        let expired = (next.retained.len() > 2).then(|| next.retained.remove(0));
        *self.state.active.lock().unwrap() = Arc::new(next);
        self.state.changed.notify_all();
        if let Some(dir) = expired {
            let _ = fs::remove_dir_all(dir);
        }
        BuildOutcome {
            source_paths,
            passed,
            revision,
            summary,
            warnings,
        }
    }

    pub fn shutdown(&mut self) {
        if let Some((wake, worker)) = self.worker.take() {
            // Closing the write end wakes poll.
            drop(wake);
            let _ = worker.join();
        }
    }
}

impl Drop for DevServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn bind_range(address: Ipv4Addr, from: u16, to: u16) -> Result<TcpListener, String> {
    let mut last = None;
    for port in from..=to {
        match TcpListener::bind((address, port)) {
            Ok(listener) => return Ok(listener),
            Err(err) => last = Some(err),
        }
    }
    Err(format!(
        "no free port on {address} in {from}..={to}: {}",
        last.map_or_else(|| "unavailable".into(), |e| e.to_string())
    ))
}

fn read_routes(dir: &Path) -> Vec<RouteRow> {
    let Ok(text) = fs::read_to_string(dir.join("routes.json")) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    match value {
        serde_json::Value::Array(items) => items
            .into_iter()
            .filter_map(|item| serde_json::from_value::<RouteRow>(item).ok())
            .filter(|row| row.document.is_some() || row.redirect.is_some())
            .collect(),
        serde_json::Value::Object(map) => map
            .into_iter()
            .filter_map(|(pattern, doc)| {
                Some(RouteRow {
                    pattern,
                    document: Some(doc.as_str()?.to_string()),
                    param_map: String::new(),
                    status: None,
                    redirect: None,
                })
            })
            .collect(),
        _ => Vec::new(),
    }
}

struct ConnectionGuard(Arc<AtomicUsize>);

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn try_acquire_slot(active: &Arc<AtomicUsize>) -> Option<ConnectionGuard> {
    active
        .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            (n < MAX_CONNECTIONS).then_some(n + 1)
        })
        .ok()?;
    Some(ConnectionGuard(Arc::clone(active)))
}

fn serve_loop(listener: TcpListener, bound: SocketAddr, state: Arc<Publication>, stop: Stop) {
    let active = Arc::new(AtomicUsize::new(0));
    let mut fds = [
        PollFd::new(&listener, PollFlags::IN),
        PollFd::new(&stop, PollFlags::IN),
    ];
    while rustix::io::retry_on_intr(|| poll(&mut fds, None)).is_ok() {
        if !fds[1].revents().is_empty() {
            break;
        }
        match listener.accept() {
            Ok((mut stream, peer)) => {
                if !accepts_peer(bound, peer.ip()) {
                    continue;
                }
                let _ = stream.set_nonblocking(false);
                let Some(guard) = try_acquire_slot(&active) else {
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                    write_text(&mut stream, 503, "Too many concurrent connections", false);
                    continue;
                };
                let state = Arc::clone(&state);
                let _ = thread::Builder::new().spawn(move || {
                    let _guard = guard;
                    handle_connection(stream, bound, &state);
                });
            }
            Err(_) => thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn lan_ip(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(ip) if ip.is_private() || ip.is_link_local())
}

fn accepts_peer(bound: SocketAddr, peer: IpAddr) -> bool {
    bound.ip().is_loopback() || peer.is_loopback() || lan_ip(peer)
}

// Keep the loopback aliases interchangeable. A LAN origin must name the same IP as Host.
fn dev_host(bound: SocketAddr, authority: &str) -> Option<IpAddr> {
    let port = bound.port();
    let host = authority
        .strip_suffix(&format!(":{port}"))
        .or_else(|| (port == 80).then_some(authority))?;
    if host.eq_ignore_ascii_case("localhost") || matches!(host, "127.0.0.1" | "[::1]") {
        return Some(Ipv4Addr::LOCALHOST.into());
    }
    let ip = host.parse().ok()?;
    (bound.ip().is_unspecified() && lan_ip(ip)).then_some(ip)
}

fn origin_host(bound: SocketAddr, origin: &str) -> Option<IpAddr> {
    let (scheme, authority) = origin.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    dev_host(bound, authority)
}

fn is_header_token(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

fn strip_http_crlf(line: &str) -> Result<&str, (u16, &'static str)> {
    let Some(without_lf) = line.strip_suffix('\n') else {
        return Err((400, "truncated HTTP header line"));
    };
    let trimmed = without_lf.strip_suffix('\r').unwrap_or(without_lf);
    if trimmed.contains('\r') {
        return Err((400, "bare CR in HTTP header line"));
    }
    Ok(trimmed)
}

fn read_bounded_line(
    reader: &mut BufReader<&TcpStream>,
    max_bytes: usize,
    deadline: Instant,
) -> Result<String, (u16, &'static str)> {
    let mut buf = Vec::new();
    let limit = max_bytes.saturating_add(1);
    loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err((408, "request timed out"));
        };
        if remaining.is_zero() {
            return Err((408, "request timed out"));
        }
        let _ = reader.get_ref().set_read_timeout(Some(remaining));
        let avail = match reader.fill_buf() {
            Ok([]) => return Err((400, "truncated HTTP header")),
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {
                return Err((408, "request timed out"));
            }
            Err(_) => return Err((400, "read error")),
        };
        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if buf.len() + take > max_bytes {
                reader.consume(take);
                return Err((431, "request header too large"));
            }
            buf.extend_from_slice(&avail[..take]);
            reader.consume(take);
            return String::from_utf8(buf).map_err(|_| (400, "request header must be UTF-8"));
        }
        let take = avail.len().min(limit.saturating_sub(buf.len()));
        buf.extend_from_slice(&avail[..take]);
        reader.consume(take);
        if buf.len() > max_bytes {
            return Err((431, "request header too large"));
        }
    }
}

struct Request {
    target: String,
    head: bool,
    range: Option<String>,
}

fn parse_request(
    stream: &TcpStream,
    bound: SocketAddr,
    deadline: Instant,
) -> Result<Request, (u16, &'static str)> {
    let mut reader = BufReader::new(stream);
    let line = read_bounded_line(&mut reader, MAX_HEADER_LINE, deadline)?;
    let mut total_headers = line.len();
    let req_line = strip_http_crlf(&line)?;
    if req_line.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err((400, "control character in request line"));
    }
    let mut parts = req_line.split(' ');
    let Some(method) = parts.next().filter(|m| !m.is_empty()) else {
        return Err((400, "missing HTTP method"));
    };
    let Some(target) = parts.next().filter(|t| !t.is_empty()) else {
        return Err((400, "missing HTTP request target"));
    };
    let Some(version) = parts
        .next()
        .filter(|v| matches!(*v, "HTTP/1.0" | "HTTP/1.1"))
    else {
        return Err((400, "unsupported HTTP version"));
    };
    if parts.next().is_some() || version.is_empty() {
        return Err((400, "malformed HTTP request line"));
    }

    let mut host: Option<String> = None;
    let mut origin: Option<String> = None;
    let mut fetch_site: Option<String> = None;
    let mut range = None;
    let mut allow_range = method == "GET";
    let mut headers = 0usize;
    loop {
        let remaining = MAX_HEADER_BYTES.saturating_sub(total_headers);
        let header = read_bounded_line(&mut reader, remaining.min(MAX_HEADER_LINE), deadline)?;
        total_headers += header.len();
        let trimmed = strip_http_crlf(&header)?;
        if trimmed.is_empty() {
            break;
        }
        headers += 1;
        if headers > MAX_HEADERS {
            return Err((431, "too many headers"));
        }
        let Some((k, v)) = trimmed.split_once(':') else {
            return Err((400, "malformed header"));
        };
        if k.is_empty() || !k.bytes().all(is_header_token) {
            return Err((400, "malformed header name"));
        }
        if v.bytes().any(|b| (b < 0x20 && b != b'\t') || b == 0x7f) {
            return Err((400, "control character in header value"));
        }
        let val = v.trim_matches([' ', '\t']);
        if k.eq_ignore_ascii_case("host") {
            if host.is_some() {
                return Err((400, "duplicate Host header"));
            }
            host = Some(val.to_string());
        } else if k.eq_ignore_ascii_case("origin") {
            if origin.is_some() {
                return Err((403, "duplicate Origin header"));
            }
            origin = Some(val.to_string());
        } else if k.eq_ignore_ascii_case("sec-fetch-site") {
            if fetch_site.is_some() {
                return Err((403, "duplicate Sec-Fetch-Site header"));
            }
            fetch_site = Some(val.to_string());
        } else if k.eq_ignore_ascii_case("range") {
            allow_range &= range.is_none();
            range = Some(val.to_owned());
        } else if k.eq_ignore_ascii_case("if-range") {
            // Development responses carry no validators.
            allow_range = false;
        }
    }

    let Some(host) = host else {
        return Err((400, "missing Host header"));
    };
    let Some(host) = dev_host(bound, &host) else {
        return Err((403, "Host must name this dev server"));
    };
    if origin.is_some_and(|value| origin_host(bound, &value) != Some(host)) {
        return Err((403, "Origin must match this dev server"));
    }
    if let Some(site_val) = fetch_site.as_deref() {
        let ok =
            site_val.eq_ignore_ascii_case("same-origin") || site_val.eq_ignore_ascii_case("none");
        if !ok {
            return Err((403, "cross-site dev server request refused"));
        }
    }
    if !matches!(method, "GET" | "HEAD") {
        return Err((405, reason_phrase(405)));
    }
    Ok(Request {
        target: target.to_owned(),
        head: method == "HEAD",
        range: range.filter(|_| allow_range),
    })
}

fn handle_connection(mut stream: TcpStream, bound: SocketAddr, state: &Publication) {
    let deadline = Instant::now() + IO_TIMEOUT;
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let request = match parse_request(&stream, bound, deadline) {
        Ok(parsed) => parsed,
        Err((status, msg)) => return write_text(&mut stream, status, msg, false),
    };
    let head = request.head;
    let raw_target = request.target.as_str();
    let (path, previous) = raw_target.split_once('?').unwrap_or((raw_target, ""));
    let version = path == "/__exact_dev/version";
    let state = {
        let mut active = state.active.lock().unwrap();
        if version && !head {
            (active, _) = state
                .changed
                .wait_timeout_while(active, Duration::from_millis(400), |s| {
                    s.revision == previous
                })
                .unwrap();
        }
        active.clone()
    };
    if version {
        return write_text(&mut stream, 200, &state.revision, head);
    }
    let revision = &state.revision;
    let _ = match resolve_request(&state, raw_target) {
        Resolved::Redirect { status, location } => {
            if location.bytes().any(|b| b < 0x20 || b == 0x7f) {
                return write_text(&mut stream, 500, "Invalid redirect location", head);
            }
            let extra = format!("Location: {location}\r\n");
            write_headers(&mut stream, status, TEXT, 0, &extra)
        }
        Resolved::File(status, kind, file, size) => {
            request.send(&mut stream, revision, status, kind, file, size)
        }
        Resolved::Inline(status, kind, bytes) => {
            let size = bytes.len() as u64;
            request.send(
                &mut stream,
                revision,
                status,
                kind,
                Cursor::new(bytes),
                size,
            )
        }
    };
}

enum Resolved {
    Redirect { status: u16, location: String },
    File(u16, &'static str, fs::File, u64),
    Inline(u16, &'static str, Vec<u8>),
}

fn resolve_request(state: &ActiveState, raw_target: &str) -> Resolved {
    let raw_path = raw_target.split('?').next().unwrap_or("/");
    // A document can reach its development scripts after a rebuild. Only immutable
    // scripts named by their own digest can come from a previous publication.
    let retained_script = |dirs: &[PathBuf]| {
        let hash = raw_path.strip_prefix("/regions/")?.strip_suffix(".js")?;
        if hash.len() != 43
            || !hash
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return None;
        }
        dirs.iter().rev().find_map(|dir| {
            let (file, size) = open_confined_file(dir, &raw_path[1..])?;
            // Only a retained script needs a verified snapshot before sending.
            if size > MAX_RETAINED_SCRIPT_BYTES {
                return None;
            }
            let mut body = Vec::new();
            file.take(size).read_to_end(&mut body).ok()?;
            (exact_static_web::chunk_api::digest(&body) == hash)
                .then_some(Resolved::Inline(200, JAVASCRIPT, body))
        })
    };
    if let Some(html) = &state.error_html {
        return retained_script(&state.retained)
            .unwrap_or_else(|| Resolved::Inline(500, HTML, html.as_bytes().to_vec()));
    }
    let Some((dir, previous)) = state.retained.split_last() else {
        return Resolved::Inline(503, TEXT, b"Building...".to_vec());
    };
    let routes = &state.routes;
    let file = |name: &str, status| {
        let (file, size) = open_confined_file(dir, name)?;
        let kind = content_type_for(Path::new(name));
        Some(Resolved::File(status, kind, file, size))
    };
    let serve = |row: &RouteRow| match &row.redirect {
        Some(target) => Some(Resolved::Redirect {
            status: row.status.unwrap_or(308),
            location: row.location(raw_target, target)?,
        }),
        None => file(row.document.as_deref()?, row.status.unwrap_or(200)),
    };
    let exact = routes.iter().find(|r| r.pattern == raw_path);
    if let Some(response) = exact.and_then(serve) {
        return response;
    }

    let path = exact_location::decode_url(raw_path.trim_start_matches('/'), false);
    let rel = if path.is_empty() { "index.html" } else { &path };
    let ext = Path::new(rel).extension().unwrap_or_default();
    let html = ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm");
    let direct = || file(rel, 200).or_else(|| retained_script(previous));
    let pattern = || match_pattern(routes, raw_path).and_then(serve);
    // As in static publication, an escaped slash belongs to the parameter.
    if html || raw_path.contains("%2F") || raw_path.contains("%2f") {
        pattern().or_else(direct)
    } else {
        direct().or_else(pattern)
    }
    .or_else(|| file(&format!("{}/index.html", rel.trim_end_matches('/')), 200))
    .or_else(|| file("404.html", 404))
    .unwrap_or_else(|| {
        let page = b"<!doctype html><html><body><h1>404 Not Found</h1></body></html>";
        Resolved::Inline(404, HTML, page.to_vec())
    })
}

impl RouteRow {
    fn location(&self, raw: &str, target: &str) -> Option<String> {
        // Escaped literal aliases name a document and already have a final URL.
        if self.document.is_some() {
            return Some(target.to_owned());
        }
        let map: Vec<_> = self
            .param_map
            .split(',')
            .filter_map(|p| p.split_once('='))
            .collect();
        let rule = exact_location::Redirect {
            from_pattern: &self.pattern,
            to_route: target,
            param_map: &map,
            status: self.status.unwrap_or(308),
        };
        let (url, status) =
            exact_location::RedirectTable::rewrite(&[rule], raw, |_| Ok(target)).ok()?;
        status.map(|_| url)
    }
}

fn match_pattern<'a>(routes: &'a [RouteRow], path: &str) -> Option<&'a RouteRow> {
    fn parts(path: &str) -> impl Iterator<Item = &str> {
        path.split('/').filter(|s| !s.is_empty())
    }
    routes.iter().find(|row| {
        let mut request = parts(path);
        row.pattern.contains(':')
            && parts(&row.pattern)
                .all(|p| request.next().is_some_and(|r| p.starts_with(':') || p == r))
            && request.next().is_none()
    })
}

fn open_confined_file(base: &Path, relative: &str) -> Option<(fs::File, u64)> {
    if relative.contains(['\\', '\0']) {
        return None;
    }
    let canon_base = fs::canonicalize(base).ok()?;
    let mut path = canon_base.clone();
    let mut has_segment = false;
    for comp in Path::new(relative).components() {
        match comp {
            Component::Normal(part) => {
                path.push(part);
                let meta = fs::symlink_metadata(&path).ok()?;
                if meta.file_type().is_symlink() {
                    return None;
                }
                has_segment = true;
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if !has_segment {
        return None;
    }
    let canon_target = fs::canonicalize(&path).ok()?;
    if !canon_target.starts_with(&canon_base) {
        return None;
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "x86")))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0o0400000); // O_NOFOLLOW on x86/x86_64 Linux
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0o0100000); // O_NOFOLLOW on aarch64 Linux
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0x0100); // O_NOFOLLOW on macOS
    }
    let file = opts.open(&path).ok()?;
    let meta = file.metadata().ok()?;
    meta.is_file().then_some((file, meta.len()))
}

fn reload_script(revision: &str) -> String {
    // A rebuild can finish between serving the page and its first poll.
    format!(
        "<script>(async function watch(){{try{{\
         const hidden=document.hidden;\
         const r=await fetch(hidden?'/__exact_dev/version':'/__exact_dev/version?{revision}',{{cache:'no-store'}});\
         if(r.ok && await r.text() !== '{revision}') return location.reload();\
         if(r.ok && !hidden) return void watch()\
         }}catch{{}}setTimeout(watch,400)}})()</script>"
    )
}

fn render_error_page(diagnostics: &str) -> String {
    let escaped = diagnostics
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Build failed</title>\
         <style>body{{font-family:ui-monospace,monospace;padding:24px;background:#161618;color:#f5f5f7}}\
         h1{{color:#ff6961;font-size:18px}}pre{{white-space:pre-wrap;line-height:1.45}}</style></head>\
         <body><h1>Exact dev: build failed</h1><pre>{escaped}</pre></body></html>"
    )
}

fn content_type_for(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => HTML,
        Some("js" | "mjs") => JAVASCRIPT,
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("wasm") => "application/wasm",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        _ => "application/octet-stream",
    }
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        416 => "Range Not Satisfiable",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "OK",
    }
}

const TEXT: &str = "text/plain; charset=utf-8";
const HTML: &str = "text/html; charset=utf-8";
const JAVASCRIPT: &str = "text/javascript; charset=utf-8";

fn write_text(stream: &mut TcpStream, status: u16, body: &str, head: bool) {
    if write_headers(stream, status, TEXT, body.len() as u64, "").is_ok() && !head {
        let _ = stream.write_all(body.as_bytes());
    }
}

fn write_headers(
    stream: &mut TcpStream,
    status: u16,
    kind: &str,
    len: u64,
    extra: &str,
) -> io::Result<()> {
    let reason = reason_phrase(status);
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {len}\r\nCache-Control: no-store\r\nConnection: close\r\n{extra}\r\n"
    );
    stream.write_all(header.as_bytes())
}

// Ignore malformed and multipart ranges. An empty span is unsatisfiable.
fn byte_range(value: &str, size: u64) -> Option<std::ops::Range<u64>> {
    let (unit, bounds) = value.split_once('=')?;
    let (first, last) = bounds.split_once('-')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    // A decimal beyond u64 is past the end of any file.
    let number = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse::<u64>().unwrap_or(u64::MAX))
    };
    Some(match (first, last) {
        ("", "") => return None,
        ("", suffix) => size.saturating_sub(number(suffix)?)..size,
        (start, "") => number(start)?..size,
        (start, end) => number(start)?..size.min(number(end)?.saturating_add(1)),
    })
}

impl Request {
    fn send(
        &self,
        stream: &mut TcpStream,
        revision: &str,
        status: u16,
        kind: &str,
        mut body: impl Read + Seek,
        size: u64,
    ) -> io::Result<()> {
        if kind == HTML {
            let script = reload_script(revision);
            write_headers(stream, status, kind, size + script.len() as u64, "")?;
            if !self.head {
                inject_reload(stream, body, size, &script)?;
            }
            return Ok(());
        }
        let range = self
            .range
            .as_deref()
            .filter(|_| status == 200)
            .and_then(|v| byte_range(v, size));
        let accept = if status == 200 {
            "Accept-Ranges: bytes\r\n"
        } else {
            ""
        };
        let len = if let Some(span) = range {
            if span.is_empty() {
                let headers = format!("{accept}Content-Range: bytes */{size}\r\n");
                return write_headers(stream, 416, kind, 0, &headers);
            }
            let len = span.end - span.start;
            let headers = format!(
                "{accept}Content-Range: bytes {}-{}/{size}\r\n",
                span.start,
                span.end - 1
            );
            body.seek(SeekFrom::Start(span.start))?;
            write_headers(stream, 206, kind, len, &headers)?;
            len
        } else {
            write_headers(stream, status, kind, size, accept)?;
            size
        };
        if !self.head {
            io::copy(&mut body.take(len), stream)?;
        }
        Ok(())
    }
}

fn inject_reload(
    stream: &mut TcpStream,
    mut body: impl Read,
    size: u64,
    script: &str,
) -> io::Result<()> {
    // Generated pages end in </body></html>. Only the final buffer needs editing.
    let mut tail = [0; 8192];
    let prefix = size.saturating_sub(tail.len() as u64);
    io::copy(&mut body.by_ref().take(prefix), stream)?;
    let tail = &mut tail[..(size - prefix) as usize];
    body.read_exact(tail)?;
    let tag = b"</body>";
    let at = tail
        .windows(tag.len())
        .rposition(|w| w == tag)
        .unwrap_or(tail.len());
    stream.write_all(&tail[..at])?;
    stream.write_all(script.as_bytes())?;
    stream.write_all(&tail[at..])
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
