//! The recipes and the patterns, answered by name (LLP 1116.021 D1): a
//! recipe (`docs/recipes/<name>.md`) prints whole, a pattern
//! (`docs/patterns/<name>`) its starter comment and how to write it, so the
//! names a screen needs are one call. A recipe or pattern added under `docs/`
//! is added here; a test holds the two lists to the directories.

macro_rules! recipe {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!("../../../reference/docs/recipes/", $name, ".md")),
        )
    };
}

macro_rules! pattern {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!(
                "../../../reference/docs/patterns/",
                $name,
                "/app.contract"
            )),
        )
    };
}

pub const RECIPES: &[(&str, &str)] = &[
    recipe!("after-a-write"),
    recipe!("app-json"),
    recipe!("background-work"),
    recipe!("chat-header"),
    recipe!("chat-thread"),
    recipe!("combobox"),
    recipe!("content-design"),
    recipe!("corner-overlay"),
    recipe!("dates-and-days"),
    recipe!("declared-source"),
    recipe!("device"),
    recipe!("edit-sheet"),
    recipe!("editable-rows"),
    recipe!("error-alert"),
    recipe!("fetch-loading-error"),
    recipe!("files-and-grants"),
    recipe!("first-launch"),
    recipe!("foldables"),
    recipe!("functions"),
    recipe!("gpu-module"),
    recipe!("grouped-form"),
    recipe!("ios-driving"),
    recipe!("keyboard-and-focus"),
    recipe!("list-rows"),
    recipe!("long-lists"),
    recipe!("long-text"),
    recipe!("mobile-build"),
    recipe!("money"),
    recipe!("motion"),
    recipe!("native-module"),
    recipe!("native-views"),
    recipe!("navigation-stack"),
    recipe!("number-field"),
    recipe!("numeric-readout"),
    recipe!("oauth"),
    recipe!("persisted-setting"),
    recipe!("phone-manifest"),
    recipe!("porting-and-release"),
    recipe!("ports-and-browsers"),
    recipe!("random-and-shuffle"),
    recipe!("random-rolls"),
    recipe!("responsive-columns"),
    recipe!("rest-backend"),
    recipe!("properties"),
    recipe!("second-window"),
    recipe!("sequencer"),
    recipe!("settings-window"),
    recipe!("shipped-data"),
    recipe!("sign-in"),
    recipe!("socket-ticket"),
    recipe!("suspending-feed"),
    recipe!("symbols"),
    recipe!("tabs"),
    recipe!("forma"),
    recipe!("tests"),
    recipe!("theme"),
    recipe!("timer-in-a-component"),
    recipe!("timer-that-survives-relaunch"),
    recipe!("timers"),
    recipe!("tips"),
    recipe!("tools"),
    recipe!("waveform-and-tail"),
    recipe!("web-look"),
    recipe!("website"),
];

pub const PATTERNS: &[(&str, &str)] = &[
    pattern!("chat"),
    pattern!("dashboard"),
    pattern!("list-detail"),
    pattern!("one-screen"),
    pattern!("rest"),
    pattern!("site"),
    pattern!("tabs"),
];

/// Grammar words a recipe is the answer to, which builders looked up by the word:
/// `sequence` for sequencing and `keyframes` for motion.
const ALIASES: &[(&str, &str)] = &[
    ("exactViewport", "foldables"),
    ("every", "timers"),
    ("after", "timers"),
    ("tolerance", "timers"),
    ("sequence", "sequencer"),
    ("keyframes", "motion"),
    ("@keyframes", "motion"),
    ("tool", "tools"),
];

/// The recipe a name looks up, as a builder may write it (`grouped-form`,
/// `grouped-form.md`, its path, a word in [`ALIASES`]): its name and its
/// whole text.
pub fn recipe(name: &str) -> Option<(&'static str, &'static str)> {
    let base = name.rsplit('/').next().unwrap_or(name);
    let stem = base.strip_suffix(".md").unwrap_or(base);
    let stem = ALIASES
        .iter()
        .find(|(a, _)| *a == stem)
        .map_or(stem, |(_, r)| r);
    RECIPES
        .iter()
        .find(|(n, _)| *n == stem)
        .map(|(n, text)| (*n, without_banner(text)))
}

fn without_banner(text: &'static str) -> &'static str {
    let Some(rest) = text.strip_prefix("<!-- Published on exact.expo.dev") else {
        return text;
    };
    match rest.split_once("-->") {
        Some((banner, body)) if !banner.contains('\n') => {
            body.trim_start_matches([' ', '\t', '\r', '\n'])
        }
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::without_banner;

    #[test]
    fn without_banner_strips_only_a_leading_published_notice() {
        assert_eq!(
            without_banner("<!-- Published on exact.expo.dev. -->\n\n# Recipe: a\n"),
            "# Recipe: a\n"
        );
        assert_eq!(
            without_banner(
                "<!-- Published on exact.expo.dev. -->\n# Recipe: a\n<!-- check: app -->\n\nbody\n"
            ),
            "# Recipe: a\n<!-- check: app -->\n\nbody\n"
        );
        assert_eq!(
            without_banner("<!-- Published on exact.expo.dev. -->\r\n\r\n# Recipe: a\r\n"),
            "# Recipe: a\r\n"
        );
        let non_banner = "<!-- check: app -->\n\n# Recipe: a\n";
        assert_eq!(without_banner(non_banner), non_banner);
        let unclosed = "<!-- Published on exact.expo.dev.\n# Recipe: a\n<!-- check: app -->\n\n";
        assert_eq!(without_banner(unclosed), unclosed);
    }
}

/// A pattern's name and its summary: the first sentence of the comment its
/// `app.contract` opens with (`// Starter: …`), without the comment marks.
pub fn pattern(name: &str) -> Option<(&'static str, String)> {
    let (name, source) = PATTERNS.iter().copied().find(|(n, _)| *n == name)?;
    let comment: Vec<&str> = source
        .lines()
        .map_while(|l| l.strip_prefix("//"))
        .map(str::trim)
        .collect();
    let comment = comment.join(" ");
    let about = comment.strip_prefix("Starter: ").unwrap_or(&comment);
    let first = about.split_once(". ").map_or(about, |(s, _)| s);
    Some((name, format!("{}.", first.trim_end_matches('.'))))
}
