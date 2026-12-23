use super::*;

pub(super) fn geometry(row: &Value) -> Vec<String> {
    let mut errors = vec![];
    for (actual, expected) in [
        ("kernelHeight", &row["expectedHeight"]),
        ("labelHeight", &row["expectedGeometry"]["labelHeight"]),
        ("frameHeight", &row["expectedFrameHeight"]),
        ("kernelBaseline", &row["expectedBaseline"]),
        ("labelBaseline", &row["expectedBaseline"]),
        ("lineCount", &row["expectedLineCount"]),
    ] {
        if !matches!((row[actual].as_f64(), expected.as_f64()), (Some(a), Some(b)) if a.is_finite() && b.is_finite() && (a-b).abs() <= WIDTH_TOLERANCE)
        {
            errors.push(actual.to_string());
        }
    }
    for (a, b) in [
        ("baselines", "expectedBaselines"),
        ("pixels", "expectedPixels"),
    ] {
        if row[a].is_null() || row[a] != row[b] {
            errors.push(a.into());
        }
    }
    errors
}
#[test]
fn line_height_readback_refuses_measure_only_and_draw_only_seeds() {
    let good = json!({"kernelHeight":96.,"labelHeight":96.,"frameHeight":96.,"expectedFrameHeight":96.,"expectedHeight":96.,
        "expectedGeometry":{"labelHeight":96.},
        "kernelBaseline":23.,"labelBaseline":23.,"expectedBaseline":23.,"lineCount":3,"expectedLineCount":3,
        "baselines":[23.,55.,87.],"expectedBaselines":[23.,55.,87.],"pixels":"ink","expectedPixels":"ink"});
    assert!(geometry(&good).is_empty());
    for (field, value) in [
        ("kernelHeight", json!(80.)),
        ("labelHeight", json!(95.5)),
        ("frameHeight", json!(95.5)),
        ("pixels", json!("wrong")),
        ("labelBaseline", json!(25.)),
        ("lineCount", json!(2)),
    ] {
        let mut seed = good.clone();
        seed[field] = value;
        assert!(geometry(&seed).contains(&field.to_string()), "{field}");
    }
}
fn line_fixture() -> String {
    let mut source = String::from("routes nav\n  home \"/\"\nstyle Empty\n  flex-shrink=0\ncomponent App\n  state stage = 0\n  action advance\n    stage = stage + 1\n  view\n    column align-items=\"start\"\n      button press=advance testId=\"advance\"\n        text \"Next\"\n");
    for (i, h) in ["1.5", "\"40px\"", "\"normal\"", "0.8"].iter().enumerate() {
        for lines in 1..=3 {
            let text = vec!["Ag 12"; lines].join("\\n");
            source += &format!("      text \"{text}\" font-size=24 white-space=\"pre-line\" line-height=(stage == 0 ? {h} : stage == 1 ? \"48px\" : \"normal\") testId=\"l{i}{lines}\"\n");
        }
    }
    source += "      h1 \"Ag 12\\nAg 12\" font-size=24 font-weight=600 white-space=\"pre-line\" line-height=(stage == 0 ? 1.5 : stage == 1 ? \"48px\" : \"normal\") testId=\"heading-line\"\n";
    source += "      text \"NEW ARRIVALS\" font-size=24 letter-spacing=2 testId=\"caption\"\n";
    source += "      text \"Ag 0123456789\" font-size=24 font-style=\"italic\" font-variant-numeric=\"tabular-nums\" text-decoration-line=\"underline line-through\"\n";
    source
}
#[test]
fn line_height_fixture_compiles() {
    contract::compile(&line_fixture()).unwrap();
}
#[test]
#[ignore = "creates and deletes a simulator; compares measured and presented line boxes"]
fn line_height_presented() -> Result<()> {
    build::prebuild_resident()?;
    let name = format!("line-height-{}", std::process::id());
    let out = root().join("target").join(&name);
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let source = out.join("app.contract");
    let reference = out.join("reference.json");
    fs::write(&source, line_fixture()).map_err(|e| e.to_string())?;
    fs::copy(root().join("apps/notes/app.json"), out.join("app.json"))
        .map_err(|e| e.to_string())?;
    let product = build::build_resident_from(&name, &out.join("product"), &source)?;
    let mut device = Simulator::named(&name)?;
    let socket = std::path::PathBuf::from(format!("/tmp/ex3-lh-{}.sock", std::process::id()));
    let result = (|| -> Result<()> {
        device.install(&product)?;
        let mut observations = vec![];
        let mut failures = vec![];
        for (scheme, category) in [
            ("light", "large"),
            ("dark", "large"),
            ("light", "extra-extra-extra-large"),
            ("dark", "extra-extra-extra-large"),
        ] {
            for (option, value) in [("appearance", scheme), ("content_size", category)] {
                exact_apple_tool::sdk_tool(
                    "xcrun",
                    &exact_apple_tool::strings(&["simctl", "ui", &device.id, option, value]),
                )?;
            }
            for seed in [
                "",
                "line-height-measured-not-drawn",
                "line-height-drawn-not-measured",
            ] {
                let pid = device.start(
                    &product,
                    &[
                        "--applier-seed",
                        seed,
                        "--host-socket",
                        socket.to_str().unwrap(),
                        "--host-witness",
                        out.join("witness").to_str().unwrap(),
                        "--text-reference",
                        reference.to_str().unwrap(),
                    ],
                )?;
                let checked = (|| -> Result<Vec<String>> {
                    let mut stream = connect(&socket)?;
                    exchange(&mut stream, Record::Open("/".into()), None)?;
                    let mut errors = vec![];
                    for stage in 0..3 {
                        let mut cases = vec![];
                        for (i, h) in [Some(36.), Some(40.), None, Some(19.2)].iter().enumerate() {
                            for lines in 1..=3 {
                                cases.push((format!("l{i}{lines}"), *h, lines, None));
                            }
                        }
                        cases.push(("heading-line".into(), Some(36.), 2, Some(600)));
                        for (id, h, lines, weight) in cases {
                            let height = match stage {
                                0 => h,
                                1 => Some(48.),
                                _ => None,
                            };
                            let answer = exchange(
                                &mut stream,
                                Record::Style {
                                    test_id: id.clone(),
                                    property: "text_color".into(),
                                },
                                Some((
                                    &reference,
                                    json!({"text":vec!["Ag 12";lines].join("\n"),"size":24,"weight":weight,"alignment":4,
                                        "lineHeight":height,"geometry":true,"intrinsicLine":lines == 1}),
                                )),
                            )?;
                            let row = &answer["textStyle"];
                            let mut refused = geometry(row);
                            refused.extend(compare(row).into_iter().map(String::from));
                            errors.extend(refused.iter().map(|e| format!("{stage} {id}: {e}")));
                            observations.push(json!({"scheme":scheme,"category":category,"seed":seed,"stage":stage,"id":id,"readback":row,"failures":refused}));
                        }
                        if stage < 2 {
                            exchange(&mut stream, Record::Press("advance".into()), None)?;
                        }
                    }
                    Ok(errors)
                })();
                device.stop(pid)?;
                let _ = fs::remove_file(&socket);
                let errors = checked?;
                if seed.is_empty() {
                    failures.extend(errors);
                } else {
                    assert!(!errors.is_empty(), "native seed {seed} escaped acceptance");
                    eprintln!(
                        "native mutation {seed} refused: {} mismatches",
                        errors.len()
                    );
                }
            }
        }
        assert_eq!(observations.len(), 468);
        fs::write(
            out.join("readback.json"),
            serde_json::to_vec_pretty(&observations).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        eprintln!("468 line-height readbacks; measured and presented boxes, baselines, line counts and pixels agree");
        Ok(())
    })();
    device.delete()?;
    let _ = fs::remove_file(&socket);
    result
}

#[test]
#[ignore = "links the admitted line-height fixture and records every device byte"]
fn line_height_device_bytes() -> Result<()> {
    let name = "text-line-height";
    let dir = root().join("target/line-height-device");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(dir.join("app.contract"), line_fixture()).map_err(|e| e.to_string())?;
    fs::copy(root().join("apps/notes/app.json"), dir.join("app.json"))
        .map_err(|e| e.to_string())?;
    let product = build::build_app_from(
        build::Options {
            simulator: false,
            development: false,
            reference: false,
        },
        "text-lines",
        &dir.join("app.contract"),
    )?;
    fs::write(
        dir.join("product.json"),
        serde_json::to_vec_pretty(&product).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    eprintln!(
        "line-height fixture: executable {} bytes; bundle {} bytes",
        product.executable_bytes, product.bundle_bytes
    );
    exact_apple_tool::ratchets::check_product(name, &product)
}
