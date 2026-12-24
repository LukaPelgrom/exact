use exact_apple_tool::build::{self, resident::Publication, resident::Resident, Options, Product};
use exact_apple_tool::{Failure, Result};
use std::path::Path;

pub struct Products {
    pub development: Result<Publication>,
    pub release: Result<Product>,
}

pub fn build_both(source: &Path, out: &Path) -> Products {
    let development = build_development("navigation-forms", source, &out.join("stamped"));
    let release = build_release(source);
    Products {
        development,
        release,
    }
}

pub fn guarded_source(scratch: &Path, retained: usize) -> Result<std::path::PathBuf> {
    use std::fmt::Write as _;
    let mut pushes = String::from("    let visits0 = nav\n");
    for n in 1..retained {
        writeln!(
            pushes,
            "    let visits{n} = push(visits{}, \"/visit/{n}\")",
            n - 1
        )
        .unwrap();
    }
    write!(pushes, "    nav = visits{}", retained - 1).unwrap();
    let fixture = replace_once(
        include_str!("back_guards.contract"),
        "    nav = push(nav, \"/visit/1\")",
        &pushes,
    )?;
    let source = scratch.join(format!("back-{retained}.contract"));
    std::fs::write(&source, fixture).map_err(|error| error.to_string())?;
    Ok(source)
}

pub fn guard_product(source: &Path, retained: usize, development: bool) -> Result<Product> {
    build::build_app_from(
        Options {
            simulator: true,
            development,
            reference: false,
        },
        &format!("back-guards-{retained}"),
        source,
    )
}

pub fn build_release(source: &Path) -> Result<Product> {
    release_named("navigation-forms", source)
}

pub fn counted_source(source: &Path, out: &Path) -> Result<()> {
    use std::fs;
    fs::create_dir_all(out.join("data")).map_err(|error| error.to_string())?;
    fs::copy(source.join("app.json"), out.join("app.json")).map_err(|error| error.to_string())?;
    for fixture in fs::read_dir(source.join("data")).map_err(|error| error.to_string())? {
        let fixture = fixture.map_err(|error| error.to_string())?;
        fs::copy(fixture.path(), out.join("data").join(fixture.file_name()))
            .map_err(|error| error.to_string())?;
    }
    let original =
        fs::read_to_string(source.join("app.contract")).map_err(|error| error.to_string())?;
    let variant = replace_once(
        &original,
        "  state saveOf = 0",
        "  state saveOf = 0\n  state submitInvocations = 0",
    )?;
    let variant = replace_once(
        &variant,
        "  action save:\n",
        "  action submitQuantity:\n    submitInvocations = submitInvocations + 1\n    save()\n  action save:\n",
    )?;
    let variant = replace_once(
        &variant,
        "input=editQuantity\n                        submit=save\n",
        "input=editQuantity\n                        submit=submitQuantity\n",
    )?;
    let variant = replace_once(
        &variant,
        "                      text \"Quantity\"",
        "                      text `Submits: ${submitInvocations}`\n                      text \"Quantity\"",
    )?;
    fs::write(out.join("app.contract"), variant).map_err(|error| error.to_string())?;
    Ok(())
}

fn release_named(name: &str, source: &Path) -> Result<Product> {
    let options = Options {
        simulator: true,
        development: false,
        reference: false,
    };
    let build = || build::build_app_from(options, name, &source.join("app.contract"));
    match build() {
        Err(Failure::Environment(message)) if message.contains("catalogue for inputs") => {
            build::prebuild(true)?;
            build()
        }
        result => result,
    }
}

pub fn seeded_source(source: &Path, out: &Path) -> Result<()> {
    use std::fs;
    fs::create_dir_all(out).map_err(|error| error.to_string())?;
    fs::copy(source.join("app.json"), out.join("app.json")).map_err(|error| error.to_string())?;
    let original =
        fs::read_to_string(source.join("app.contract")).map_err(|error| error.to_string())?;
    let with_echo = replace_once(
        &original,
        "  mutation saved as shape Item refreshes list, item",
        "  mutation saved as shape Item refreshes list, item then echoSave\n  mutation echo as shape Item",
    )?;
    let variant = replace_once(
        &with_echo,
        "  action leave:\n",
        "  action echoSave:\n    send echo = updateItem(itemId, \"Duplicate\", 0)\n  action leave:\n",
    )?;
    let variant = replace_once(
        &variant,
        "  action leave:\n    if dirty:\n      showModal(\"discard\")\n    else:\n      discard()",
        "  action leave:\n    discard()",
    )?;
    let variant = replace_once(
        &variant,
        "input=editTitle\n",
        "input=editTitle\n                        submit=save\n                        enterkeyhint=\"done\"\n",
    )?;
    let variant = replace_once(
        &variant,
        "inputmode=\"numeric\"",
        "inputmode=(quantity == \"37\" ? \"text\" : \"decimal\")",
    )?;
    fs::write(out.join("app.contract"), variant).map_err(|error| error.to_string())?;
    Ok(())
}

pub fn without_submit_source(source: &Path, out: &Path) -> Result<()> {
    use std::fs;
    fs::create_dir_all(out).map_err(|error| error.to_string())?;
    fs::copy(source.join("app.json"), out.join("app.json")).map_err(|error| error.to_string())?;
    let original =
        fs::read_to_string(source.join("app.contract")).map_err(|error| error.to_string())?;
    let variant = replace_once(
        &original,
        "input=editQuantity\n                        submit=submitQuantity\n",
        "input=editQuantity\n",
    )?;
    let variant = replace_once(
        &variant,
        "navigationBack=\"back\"",
        "navigationBack=(title == \"No guard\" ? \"\" : \"back\")",
    )?;
    fs::write(out.join("app.contract"), variant).map_err(|error| error.to_string())?;
    Ok(())
}

pub(super) fn replace_once(source: &str, anchor: &str, seeded: &str) -> Result<String> {
    let occurrences = source.matches(anchor).count();
    if occurrences != 1 {
        return Err(format!("seed anchor {anchor:?} matched {occurrences} times").into());
    }
    Ok(source.replacen(anchor, seeded, 1))
}

pub fn seeded_development(source: &Path, out: &Path) -> Result<Publication> {
    build_development("navigation-forms-seed", source, out)
}

pub fn build_development(name: &str, source: &Path, out: &Path) -> Result<Publication> {
    Resident::preflight(name, source)?;
    Resident::launch(name, out, source)
}

pub fn seeded_release(source: &Path) -> Result<Product> {
    release_named("navigation-forms-seed", source)
}

pub fn without_submit_release(source: &Path) -> Result<Product> {
    release_named("navigation-forms-without-submit", source)
}
