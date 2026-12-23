use std::{fs, path::Path, process::Command};

fn publish(work: &Path, prepare: &str) {
    assert!(bun("emitted.mjs", prepare, work)
        .status()
        .unwrap()
        .success());
    let mut refusals = Vec::new();
    let mut publications = 0;
    for input in fs::read_dir(work).unwrap() {
        let app = input.unwrap().path();
        let name = app.file_name().unwrap().to_string_lossy();
        let profiles: &[(bool, &str)] = if name.starts_with("delivery-") {
            &[(true, "development"), (false, "release")]
        } else if name.starts_with("trip-")
            || name.starts_with("kept-")
            || name.starts_with("scalar-")
            || name.starts_with("one-route-")
        {
            &[(true, "site"), (false, "release")]
        } else {
            &[(true, "site")]
        };
        for &(development, profile) in profiles {
            let result = exact_static_web::build(&exact_static_web::Build {
                out: app.join(profile),
                app: app.clone(),
                development,
                fragment: None,
            });
            publications += 1;
            let expected_note = name.starts_with("kept-private-");
            let findings_match = match result.findings.as_slice() {
                [] => !expected_note,
                [finding] => expected_note && finding.id == "web.kept-values-disabled",
                _ => false,
            };
            if result.exit_code != 0 || !findings_match {
                refusals.push(format!("{app:?}/{profile}: {:?}", result.findings));
            }
        }
    }
    assert!(publications > 0);
    assert!(refusals.is_empty(), "{}", refusals.join("\n"));
}

fn bun(script: &str, step: &str, work: &Path) -> Command {
    let root = super::generate::root();
    let mut command = Command::new("bun");
    command
        .arg(root.join("web/tests/routes/model").join(script))
        .arg(step)
        .arg(work)
        .current_dir(root);
    command
}

#[test]
#[ignore = "The route model comparison has its own gate unit"]
fn route_model_emitted() {
    let work = tempfile::tempdir().unwrap();
    publish(work.path(), "--prepare");
    assert!(bun("emitted.mjs", "--compare", work.path())
        .status()
        .unwrap()
        .success());
}

fn check_delivery_orders(args: &[&str]) {
    let work = tempfile::tempdir().unwrap();
    publish(work.path(), "--prepare-orders");
    assert!(bun("delivery-orders.mjs", "--check", work.path())
        .args(args)
        .status()
        .unwrap()
        .success());
}

#[test]
#[ignore = "The delivery order sample has its own gate unit"]
fn route_model_delivery_orders_sample() {
    check_delivery_orders(&["--sample"]);
}

#[test]
#[ignore = "The full delivery order comparison runs hourly"]
fn route_model_delivery_orders() {
    check_delivery_orders(&[]);
}

#[test]
#[ignore = "Used by the delivery order recorder and source comparator"]
fn route_model_publish_orders() {
    let retained = std::env::var_os("EXACT_ROUTE_ORDER_PUBLICATIONS")
        .expect("set EXACT_ROUTE_ORDER_PUBLICATIONS to an empty publication directory");
    let work = Path::new(&retained);
    fs::create_dir_all(work).unwrap();
    assert!(
        fs::read_dir(work).unwrap().next().is_none(),
        "use an empty publication directory"
    );
    publish(work, "--prepare-orders");
}
