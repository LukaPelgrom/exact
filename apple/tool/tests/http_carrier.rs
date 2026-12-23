#![cfg(target_os = "macos")]
//! A sent operation uses the app worker. The carrier must admit each redirect, and
//! headers and a binary body cross URLSession unchanged both ways.
use exact_apple_tool::{build, simulator::Simulator, Result};
use serde_json::{json, Value};
use std::{fs, io::Write, time::Duration};

#[path = "carrier/http_symbols.rs"]
mod http_symbols;

#[allow(dead_code)]
#[path = "carrier/server.rs"]
mod server;

const CONTRACT: &str = r#"component App:
  mutation granted as shape string
  mutation redirected as shape string
  mutation other as shape string
  mutation echoed as shape string
  action go:
    send granted = fetchText("granted")
    send redirected = fetchText("redirected")
    send other = fetchText("other")
    send echoed = upload("echo")
  task start mount:
    after(100, go)
  view:
    column:
      text match granted { case some(t) => t, case none => "pending" }
      text match redirected { case some(t) => t, case none => "pending" }
      text match other { case some(t) => t, case none => "pending" }
      text match echoed { case some(t) => t, case none => "pending" }
"#;

#[test]
#[ignore = "builds an app.ts app and opens it on the iOS simulator"]
fn app_logic_fetches_a_granted_origin_through_url_session() -> Result<()> {
    let mut server = server::Server::new();
    let mut other = server::Server::new();
    let app = tempfile::tempdir().unwrap();
    let source = app.path().join("app.contract");
    fs::write(&source, CONTRACT).unwrap();
    fs::write(
        app.path().join("app.ts"),
        format!(
            r#"export const grants = "net.fetch {origin}";
import {{ fetch }} from "exact:http";
export function fetchText(which: string): string {{
  const origin = which === "other" ? "{other}" : "{origin}";
  try {{ return fetch(origin + "/" + which); }}
  catch (e) {{ return which + "-" + (e as {{reason: string}}).reason; }}
}}
export function upload(path: string): string {{
  const bytes = Uint8Array.from({{ length: 4098 }}, (_, i) => ((i - 1) * 31) & 255);
  const sent = bytes.subarray(1, 4097);
  const body = new DataView(sent.buffer, sent.byteOffset, sent.byteLength);
  const headers = {{ authorization: "Bearer t", "x-trace": "abc" }};
  const r = fetch("{origin}/" + path, {{ method: "PUT", headers, body }});
  const got = new Uint8Array(r.body);
  const same = got.length === sent.length && got.every((b, i) => b === sent.at(i));
  return `${{r.status}} ${{r.headers["content-type"]}} ${{same}}`;
}}"#,
            origin = server.origin,
            other = other.origin,
        ),
    )
    .unwrap();
    let name = &format!("http-carrier-{}", std::process::id());
    let product = build::build_app_core_from(
        build::Options {
            simulator: true,
            development: false,
            reference: false,
        },
        name,
        &source,
    )?;
    http_symbols::check(&product, true)?;
    let mut device = Simulator::named(name)?;
    let echoed = "201 application/octet-stream true";
    let result = (|| -> Result<_> {
        device.install(&product)?;
        let file = &format!("{name}.json");
        let pid = device.start(&product, &["--tree", file, "--main-stall-probe", echoed])?;
        let mut request = server.accept("/granted");
        assert_eq!(server.received[0]["method"], "GET");
        // The delay is the workload for the display-link probe (LLP 1266.000 D2).
        std::thread::sleep(Duration::from_millis(1500));
        server::Server::answer(&mut request, 200, b"fetched");
        let mut redirect = server.accept("/redirected");
        write!(
            redirect,
            "HTTP/1.1 302 Found\r\nLocation: {}/denied\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            other.origin
        ).unwrap();
        let mut echo = server.accept("/echo");
        let body: Vec<u8> = serde_json::from_value(server.received[2]["body"].clone()).unwrap();
        let head = "HTTP/1.1 201 Created\r\nContent-Type: application/octet-stream";
        write!(echo, "{head}\r\nContent-Length: {}\r\n\r\n", body.len()).unwrap();
        echo.write_all(&body).unwrap();
        let tree = device.tree(&product, file, pid)?;
        device.stop(pid)?;
        Ok(tree)
    })();
    device.delete()?;
    let tree = result?;
    assert_eq!(tree["sessions"][0]["refusal"], "");
    assert!(tree["pendingFrames"].as_u64().unwrap() >= 2, "{tree}");
    assert!(tree["mainStallMs"].as_f64().unwrap() < 500., "{tree}");
    let nodes = tree["sessions"][0]["nodes"].as_array().unwrap();
    for text in [
        "fetched",
        "redirected-outside_grant",
        "other-outside_grant",
        echoed,
    ] {
        assert!(nodes.iter().any(|node| node["text"] == text), "{tree}");
    }
    let put = &server.received[2];
    assert_eq!(put["method"], "PUT");
    for header in [["authorization", "Bearer t"], ["x-trace", "abc"]] {
        assert!(
            put["headers"].as_array().unwrap().contains(&json!(header)),
            "{put}"
        );
    }
    let sent: Vec<u8> = (0..4096u32).map(|i| (i * 31) as u8).collect();
    assert_eq!(put["body"], json!(sent));
    assert!(other.next_within(Duration::ZERO).is_none());
    assert!(server.next_within(Duration::ZERO).is_none());
    Ok(())
}
