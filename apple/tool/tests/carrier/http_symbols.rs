use exact_apple_tool::{build::Product, ledger, Result};

pub fn check(product: &Product, expected: bool) -> Result<()> {
    let map = ledger::product_link_map(product)?;
    let mut delegate = false;
    let mut installer = false;
    let mut transport = false;
    for symbol in ledger::live_symbols(&map)? {
        let name = String::from_utf8_lossy(symbol);
        if !expected {
            assert!(
                !name.contains("HttpCalls") && !name.contains("PendingHop"),
                "HTTP cancellation linked into plain worker: {name}"
            );
        }
        delegate |= name.contains("HttpHop");
        installer |= name.contains("exact_http_sender_install");
        // The compiler can share std channel receivers across message types.
        // Their generic arguments can name the transport even in a plain worker.
        transport |= name.contains("11url_session")
            && ledger::rust_crate(&name) == Some("exact_apple_session");
    }
    assert_eq!(delegate, expected, "Swift HTTP delegate");
    assert_eq!(installer, expected, "HTTP sender installer");
    assert_eq!(transport, expected, "Rust URLSession transport");
    Ok(())
}
