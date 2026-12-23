//! A Mac build lists the host features it linked, and an update must carry a list within the
//! installed one (LLP 1172.014 E2). The signer also checks the plan the list names.

#[allow(dead_code)]
mod common;

use common::*;
use exact_delivery::*;

const PLAN: &[u8] = b"candidate plan";

fn host<'a>(names: &'a [&str]) -> impl Iterator<Item = String> + 'a {
    std::iter::once(MAC_HOST.to_owned()).chain(names.iter().map(|n| format!("{MAC_HOST}.{n}")))
}

/// The fixture's manifest less the installed build's host list.
fn plain(fixture: &Fixture) -> BundleManifest {
    let mut manifest = fixture.manifest(&[("plan.bin", PLAN)]);
    let caps = &mut manifest.linked_capabilities;
    caps.retain(|cap| !cap.starts_with("host.macos."));
    manifest
}

fn candidate(fixture: &Fixture, names: &[&str], plan: &[u8]) -> BundleManifest {
    let mut manifest = plain(fixture);
    manifest.linked_capabilities.extend(host(names));
    let digest = encode_hex(blob(plan).sha256);
    manifest
        .linked_capabilities
        .insert(format!("{MAC_PLAN}{digest}"));
    manifest
}

#[test]
fn an_update_needing_an_unlinked_host_feature_is_refused_before_staging() {
    let mut fixture = Fixture::new();
    let installed = fixture.envelope.linked_capabilities.iter().cloned();
    let installed: Vec<_> = installed.chain(host(&["field"])).collect();
    fixture.envelope.linked_capabilities.extend(installed);
    // The installed build's own plan binding never matches a candidate.
    let own = format!("{MAC_PLAN}{}", encode_hex(blob(b"installed plan").sha256));
    fixture.envelope.linked_capabilities.insert(own);
    let mut store = fixture.open();

    let mut sequence = 1;
    let mut refuse = |manifest: &BundleManifest, reason: &str| {
        sequence += 1;
        let signed = fixture.signed(sequence, manifest);
        let error = store
            .stage_update(signed.input(), SCHEMA)
            .expect_err(reason);
        assert!(error.to_string().contains(reason), "{reason}: {error}");
        assert_eq!(store.select_launch().unwrap(), ActiveRelease::Embedded);
    };
    refuse(
        &candidate(&fixture, &["field", "tooltips"], PLAN),
        "capability host.macos.v1.tooltips",
    );

    refuse(&plain(&fixture), "capability host.macos.v1 ");

    for names in [&["field"][..], &[]] {
        sequence += 1;
        let manifest = candidate(&fixture, names, PLAN);
        let signed = fixture.signed(sequence, &manifest);
        store.stage_update(signed.input(), SCHEMA).unwrap();
    }
}

#[test]
fn a_binary_without_host_requirements_keeps_its_rules() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let plain = fixture.manifest(&[("plan.bin", PLAN)]);
    store
        .stage_update(fixture.signed(1, &plain).input(), SCHEMA)
        .unwrap();
    let error = store
        .stage_update(
            fixture.signed(2, &candidate(&fixture, &[], PLAN)).input(),
            SCHEMA,
        )
        .unwrap_err();
    assert!(
        error.to_string().contains("capability host.macos.v1 "),
        "{error}"
    );
    // Only a Mac envelope exempts the entry that names a plan.
    let mut named = plain;
    named
        .linked_capabilities
        .insert(format!("{MAC_PLAN}{}", encode_hex(blob(PLAN).sha256)));
    let error = store
        .stage_update(fixture.signed(3, &named).input(), SCHEMA)
        .unwrap_err();
    assert!(
        error.to_string().contains("capability host.macos.v1.plan:"),
        "{error}"
    );
}
