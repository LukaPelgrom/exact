include!("../../applier_scope.rs");

use crate::{
    build::Product,
    failure::check_failed,
    ledger::{self, Ledger},
    root, Failure, Result,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[cfg(test)]
pub(crate) mod recording;

pub const EXECUTABLE_PAGE: u64 = 16 * 1024;
pub const BUNDLE_PAGE: u64 = 4 * 1024;
const COMPONENT_STEP: u64 = 4 * 1024;
const SMALL_COMPONENT_STEP: u64 = 1024;
const LARGE_COMPONENT_MINIMUM: u64 = 16 * 1024;

#[derive(Deserialize)]
struct Sizes {
    executable_bytes: u64,
    bundle_bytes: u64,
}

#[derive(Deserialize)]
struct ProductLimit {
    executable_bytes: u64,
    bundle_bytes: u64,
    #[serde(flatten)]
    groups: Ledger,
}

impl ProductLimit {
    fn totals(&self) -> [(&'static str, u64, u64); 2] {
        [
            ("executable_bytes", self.executable_bytes, EXECUTABLE_PAGE),
            ("bundle_bytes", self.bundle_bytes, BUNDLE_PAGE),
        ]
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ratchets {
    device: DeviceDebt,
    applier_lines: usize,
    swift_lines: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeviceDebt {
    hello: HelloDebt,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HelloDebt {
    owed: Option<u64>,
}

#[derive(Default)]
struct SizeCheck {
    failures: Vec<String>,
    advice: Vec<String>,
}

fn check_size(app: &str, measured: &Ledger, actual: &Sizes, limit: &ProductLimit) -> SizeCheck {
    let mut result = SizeCheck {
        failures: ledger::check(
            app,
            measured,
            &limit.groups,
            actual.executable_bytes,
            actual.bundle_bytes,
        ),
        ..SizeCheck::default()
    };
    for ((field, ceiling, page), now) in limit
        .totals()
        .into_iter()
        .zip([actual.executable_bytes, actual.bundle_bytes])
    {
        if now > ceiling {
            result.failures.push(format!(
                "{app} {field}: measured {now} bytes exceeds ceiling {ceiling} bytes. Remove bytes."
            ));
        } else if ceiling - now >= page {
            let next = now.div_ceil(page) * page;
            result.advice.push(format!(
                "{app} {field}: measured {now} bytes against ceiling {ceiling} bytes. Lower the ceiling to {next} bytes in apple/ledger.toml."
            ));
        }
    }
    result
}

fn device_limits() -> Result<BTreeMap<String, ProductLimit>> {
    parse_device_limits(include_str!("../../ledger.toml"))
}

fn parse_device_limits(text: &str) -> Result<BTreeMap<String, ProductLimit>> {
    let recorded: BTreeMap<String, ProductLimit> =
        toml::from_str(text).map_err(|error| format!("read apple/ledger.toml: {error}"))?;
    let mut failures = Vec::new();
    for (app, limit) in &recorded {
        let totals = limit
            .totals()
            .into_iter()
            .filter(|&(_, ceiling, step)| ceiling == 0 || ceiling % step != 0);
        let groups = limit.groups.iter().filter_map(|(group, &ceiling)| {
            let step = component_step(ceiling);
            (ceiling % step != 0).then_some((group.as_str(), ceiling, step))
        });
        for (field, ceiling, step) in totals.chain(groups) {
            failures.push(format!(
                "{app} {field}: ceiling {ceiling} bytes must align to {step} bytes. Correct apple/ledger.toml."
            ));
        }
    }
    if failures.is_empty() {
        Ok(recorded)
    } else {
        Err(failures.join("\n").into())
    }
}

fn component_step(bytes: u64) -> u64 {
    if bytes < LARGE_COMPONENT_MINIMUM {
        SMALL_COMPONENT_STEP
    } else {
        COMPONENT_STEP
    }
}

fn product_limit<'a>(
    recorded: &'a BTreeMap<String, ProductLimit>,
    app: &str,
) -> Result<&'a ProductLimit> {
    recorded
        .get(app)
        .ok_or_else(|| format!("record {app}'s ceilings in apple/ledger.toml").into())
}

/// Check one release fixture against the same ledger as the device suite.
pub fn check_product(app: &str, product: &Product) -> Result<()> {
    let recorded = device_limits()?;
    let bytes = Sizes {
        executable_bytes: product.executable_bytes,
        bundle_bytes: product.bundle_bytes,
    };
    let result = check_size(app, &product.ledger, &bytes, product_limit(&recorded, app)?);
    for message in result.advice {
        eprintln!("{message}");
    }
    if result.failures.is_empty() {
        Ok(())
    } else {
        Err(result.failures.join("\n").into())
    }
}

fn byte_debt(
    owed: Option<u64>,
    interim: bool,
    measured: u64,
) -> std::result::Result<Value, String> {
    reject_if!(interim && owed.is_none() =>
        "device.hello.owed is required while engine names an interim; restore the M0 ceiling".into());
    Ok(if let Some(owed) = owed {
        let debt = i128::from(measured) - i128::from(owed);
        eprintln!("hello interim byte debt: {measured} - {owed} = {debt} bytes");
        json!({"measured": measured, "owed": owed, "debt": debt})
    } else {
        Value::Null
    })
}

/// Check the named products and retain the verdict alongside qualification evidence.
pub fn check(evidence: &mut Value, products: &[&str]) -> Result<()> {
    let limits: Ratchets = toml::from_str(include_str!("../../ratchets.toml"))
        .map_err(|error| format!("read apple/ratchets.toml: {error}"))?;
    let recorded = device_limits()?;
    let mut failures = Vec::new();
    let mut advice = Vec::new();
    let pieces: toml::Value = toml::from_str(
        &std::fs::read_to_string(root().join("pieces.toml")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let interim = pieces["piece"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["path"].as_str() == Some("engine") && p.get("interim").is_some());
    match byte_debt(
        limits.device.hello.owed,
        interim,
        evidence["hello"]["executable_bytes"]
            .as_u64()
            .ok_or("hello size missing")?,
    ) {
        Ok(debt) => evidence["byteDebt"] = debt,
        Err(error) => failures.push(error),
    }
    for &app in products {
        let result = (|| -> Result<SizeCheck> {
            let actual: Sizes = Sizes::deserialize(&evidence[app])
                .map_err(|error| format!("{app}'s measured sizes are missing: {error}"))?;
            let measured: Ledger = Ledger::deserialize(&evidence[app]["ledger"])
                .map_err(|error| format!("{app}'s measured attribution is missing: {error}"))?;
            Ok(check_size(
                app,
                &measured,
                &actual,
                product_limit(&recorded, app)?,
            ))
        })();
        match result {
            Ok(result) => {
                failures.extend(result.failures);
                advice.extend(result.advice);
            }
            Err(error) => failures.push(error.to_string()),
        }
    }
    let swift_files: Vec<_> = std::fs::read_dir(root().join("apple/swift"))?
        .collect::<std::io::Result<Vec<_>>>()?
        .into_iter()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "swift"))
        .collect();
    let applier_files: Vec<_> = swift_files
        .iter()
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_none_or(|name| !NON_APPLIER.contains(&name))
        })
        .cloned()
        .collect();
    for (name, files, limit) in [
        ("applier", applier_files, limits.applier_lines),
        ("Swift", swift_files, limits.swift_lines),
    ] {
        let lines: usize = files
            .iter()
            .map(|path| std::fs::read_to_string(path).map(|s| s.lines().count()))
            .collect::<std::result::Result<Vec<_>, _>>()?
            .iter()
            .sum();
        if lines > limit {
            failures.push(format!(
                "{name} has {lines} lines, ceiling {limit}; reduce its source"
            ));
        }
    }
    for message in &advice {
        eprintln!("{message}");
    }
    evidence["ratchets"] = json!({"pass": failures.is_empty(), "advice": advice});
    finish(failures)
}

fn finish(failures: Vec<String>) -> Result<()> {
    return_if!(failures.is_empty() => Ok(()));
    let rerun = [
        "cargo",
        "test",
        "-p",
        "exact-apple-tool",
        "--test",
        "ratchets",
        "--",
        "--ignored",
    ];
    Err(Failure::Findings(
        failures
            .iter()
            .map(|failure| check_failed(failure, &rerun))
            .collect(),
    ))
}

#[cfg(test)]
#[path = "ratchets_tests.rs"]
mod tests;
