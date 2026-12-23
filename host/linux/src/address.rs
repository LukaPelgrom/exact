/// Whether the system may open `address` for an app. Other schemes can start a
/// program or reach a local file.
pub fn web_address(address: &str) -> bool {
    let Some((scheme, rest)) = address.split_once(':') else {
        return false;
    };
    let plain = |c: char| c.is_ascii_graphic() && !"\"<>\\^`{|}".contains(c);
    let named = match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => rest.strip_prefix("//").is_some_and(|host| {
            let host = host.split(['/', '?', '#']).next().unwrap_or_default();
            !host.is_empty() && !host.contains('@')
        }),
        "mailto" | "tel" => !rest.is_empty(),
        _ => false,
    };
    named && address.len() <= 2048 && address.chars().all(plain)
}

#[test]
fn seeded_only_web_mail_and_telephone_addresses_open() {
    for good in [
        "https://a.example/x?y=%20z#w",
        "HTTP://a.example",
        "mailto:hi@a.example",
        "tel:+15550100",
    ] {
        assert!(web_address(good), "{good}");
    }
    let long = format!("https://a.example/{}", "x".repeat(2048));
    for bad in [
        "file:///C:/Windows/System32/calc.exe",
        "C:\\Windows\\System32\\calc.exe",
        "\\\\server\\share",
        "ms-settings:privacy",
        "javascript:alert(1)",
        "https:",
        "https:///x",
        "https://user@a.example/",
        "https://a.example/a b",
        "https://a.example/\"--flag",
        "/notes",
        "",
        &long,
    ] {
        assert!(!web_address(bad), "{bad}");
    }
}
