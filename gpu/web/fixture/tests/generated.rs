use exact_gpu_device::{encode_replies, reply_examples, reply_schema};

fn unhex(text: &str) -> Option<Vec<u8>> {
    let digits: Vec<_> = text
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    if digits.len() % 2 != 0 {
        return None;
    }
    digits
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let high = (pair[0] as char).to_digit(16)? as u8;
            let low = (pair[1] as char).to_digit(16)? as u8;
            Some(high << 4 | low)
        })
        .collect()
}

fn current(schema: &[u8], corpus: &[u8]) -> bool {
    schema == reply_schema().as_bytes() && corpus == encode_replies(&reply_examples())
}
#[test]
fn generated_reply_files_are_current_and_stale_seeds_fail() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let schema = std::fs::read(root.join("reply-schema.mjs")).unwrap_or_default();
    let corpus = std::fs::read_to_string(root.join("tests/reply-cases.hex.txt"))
        .ok()
        .and_then(|text| unhex(&text))
        .unwrap_or_default();
    assert!(
        current(&schema, &corpus),
        "stale reply files; fix: cargo run --manifest-path gpu/Cargo.toml -p exact-gpu-web-fixture --bin replies"
    );
    assert!(!current(&schema[1..], &corpus), "stale descriptor seed");
    assert!(!current(&schema, &corpus[1..]), "stale corpus seed");
}
