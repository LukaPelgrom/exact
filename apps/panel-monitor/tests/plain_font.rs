//! This app leaves out `bitmap-wrap`. The host's own tests select it, so check here what a
//! build without the grapheme tables opens. One Cargo command that tests both packages links
//! the tables here too.
use exact_linux::{font::BREAKS_WORDS, Host};

fn open(content: &str) -> Result<(), String> {
    let source = format!(
        r#"component App:
  state note = "a note"
  action edit(value: string):
    note = value
  view:
    column:
      {content}
"#
    );
    let plan = contract::compile(&source).unwrap();
    let host: Result<Host<()>, _> = Host::boot(plan, "/", (), (), (320, 200));
    host.map(|_| ())
}

#[test]
fn seeded_a_textarea_opens_and_a_label_that_breaks_words_is_refused() {
    open(r#"textarea value=note input=edit aria-label="Note""#).unwrap();
    open(r#"text note overflow-wrap="normal""#).unwrap();
    for refused in [
        r#"text note overflow-wrap="anywhere""#,
        r#"text note overflow-wrap=(note == "" ? "normal" : "break-word")"#,
    ] {
        match open(refused) {
            Ok(()) => assert!(BREAKS_WORDS, "opened {refused}"),
            Err(reason) => {
                assert!(!BREAKS_WORDS && reason.contains("--features bitmap-wrap"));
            }
        }
    }
}
