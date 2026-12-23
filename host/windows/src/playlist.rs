//! A playlist can only permute a window's explicit file selection (LLP 1197 D1).
use std::path::Path;

#[derive(Clone)]
pub struct PlaylistNames(Vec<String>);

impl PlaylistNames {
    /// Return no export grant when filenames cannot be represented unambiguously.
    pub fn new(paths: &[&Path]) -> Option<Self> {
        Self::checked(paths.iter().map(|p| p.file_name()?.to_str()))
    }

    /// Validate display text without interpreting a playlist entry as a path.
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > 65536 {
            return None;
        }
        Self::checked(
            text.strip_prefix('\u{feff}')
                .unwrap_or(text)
                .lines()
                .map(Some),
        )
    }

    fn checked<'a>(lines: impl Iterator<Item = Option<&'a str>>) -> Option<Self> {
        let mut keys = Vec::new();
        let mut names = Vec::new();
        for line in lines {
            let name = line?;
            let (stem, ext) = name.rsplit_once('.')?;
            if names.len() == 32
                || stem.is_empty()
                || !["wav", "mp3", "mp4"]
                    .iter()
                    .any(|e| ext.eq_ignore_ascii_case(e))
                || name.trim() != name
                || name.encode_utf16().count() > 255
                || name
                    .chars()
                    .any(|c| c.is_control() || r#"<>:"/\|?*#%"#.contains(c) || c == '\u{feff}')
            {
                return None;
            }
            let key = name.to_uppercase();
            if keys.contains(&key) {
                return None;
            }
            keys.push(key);
            names.push(name.to_owned());
        }
        (!names.is_empty()).then_some(Self(names))
    }

    pub fn names(&self) -> &[String] {
        &self.0
    }

    /// Indices refer to the original selection. Match spelling and case exactly.
    pub fn order(&self, text: &str) -> Option<Vec<usize>> {
        if text.len() > 65536 {
            return None;
        }
        let mut order = Vec::with_capacity(self.0.len());
        for line in text.strip_prefix('\u{feff}').unwrap_or(text).lines() {
            let index = self.0.iter().position(|name| name == line)?;
            if order.contains(&index) {
                return None;
            }
            order.push(index);
        }
        (order.len() == self.0.len()).then_some(order)
    }
}
