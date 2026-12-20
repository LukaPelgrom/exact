use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::TcpListener,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

fn http_date() -> String {
    let mut bytes = [0; 32];
    let written = unsafe {
        let mut time = std::mem::zeroed();
        libc::gmtime_r(&libc::time(std::ptr::null_mut()), &mut time);
        libc::strftime(
            bytes.as_mut_ptr().cast(),
            bytes.len(),
            c"%a, %d %b %Y %H:%M:%S GMT".as_ptr(),
            &time,
        )
    };
    assert_eq!(written, 29);
    String::from_utf8(bytes[..written].to_vec()).unwrap()
}
pub struct Server {
    pub base: String,
    pub counts: Arc<Mutex<BTreeMap<String, usize>>>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}
pub fn png(width: u32, height: u32) -> Vec<u8> {
    image_png(width, height, None)
}
fn image_png(width: u32, height: u32, solid: Option<[u8; 3]>) -> Vec<u8> {
    let mut bytes = vec![];
    {
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header().unwrap();
        let pixels: Vec<u8> = (0..width * height)
            .flat_map(|i| {
                if let Some(color) = solid {
                    color
                } else if i % width < width / 4 {
                    [0, 0, 255]
                } else if i % width >= width * 3 / 4 {
                    [0, 255, 0]
                } else {
                    [255, 0, 0]
                }
            })
            .collect();
        writer.write_image_data(&pixels).unwrap();
    }
    bytes
}
impl Server {
    pub fn start() -> Self {
        Self::with_fixtures(true, false)
    }
    #[allow(dead_code)] // The resident suite shares this server without the reuse fixture.
    pub fn for_reuse() -> Self {
        Self::with_fixtures(true, true)
    }
    fn with_fixtures(drain: bool, reuse: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let counts = Arc::new(Mutex::new(BTreeMap::<String, usize>::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (seen, stopped) = (counts.clone(), stop.clone());
        let large = Arc::new(png(4000, 2000));
        let small = Arc::new(png(40, 20));
        let screens = reuse.then(|| Arc::new([png(2048, 1366), png(1206, 1311)]));
        let origin = base.clone();
        let thread = thread::spawn(move || {
            let mut clients = vec![];
            while !stopped.load(Ordering::Relaxed) {
                let Ok((mut socket, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                };
                let (seen, large, small, origin) =
                    (seen.clone(), large.clone(), small.clone(), origin.clone());
                let screens = screens.clone();
                clients.push(thread::spawn(move || {
                    // On macOS an accepted socket inherits the listener's non-blocking mode, and a
                    // read before the request arrives would end the connection.
                    socket.set_nonblocking(false).unwrap();
                    socket.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
                    let mut request = Vec::new();
                    while !request.windows(4).any(|part| part == b"\r\n\r\n") {
                        let mut chunk = [0; 4096];
                        let n = socket.read(&mut chunk).unwrap_or(0);
                        if n == 0 || request.len() + n > 16384 { return; }
                        request.extend_from_slice(&chunk[..n]);
                    }
                    let request = String::from_utf8_lossy(&request);
                    let path = request.split_whitespace().nth(1).unwrap_or("").to_string();
                    if path.is_empty() { return; }
                    if let Some(prefix) = path.strip_suffix("/arrived") {
                        let count = {
                            let seen = seen.lock().unwrap();
                            seen.get(prefix).copied().unwrap_or_else(|| {
                                seen.keys().filter(|key| {
                                    key.starts_with(prefix) && key.as_bytes().get(prefix.len()) == Some(&b'/')
                                }).count()
                            })
                        };
                        let body = count.to_string();
                        let _ = write!(socket, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}", body.len());
                        return;
                    }
                    let reuse = screens.as_ref().filter(|_| path.starts_with("/reuse/"));
                    let attempt = {
                        let mut seen = seen.lock().unwrap();
                        let count = seen.entry(path.clone()).or_default();
                        *count += 1;
                        *count
                    };
                    if path.starts_with("/redisplay/") {
                        if path.ends_with("/release") {
                            let _ = socket.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
                            return;
                        }
                        let first = attempt == 1;
                        let color = if first { [0, 120, 230] } else { [238, 112, 15] };
                        let mut body = image_png(40, 20, Some(color));
                        body.resize(2048, 0);
                        let policy = if path.contains("/control/") { "max-age=600" } else { "No-Store" };
                        let header = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: image/png\r\nCache-Control: private, {policy}\r\nConnection: close\r\n\r\n", body.len());
                        let mut response = [header.as_bytes(), &body].concat();
                        if first && !path.ends_with("/visible") {
                            if !path.ends_with("/headers") {
                                let _ = socket.write_all(&response[..header.len()+1024]);
                                response.drain(..header.len()+1024);
                            }
                            let release = format!("{path}/release");
                            let limit = std::time::Instant::now() + Duration::from_secs(15);
                            while !seen.lock().unwrap().contains_key(&release) && std::time::Instant::now() < limit {
                                thread::sleep(Duration::from_millis(10));
                            }
                        }
                        let _ = socket.write_all(&response);
                        return;
                    }
                    if path.ends_with("/slow") || (reuse.is_some() && path.ends_with("/abort") && attempt == 2) {
                        thread::sleep(Duration::from_millis(700));
                    } else if reuse.is_none() {
                        thread::sleep(Duration::from_millis(200));
                    }
                    let probe = path.rsplit('/').next().and_then(|n| n.parse::<usize>().ok());
                    let padded = if reuse.is_some() && path.contains("/cache-probe/") {
                        probe.filter(|n| (1..=4096).contains(n)).map(|n| {
                            let mut body = small.as_ref().clone();
                            body.resize(n * 1024, 0);
                            body
                        })
                    } else {
                        None
                    };
                    let rows = if path == "/mount/rows" {
                        serde_json::to_vec(&(0..80).map(|id| serde_json::json!({
                            "id": id, "url": format!("{origin}/mount/{id}/fast")
                        })).collect::<Vec<_>>()).unwrap()
                    } else if path.ends_with("/rows") {
                        serde_json::to_vec(&(0..12).map(|i|serde_json::json!({"id":i,"url":format!("{origin}/{}",if i==11 {"slow"} else {"image"})})).collect::<Vec<_>>()).unwrap()
                    } else {
                        Vec::new()
                    };
                    let body: &[u8] = if path.ends_with("/fail") || (reuse.is_some() && path.ends_with("/corrupt") && attempt == 1) {
                        b"unavailable"
                    } else if path.ends_with("/rows") {
                        &rows
                    } else if let Some(body) = &padded {
                        body
                    } else if let Some(screens) = reuse {
                        if path.contains("/large-screen/") { &screens[0] }
                        else if path.contains("/small-screen/") { &screens[1] }
                        else { &small }
                    } else if path.ends_with("/fast") {
                        &small
                    } else {
                        &large
                    };
                    let status = if path.ends_with("/fail") || path.ends_with("/status-image") { "503 Unavailable" } else { "200 OK" };
                    let content = if path.ends_with("/rows") {"application/json"}else{"image/png"};
                    let cache = if path.contains("/same-turn/") || path.starts_with("/mount/") {
                        "Cache-Control: no-store".into()
                    } else if reuse.is_some() {
                        let policy = if path.contains("/fresh-control/") {
                            "max-age=60"
                        } else if path.contains("/fresh/") {
                            // Only HTTP freshness can satisfy this revisit, even in the same session.
                            "max-age=60, must-revalidate"
                        } else {
                            "max-age=1"
                        };
                        format!("Date: {}\r\nCache-Control: public, {policy}", http_date())
                    } else {
                        "Cache-Control: max-age=60".into()
                    };
                    let header = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Type: {content}\r\n{cache}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = socket.write_all(header.as_bytes()).and_then(|_| socket.write_all(body));
                    if drain {
                        let _ = socket.shutdown(std::net::Shutdown::Write);
                        let mut remaining = [0; 4096];
                        while socket.read(&mut remaining).is_ok_and(|n| n > 0) {}
                    }
                }));
            }
            for client in clients {
                client.join().unwrap();
            }
        });
        Self {
            base,
            counts,
            stop,
            thread: Some(thread),
        }
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

fn body_response(drain: bool) -> std::io::Result<Vec<u8>> {
    use std::net::{Shutdown, TcpStream};
    let server = Server::with_fixtures(drain, false);
    let mut socket = TcpStream::connect(server.base.strip_prefix("http://").unwrap())?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut request = b"GET /fast HTTP/1.1\r\nHost: localhost\r\nContent-Length: 65536\r\nConnection: close\r\n\r\n".to_vec();
    request.extend(vec![b'x'; 65536]);
    socket.write_all(&request)?;
    socket.shutdown(Shutdown::Write)?;
    let mut response = vec![];
    socket.read_to_end(&mut response)?;
    assert!(response.starts_with(b"HTTP/1.1 200 OK\r\n"));
    assert_eq!(server.counts.lock().unwrap().get("/fast"), Some(&1));
    Ok(response)
}
#[test]
fn http_body_is_consumed_before_the_connection_closes() {
    body_response(true).expect("a complete request must not reset its response");
    let refused = body_response(false).unwrap_err();
    eprintln!("unread-body seed refused: {refused}");
}
#[test]
fn a_request_that_arrives_after_its_connection_is_answered() {
    use std::net::TcpStream;
    let server = Server::start();
    let mut socket = TcpStream::connect(server.base.strip_prefix("http://").unwrap()).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    // The server accepts and reads before any request byte is sent.
    thread::sleep(Duration::from_millis(200));
    socket
        .write_all(b"GET /fast HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut response = vec![];
    let _ = socket.read_to_end(&mut response);
    assert!(
        response.starts_with(b"HTTP/1.1 200 OK\r\n"),
        "{:?}",
        String::from_utf8_lossy(&response)
    );
}
