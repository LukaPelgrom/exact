//! Direct setup writes go only to the loopback listener selected by the test runner.
use std::net::SocketAddr;
use std::time::Duration;
use ureq::http::{HeaderValue, Request};

pub(super) fn send(
    method: &str,
    path: &str,
    body: Option<&str>,
    persona: Option<&str>,
    expected: Option<u16>,
) -> Result<(), String> {
    let endpoint = std::env::var("EXACT_TEST_SERVER").unwrap_or_default();
    let addr = endpoint
        .strip_prefix("http://")
        .and_then(|s| s.parse::<SocketAddr>().ok())
        .filter(|a| a.ip().is_loopback() && a.port() > 0)
        .ok_or("Set EXACT_TEST_SERVER to the test server's loopback origin, including the port")?;
    let origin = format!("http://{addr}");
    let path = path.strip_prefix(&origin).unwrap_or(path);
    if !path.starts_with('/') || path.starts_with("//") || path.contains(['#', '\\']) {
        return Err("Use a path under EXACT_TEST_SERVER, such as /items".into());
    }
    let mut request = Request::builder()
        .method(method)
        .uri(format!("{origin}{path}"));
    if let Some(persona) = persona {
        let tokens = std::env::var("EXACT_TEST_PERSONAS").unwrap_or_default();
        let tokens: std::collections::BTreeMap<String, String> = serde_json::from_str(&tokens)
            .map_err(|_| "Supply a JSON object of test tokens in EXACT_TEST_PERSONAS")?;
        let token = tokens
            .get(persona)
            .filter(|token| !token.is_empty())
            .ok_or("The request persona has no token in EXACT_TEST_PERSONAS")?;
        let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| "The test persona has an invalid token")?;
        value.set_sensitive(true);
        request = request.header("Authorization", value);
    }
    if body.is_some() {
        request = request.header("Content-Type", "application/json");
    }
    let request = request
        .body(body.unwrap_or_default().as_bytes())
        .map_err(|_| "Invalid test request")?;
    let agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .new_agent();
    let status = agent
        .run(request)
        .map_err(|_| "Could not reach the test server or read its response")?
        .status();
    if expected.map_or_else(|| status.is_success(), |code| status == code) {
        Ok(())
    } else {
        let want = expected.map_or_else(|| "2xx".to_owned(), |code| code.to_string());
        Err(format!(
            "Expected HTTP {want} from the test server, received {}",
            status.as_u16()
        ))
    }
}
