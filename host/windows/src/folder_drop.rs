use std::sync::Arc;

#[derive(Default)]
pub struct Inbox(Arc<()>);

impl Inbox {
    pub fn claim(&self, count: u32, path: &[u16]) -> Option<(String, Arc<()>)> {
        if count != 1 || path.len() > 512 || Arc::strong_count(&self.0) != 1 {
            return None;
        }
        let name = String::from_utf16(path).ok()?;
        let bytes = name.as_bytes();
        if bytes.get(1..3) != Some(b":\\") || !bytes[0].is_ascii_alphabetic() {
            return None;
        }
        // Do not let controls or directional overrides change the path in the prompt.
        if name.chars().any(|c| c.is_control() || matches!(c,
            '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')) {
            return None;
        }
        Some((name, self.0.clone()))
    }
}
