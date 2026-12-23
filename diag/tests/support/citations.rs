pub fn has_llp_citation(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    text.match_indices("llp").any(|(i, _)| {
        let before = &text[..i];
        let after = &text[i + 3..];
        if after.starts_with('/') {
            let prefix = before
                .rsplit(|c: char| c.is_whitespace() || "(`<\"'".contains(c))
                .next()
                .unwrap();
            return matches!(prefix, "" | "/" | "./" | "../")
                || prefix.ends_with("/../")
                || prefix.contains("github.com/expo/exact/")
                || prefix.contains("raw.githubusercontent.com/expo/exact/");
        }
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if before.ends_with(word) {
            return false;
        }
        let number = after
            .strip_prefix('-')
            .unwrap_or_else(|| after.trim_start());
        let rest = number.trim_start_matches(|c: char| c.is_ascii_digit());
        number.len() < after.len() && rest.len() < number.len() && !rest.starts_with(word)
    })
}
