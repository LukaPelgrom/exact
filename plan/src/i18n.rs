//! Build-time MF2 plural/select compilation, catalog auditing, and
//! pseudo-localization (`LLP 1060`, `LLP 1209.006` D2).
//!
//! All plural rules and match tables evaluate in Rust with zero JavaScript
//! before first pixel (`LLP 1206` Value 1a).

use crate::strings::{fill, placeholders, validate_message};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec::Vec,
};

/// CLDR cardinal plural categories compiled at build time (`LLP 1060`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PluralCategory {
    /// Zero form (e.g., Arabic `n == 0`).
    Zero,
    /// Singular form (`one`).
    One,
    /// Dual form (e.g., Arabic `n == 2`).
    Two,
    /// Few form (e.g., Arabic `3..=10`, Slavic `2..=4`).
    Few,
    /// Many form (e.g., Arabic `11..=99`, Slavic `5..=9`).
    Many,
    /// Catch-all plural form (`other`).
    Other,
}

impl PluralCategory {
    /// Canonical lowercase CLDR category keyword.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::One => "one",
            Self::Two => "two",
            Self::Few => "few",
            Self::Many => "many",
            Self::Other => "other",
        }
    }

    /// Parse a lowercase CLDR category keyword.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "zero" => Some(Self::Zero),
            "one" => Some(Self::One),
            "two" => Some(Self::Two),
            "few" => Some(Self::Few),
            "many" => Some(Self::Many),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// Deterministic CLDR cardinal integer plural category for `locale` and `count`
/// (zero runtime JS, `LLP 1209.006` D2).
pub fn plural_category(locale: &str, count: i64) -> PluralCategory {
    let lang = locale.split(['-', '_']).next().unwrap_or("");
    let mut code = <[u8; 2]>::try_from(lang.as_bytes()).unwrap_or_default();
    code.make_ascii_lowercase();
    let n = count.unsigned_abs();
    match &code {
        // Arabic: full 6-category CLDR cardinal rule.
        b"ar" => match n {
            0 => PluralCategory::Zero,
            1 => PluralCategory::One,
            2 => PluralCategory::Two,
            _ => match n % 100 {
                3..=10 => PluralCategory::Few,
                11..=99 => PluralCategory::Many,
                _ => PluralCategory::Other,
            },
        },
        // Japanese, Chinese, Korean, Vietnamese, Thai, Indonesian, Malay: single category.
        b"ja" | b"zh" | b"ko" | b"vi" | b"th" | b"id" | b"ms" => PluralCategory::Other,
        // French: 0 and 1 are `one`.
        b"fr" => {
            if n <= 1 {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
        // Russian / Ukrainian: 1->one, 2..4->few, 0/5..9/11..14->many.
        b"ru" | b"uk" => {
            let mod10 = n % 10;
            let mod100 = n % 100;
            if mod10 == 1 && mod100 != 11 {
                PluralCategory::One
            } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                PluralCategory::Few
            } else {
                PluralCategory::Many
            }
        }
        // English, German, Spanish, Italian, Dutch, Swedish, and default.
        _ => {
            if n == 1 {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
    }
}

/// One selector match key in a compiled MF2 `.match` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MatchKey {
    /// Exact string or numeric literal (`"admin"`, `"0"`, `"1"`).
    Exact(String),
    /// CLDR plural category (`one`, `few`, `many`, `other`, etc.).
    Plural(PluralCategory),
    /// Required wildcard fallback (`*`).
    Wildcard,
}

/// One compiled variant arm in an MF2 `.match` message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledVariant {
    /// Selector match key or wildcard.
    pub key: MatchKey,
    /// Validated simple-message pattern emitted when this arm matches.
    pub pattern: String,
}

/// Build-time compiled MF2 message: either a simple message or a `.match`
/// plural/select table (`LLP 1060`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompiledMessage {
    /// Simple interpolation message without `.match` branching.
    Simple(String),
    /// Compiled `.match` plural or select table.
    Match {
        /// Selector variable name (without `$`).
        selector: String,
        /// Whether `.input {$selector :number}` enables CLDR plural matching.
        numeric_plural: bool,
        /// Ordered compiled variant arms including the required `*` fallback.
        variants: Vec<CompiledVariant>,
    },
}

enum ParsedKey<'a> {
    Exact(&'a str),
    Plural(PluralCategory),
    Wildcard,
}

enum ParsedMessage<'a> {
    Simple(&'a str),
    Match {
        selector: &'a str,
        numeric_plural: bool,
    },
}

fn parse_message<'a>(
    text: &'a str,
    mut on_variant: impl FnMut(ParsedKey<'a>, &'a str),
) -> Result<ParsedMessage<'a>, String> {
    let trimmed = text.trim();
    if !trimmed.starts_with('.') {
        validate_message(text)?;
        return Ok(ParsedMessage::Simple(text));
    }
    let mut lines = trimmed
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .peekable();
    let mut numeric_selector: Option<&'a str> = None;
    if let Some(first) = lines.peek().copied() {
        if let Some(rest) = first.strip_prefix(".input") {
            lines.next();
            let rest = rest.trim();
            let inner = rest
                .strip_prefix('{')
                .and_then(|s| s.strip_suffix('}'))
                .ok_or_else(|| "MF2 `.input` must wrap `{$name :number}` in braces".to_string())?
                .trim();
            let mut parts = inner.split_whitespace();
            let var = parts
                .next()
                .and_then(|v| v.strip_prefix('$'))
                .filter(|v| !v.is_empty())
                .ok_or_else(|| "MF2 `.input` requires a `$name` selector".to_string())?;
            let func = parts.next().unwrap_or("");
            if func != ":number" || parts.next().is_some() {
                return Err(format!(
                    "MF2 `.input` supports only `:number` for pre-pixel plurals, got `{inner}`"
                ));
            }
            numeric_selector = Some(var);
        }
    }
    let match_line = lines
        .next()
        .ok_or_else(|| "MF2 message with `.input` must be followed by `.match`".to_string())?;
    let selector_raw = match_line
        .strip_prefix(".match")
        .ok_or_else(|| format!("expected `.match`, found `{match_line}`"))?
        .trim();
    let selector = selector_raw
        .strip_prefix('$')
        .filter(|s| !s.is_empty() && !s.contains(char::is_whitespace))
        .ok_or_else(|| format!("MF2 `.match` requires one `$selector`, got `{selector_raw}`"))?;
    let numeric_plural = numeric_selector == Some(selector);
    if let Some(input_var) = numeric_selector {
        if input_var != selector {
            return Err(format!(
                "MF2 `.input` variable `${input_var}` does not match `.match ${selector}`"
            ));
        }
    }

    let mut small_keys = [""; 8];
    let mut small_len = 0usize;
    let mut overflow_keys: Option<BTreeSet<&'a str>> = None;
    let mut has_wildcard = false;
    for arm in lines {
        let open = arm.find("{{").ok_or_else(|| {
            format!("MF2 variant `{arm}` must quote its pattern with `{{{{...}}}}`")
        })?;
        let key_str = arm[..open].trim();
        let pattern_part = arm[open + 2..].trim_end();
        let pattern = pattern_part
            .strip_suffix("}}")
            .ok_or_else(|| format!("MF2 variant `{arm}` is missing closing `}}}}`"))?;
        if key_str.is_empty() || key_str.contains(char::is_whitespace) {
            return Err(format!("invalid MF2 variant key `{key_str}`"));
        }
        let duplicate = if let Some(set) = overflow_keys.as_mut() {
            !set.insert(key_str)
        } else if small_keys[..small_len].contains(&key_str) {
            true
        } else if small_len < small_keys.len() {
            small_keys[small_len] = key_str;
            small_len += 1;
            false
        } else {
            let mut set: BTreeSet<&'a str> = small_keys.into_iter().collect();
            let inserted = set.insert(key_str);
            overflow_keys = Some(set);
            !inserted
        };
        if duplicate {
            return Err(format!("duplicate MF2 variant key `{key_str}`"));
        }
        validate_message(pattern)?;
        let key = if key_str == "*" {
            has_wildcard = true;
            ParsedKey::Wildcard
        } else if numeric_plural {
            if let Some(cat) = PluralCategory::parse(key_str) {
                ParsedKey::Plural(cat)
            } else if key_str.parse::<i64>().is_ok() {
                ParsedKey::Exact(key_str)
            } else {
                return Err(format!(
                    "numeric `.match` key `{key_str}` must be a CLDR plural category, integer, or `*`"
                ));
            }
        } else {
            ParsedKey::Exact(key_str)
        };
        on_variant(key, pattern);
    }
    if !has_wildcard {
        return Err("MF2 `.match` requires a `* {{...}}` wildcard fallback variant".into());
    }
    Ok(ParsedMessage::Match {
        selector,
        numeric_plural,
    })
}

/// Compile and validate an MF2 simple or `.match` (plural/select) message at
/// build time (`LLP 1060`).
///
/// Supported syntax:
/// - Simple messages accepted by [`validate_message`].
/// - Plural/select messages starting with optional `.input {$name :number}`
///   followed by `.match $name` and one or more `<key> {{<pattern>}}` arms,
///   including a required `* {{<fallback>}}` arm.
pub fn compile_message(text: &str) -> Result<CompiledMessage, String> {
    let mut variants = Vec::new();
    match parse_message(text, |key, pattern| {
        variants.push(CompiledVariant {
            key: match key {
                ParsedKey::Exact(k) => MatchKey::Exact(k.to_string()),
                ParsedKey::Plural(cat) => MatchKey::Plural(cat),
                ParsedKey::Wildcard => MatchKey::Wildcard,
            },
            pattern: pattern.to_string(),
        });
    })? {
        ParsedMessage::Simple(pat) => Ok(CompiledMessage::Simple(pat.to_string())),
        ParsedMessage::Match {
            selector,
            numeric_plural,
        } => Ok(CompiledMessage::Match {
            selector: selector.to_string(),
            numeric_plural,
            variants,
        }),
    }
}

enum SmallPlaceholders<'a> {
    Inline([&'a str; 4], u8),
    Heap(Vec<&'a str>),
}

impl<'a> SmallPlaceholders<'a> {
    fn from_sorted(items: &[&'a str]) -> Self {
        if items.len() <= 4 {
            let mut buf = [""; 4];
            buf[..items.len()].copy_from_slice(items);
            Self::Inline(buf, items.len() as u8)
        } else {
            Self::Heap(items.to_vec())
        }
    }

    fn as_slice(&self) -> &[&'a str] {
        match self {
            Self::Inline(buf, len) => &buf[..*len as usize],
            Self::Heap(v) => v,
        }
    }
}

fn collect_placeholders_into<'a>(text: &'a str, out: &mut Vec<&'a str>) -> Result<(), String> {
    out.clear();
    match parse_message(text, |_, pattern| out.extend(placeholders(pattern)))? {
        ParsedMessage::Simple(pat) => out.extend(placeholders(pat)),
        ParsedMessage::Match { selector, .. } => out.push(selector),
    }
    if out.len() > 1 {
        out.sort_unstable();
        out.dedup();
    }
    Ok(())
}

impl CompiledMessage {
    /// All distinct placeholder variable names referenced by this message
    /// (including `.match` selectors).
    pub fn referenced_placeholders(&self) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        match self {
            Self::Simple(pat) => {
                for p in placeholders(pat) {
                    names.insert(p.to_string());
                }
            }
            Self::Match {
                selector, variants, ..
            } => {
                names.insert(selector.clone());
                for v in variants {
                    for p in placeholders(&v.pattern) {
                        names.insert(p.to_string());
                    }
                }
            }
        }
        names
    }

    /// Evaluate the compiled message deterministically for `locale` with zero
    /// JavaScript execution (`LLP 1209.006` D2).
    pub fn evaluate<'v>(
        &self,
        locale: &str,
        value: impl Fn(&str) -> Option<&'v str>,
        limit: usize,
    ) -> Option<String> {
        match self {
            Self::Simple(pat) => fill(pat, value, limit),
            Self::Match {
                selector,
                numeric_plural,
                variants,
            } => {
                let raw = value(selector).unwrap_or("");
                let key = if *numeric_plural { raw.trim() } else { raw };
                let mut category = None;
                let mut plural = None;
                let mut wildcard = None;
                for variant in variants {
                    match &variant.key {
                        MatchKey::Exact(k) if k == key => {
                            return fill(&variant.pattern, value, limit)
                        }
                        MatchKey::Plural(cat) if *numeric_plural && plural.is_none() => {
                            let target = category.get_or_insert_with(|| {
                                key.parse::<i64>().ok().map(|n| plural_category(locale, n))
                            });
                            if *target == Some(*cat) {
                                plural = Some(variant);
                            }
                        }
                        MatchKey::Wildcard if wildcard.is_none() => wildcard = Some(variant),
                        _ => {}
                    }
                }
                let chosen = plural.or(wildcard)?;
                fill(&chosen.pattern, value, limit)
            }
        }
    }
}

/// Compile-time catalog diagnostic (`LLP 1060`, `LLP 1209.006` D2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogIssue {
    /// A key referenced by Contract is missing from `locale`.
    MissingKey {
        /// Locale tag missing the key.
        locale: String,
        /// Missing string key.
        key: String,
    },
    /// A catalog key is not referenced by any `t(...)` expression.
    UnusedKey {
        /// Locale tag holding the unused key.
        locale: String,
        /// Unused string key.
        key: String,
    },
    /// A catalog entry failed MF2 compilation/validation.
    InvalidMessage {
        /// Locale tag holding the invalid entry.
        locale: String,
        /// String key holding the invalid entry.
        key: String,
        /// Compiler refusal message.
        error: String,
    },
    /// Translated entry references different placeholders than the base locale.
    PlaceholderMismatch {
        /// Locale tag with mismatched placeholders.
        locale: String,
        /// String key with mismatched placeholders.
        key: String,
        /// Placeholder set in the base locale.
        expected: Vec<String>,
        /// Placeholder set in `locale`.
        found: Vec<String>,
    },
    /// Accessibility label key remained identical to the base locale text.
    UntranslatedAxLabel {
        /// Non-base locale tag.
        locale: String,
        /// Accessibility label string key.
        key: String,
    },
}

/// Audit all declared locale catalogs at compile time for missing keys, unused
/// keys, invalid MF2 messages, placeholder mismatches, and untranslated
/// accessibility labels (`LLP 1060`, `LLP 1209.006` D2).
pub fn audit_locale_catalogs(
    base_locale: &str,
    catalogs: &BTreeMap<String, BTreeMap<String, String>>,
    referenced_keys: &BTreeSet<String>,
    ax_label_keys: &BTreeSet<String>,
) -> Vec<CatalogIssue> {
    let mut issues = Vec::new();
    let Some(base) = catalogs.get(base_locale) else {
        for key in referenced_keys {
            issues.push(CatalogIssue::MissingKey {
                locale: base_locale.to_string(),
                key: key.clone(),
            });
        }
        return issues;
    };

    let mut base_placeholders: BTreeMap<&str, SmallPlaceholders<'_>> = BTreeMap::new();
    let mut scratch: Vec<&str> = Vec::new();
    for (key, msg) in base {
        if !referenced_keys.contains(key) {
            issues.push(CatalogIssue::UnusedKey {
                locale: base_locale.to_string(),
                key: key.clone(),
            });
        }
        match collect_placeholders_into(msg, &mut scratch) {
            Ok(()) => {
                base_placeholders.insert(key.as_str(), SmallPlaceholders::from_sorted(&scratch));
            }
            Err(error) => issues.push(CatalogIssue::InvalidMessage {
                locale: base_locale.to_string(),
                key: key.clone(),
                error,
            }),
        }
    }
    for key in referenced_keys {
        if !base.contains_key(key) {
            issues.push(CatalogIssue::MissingKey {
                locale: base_locale.to_string(),
                key: key.clone(),
            });
        }
    }

    for (locale, entries) in catalogs {
        if locale == base_locale {
            continue;
        }
        for key in referenced_keys {
            match entries.get(key) {
                None => issues.push(CatalogIssue::MissingKey {
                    locale: locale.clone(),
                    key: key.clone(),
                }),
                Some(translated) => {
                    match collect_placeholders_into(translated, &mut scratch) {
                        Ok(()) => {
                            if let Some(expected) = base_placeholders.get(key.as_str()) {
                                if scratch.as_slice() != expected.as_slice() {
                                    issues.push(CatalogIssue::PlaceholderMismatch {
                                        locale: locale.clone(),
                                        key: key.clone(),
                                        expected: expected
                                            .as_slice()
                                            .iter()
                                            .map(|s| (*s).to_string())
                                            .collect(),
                                        found: scratch.iter().map(|s| (*s).to_string()).collect(),
                                    });
                                }
                            }
                        }
                        Err(error) => issues.push(CatalogIssue::InvalidMessage {
                            locale: locale.clone(),
                            key: key.clone(),
                            error,
                        }),
                    }
                    if ax_label_keys.contains(key)
                        && base.get(key).is_some_and(|b| b.trim() == translated.trim())
                    {
                        issues.push(CatalogIssue::UntranslatedAxLabel {
                            locale: locale.clone(),
                            key: key.clone(),
                        });
                    }
                }
            }
        }
        for key in entries.keys() {
            if !referenced_keys.contains(key) {
                issues.push(CatalogIssue::UnusedKey {
                    locale: locale.clone(),
                    key: key.clone(),
                });
            }
        }
    }

    issues
}

/// Deterministic pseudo-localization (`LLP 1209.006` D2): accents literal text,
/// expands length by ~35% with padding, and wraps in `[...]` while preserving
/// `{name}` / `{$name}` placeholders intact for `exact verify --pseudo-locale`.
pub fn pseudo_localize(text: &str) -> String {
    let mut out = String::with_capacity(text.len().saturating_mul(2).saturating_add(8));
    out.push('[');
    let mut literal_chars = 0usize;
    let mut start = 0;
    let mut chars = text.char_indices();
    while let Some((i, c)) = chars.next() {
        if c == '{' {
            chars.find(|&(_, c)| c == '}');
            continue;
        }
        literal_chars += 1;
        let accent = match c {
            'a' => 'á',
            'e' => 'é',
            'i' => 'í',
            'o' => 'ó',
            'u' => 'ú',
            'A' => 'Á',
            'E' => 'É',
            'I' => 'Í',
            'O' => 'Ó',
            'U' => 'Ú',
            _ => continue,
        };
        out.push_str(&text[start..i]);
        out.push(accent);
        start = i + c.len_utf8();
    }
    out.push_str(&text[start..]);
    let extra = (literal_chars * 35).div_ceil(100);
    if extra > 0 {
        out.push(' ');
        for _ in 0..extra / 2 {
            out.push_str("·x");
        }
        if extra % 2 != 0 {
            out.push('·');
        }
    }
    out.push(']');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mf2_match_plural_compiles_and_evaluates_english_japanese_and_arabic() {
        let ar_msg = "\
.input {$count :number}
.match $count
zero {{لا توجد عناصر}}
one {{عنصر واحد}}
two {{عنصران}}
few {{{$count} عناصر}}
many {{{$count} عنصرًا}}
* {{{$count} عنصر}}";
        let compiled = compile_message(ar_msg).expect("Arabic 6-form plural compiles");
        assert_eq!(
            compiled.evaluate("ar", |_| Some("0"), 256).as_deref(),
            Some("لا توجد عناصر")
        );
        assert_eq!(
            compiled.evaluate("ar", |_| Some("1"), 256).as_deref(),
            Some("عنصر واحد")
        );
        assert_eq!(
            compiled.evaluate("ar", |_| Some("2"), 256).as_deref(),
            Some("عنصران")
        );
        assert_eq!(
            compiled.evaluate("ar", |_| Some("5"), 256).as_deref(),
            Some("5 عناصر")
        );
        assert_eq!(
            compiled.evaluate("ar", |_| Some("15"), 256).as_deref(),
            Some("15 عنصرًا")
        );
        assert_eq!(
            compiled.evaluate("ar", |_| Some("100"), 256).as_deref(),
            Some("100 عنصر")
        );

        let en_msg = "\
.input {$count :number}
.match $count
one {{1 item}}
* {{{count} items}}";
        let en = compile_message(en_msg).expect("English plural compiles");
        assert_eq!(
            en.evaluate("en-US", |_| Some("1"), 64).as_deref(),
            Some("1 item")
        );
        assert_eq!(
            en.evaluate("en-US", |_| Some("4"), 64).as_deref(),
            Some("4 items")
        );
        // Japanese uses single `other` category, falling straight to `*`.
        assert_eq!(
            en.evaluate("ja", |_| Some("1"), 64).as_deref(),
            Some("1 items")
        );
    }

    #[test]
    fn mf2_match_select_and_seeded_invalid_match_refusals() {
        let select = "\
.match $role
admin {{Administrator {name}}}
* {{Member {name}}}";
        let compiled = compile_message(select).expect("select compiles");
        assert_eq!(
            compiled
                .evaluate(
                    "en",
                    |k| match k {
                        "role" => Some("admin"),
                        "name" => Some("Ada"),
                        _ => None,
                    },
                    64
                )
                .as_deref(),
            Some("Administrator Ada")
        );

        // Seeded: missing wildcard `*` arm is refused.
        let missing_wildcard = ".match $role\nadmin {{Admin}}";
        assert!(compile_message(missing_wildcard).is_err());

        // Seeded: invalid plural category on numeric match is refused.
        let bad_cat = ".input {$n :number}\n.match $n\nseveral {{Nope}}\n* {{Other}}";
        assert!(compile_message(bad_cat).is_err());

        // Seeded: duplicate key is refused (both within and past inline stack cap).
        let dup = ".match $role\nadmin {{A}}\nadmin {{B}}\n* {{C}}";
        assert!(compile_message(dup).is_err());
        let dup_many = ".match $role\nk0 {{0}}\nk1 {{1}}\nk2 {{2}}\nk3 {{3}}\nk4 {{4}}\nk5 {{5}}\nk6 {{6}}\nk7 {{7}}\nk8 {{8}}\nk0 {{dup}}\n* {{*}}";
        assert!(compile_message(dup_many).is_err());
        let ok_many = ".match $role\nk0 {{0}}\nk1 {{1}}\nk2 {{2}}\nk3 {{3}}\nk4 {{4}}\nk5 {{5}}\nk6 {{6}}\nk7 {{7}}\nk8 {{8}}\n* {{*}}";
        assert!(compile_message(ok_many).is_ok());
    }

    #[test]
    fn catalog_audit_catches_missing_unused_mismatch_and_untranslated_ax_labels() {
        let mut catalogs = BTreeMap::new();
        catalogs.insert(
            "en".to_string(),
            BTreeMap::from([
                ("greeting".to_string(), "Hello {name}".to_string()),
                ("close.ax".to_string(), "Close dialog".to_string()),
                ("dead.key".to_string(), "Unused".to_string()),
            ]),
        );
        catalogs.insert(
            "ar".to_string(),
            BTreeMap::from([
                ("greeting".to_string(), "مرحبا {wrong_arg}".to_string()),
                ("close.ax".to_string(), "Close dialog".to_string()),
            ]),
        );
        let referenced = BTreeSet::from([
            "greeting".to_string(),
            "close.ax".to_string(),
            "missing.key".to_string(),
        ]);
        let ax = BTreeSet::from(["close.ax".to_string()]);
        let issues = audit_locale_catalogs("en", &catalogs, &referenced, &ax);
        assert!(issues.contains(&CatalogIssue::UnusedKey {
            locale: "en".into(),
            key: "dead.key".into(),
        }));
        assert!(issues.contains(&CatalogIssue::MissingKey {
            locale: "en".into(),
            key: "missing.key".into(),
        }));
        assert!(issues.contains(&CatalogIssue::MissingKey {
            locale: "ar".into(),
            key: "missing.key".into(),
        }));
        assert!(issues.contains(&CatalogIssue::UntranslatedAxLabel {
            locale: "ar".into(),
            key: "close.ax".into(),
        }));
        assert!(issues.iter().any(|i| matches!(
            i,
            CatalogIssue::PlaceholderMismatch { locale, key, .. } if locale == "ar" && key == "greeting"
        )));
    }

    #[test]
    fn pseudo_localize_expands_text_and_preserves_placeholders() {
        assert_eq!(pseudo_localize(""), "[]");
        let out = pseudo_localize("Save {count} items");
        assert!(out.starts_with('[') && out.ends_with(']'));
        assert!(out.contains("{count}"));
        assert!(out.chars().count() >= "Save {count} items".chars().count() + 4);
    }

    #[test]
    fn plural_category_and_single_pass_match_preserve_exact_precedence() {
        let cases = [
            ("AR-sa", 0, PluralCategory::Zero),
            ("Ar_EG", 2, PluralCategory::Two),
            ("ar", 7, PluralCategory::Few),
            ("ar", 50, PluralCategory::Many),
            ("ar", 101, PluralCategory::Other),
            ("FR-CA", 0, PluralCategory::One),
            ("fr", 2, PluralCategory::Other),
            ("RU_ru", 21, PluralCategory::One),
            ("uk", 12, PluralCategory::Many),
            ("uk", 24, PluralCategory::Few),
            ("JA-JP", 1, PluralCategory::Other),
            ("ZH_Hans", 1, PluralCategory::Other),
            ("EN-US", -1, PluralCategory::One),
            ("eng", 1, PluralCategory::One),
            ("", 2, PluralCategory::Other),
        ];
        for (loc, n, expected) in cases {
            assert_eq!(plural_category(loc, n), expected, "locale={loc} n={n}");
        }
        let msg = compile_message(
            ".input {$n :number}\n.match $n\none {{plural-one}}\n* {{fallback}}\n1 {{exact-one}}",
        )
        .unwrap();
        assert_eq!(
            msg.evaluate("en-US", |_| Some(" 1 "), 64).as_deref(),
            Some("exact-one")
        );
        assert_eq!(
            msg.evaluate("fr", |_| Some("0"), 64).as_deref(),
            Some("plural-one")
        );
        assert_eq!(
            msg.evaluate("en-US", |_| Some("not-a-number"), 64)
                .as_deref(),
            Some("fallback")
        );
        let select = compile_message(".match $n\n* {{fallback}}\n1 {{exact}}").unwrap();
        assert_eq!(
            select.evaluate("en", |_| Some("1"), 64).as_deref(),
            Some("exact")
        );
        assert_eq!(
            select.evaluate("en", |_| Some(" 1 "), 64).as_deref(),
            Some("fallback")
        );
    }
}
