use super::super::checkpoint::walk_publications;
use super::{
    build, json, prepare_native, root, shown_label, source_with, Options, Path, Result, Value,
};

fn editors(record: &Value) -> Vec<(&str, &str)> {
    let states = record["walk"].as_array().expect("field checkpoints");
    let model = ["hello", "ab", "Assigned"];
    assert_eq!(states.len(), model.len());
    states
        .iter()
        .zip(model)
        .map(|(state, value)| {
            assert!(shown_label(state, &format!("Model: {value}")), "{state}");
            for name in ["Edit", "Mirror", "Assign"] {
                assert_eq!(state["hits"][name], name, "{name} unreachable at {value}");
            }
            (
                state["edit"]["text"].as_str().expect("settled editor"),
                state["mirroredEdit"].as_str().expect("bound mirror"),
            )
        })
        .collect()
}

fn compare(
    development: &[(&str, &str)],
    release: &[(&str, &str)],
) -> std::result::Result<(), String> {
    for (step, (live, published)) in ["launch", "queued edits", "assignment"]
        .into_iter()
        .zip(development.iter().zip(release))
    {
        if live != published {
            return Err(format!(
                "after {step} editor and mirror in development={}/{} release={}/{}",
                live.0, live.1, published.0, published.1
            ));
        }
    }
    Ok(())
}

#[test]
#[ignore = "compares bound UIKit fields across both publications on the simulator"]
fn bound_edits_agree_in_development_and_release() -> Result<()> {
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert_eq!(
        root(),
        checkout.canonicalize().expect("workspace exists"),
        "unset EXACT_TOOLCHAIN_ROOT to check the simulator host from this checkout"
    );
    prepare_native()?;
    let source = source_with(
        include_str!("field_writer.contract"),
        "field-writer",
        "",
        false,
        false,
    );
    let build = |development| {
        build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "phase-field-writer",
            &source,
        )
    };
    let release = build(false)?;
    let development = build(true)?;
    let steps = [json!({"edits":"ignored,ab"}), json!({"press":"Assign"})];
    let [published, live, skipped] = walk_publications(
        "field-writer",
        &steps,
        &release,
        &development,
        (&development, "field-skips-bound-change"),
        Some("accessibility-extra-extra-extra-large"),
        |_| false,
    )?;
    let published = editors(&published);
    let live = editors(&live);
    eprintln!("field-writer release {published:?} development {live:?}");
    assert_eq!(
        published,
        [("hello", "hello"), ("ab", "ab"), ("Assigned", "Assigned")]
    );
    compare(&live, &published)?;
    let skipped = editors(&skipped);
    assert_eq!(
        skipped,
        [("hello", "hello"); 3],
        "the disabled writer must leave both fields at their initial value through assignment"
    );
    let reason =
        compare(&skipped, &published).expect_err("the skipped bound change went undetected");
    assert_eq!(
        reason,
        "after queued edits editor and mirror in development=hello/hello release=ab/ab"
    );
    eprintln!("seed refused: field-skips-bound-change :: {reason}");
    Ok(())
}
