fn contract_source(name: &str, contract: &str) -> Result<PathBuf> {
    let dir = root().join(format!(
        "target/scene-admission/{name}-{}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(dir.join("app.json"), include_str!("app.json")).map_err(|e| e.to_string())?;
    let path = dir.join("app.contract");
    fs::write(&path, contract).map_err(|e| e.to_string())?;
    Ok(path)
}

fn fixture_products(
    name: &str,
    source: &Path,
    check: impl FnMut(&mut pool::Device, &Product) -> Result<()>,
) -> Result<()> {
    build::prebuild(true)?;
    check_products(name, source, build::build_app_from, check)
}

fn check_products(
    name: &str,
    source: &Path,
    build_product: fn(Options, &str, &Path) -> Result<Product>,
    mut check: impl FnMut(&mut pool::Device, &Product) -> Result<()>,
) -> Result<()> {
    let mut device = pool::Device::lease(
        Holder::current(name, source.parent().unwrap())?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let mut failures = Vec::new();
    for development in [false, true] {
        let product = build_product(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "scene-admission",
            source,
        )?;
        device.install(&product)?;
        if let Err(error) = check(&mut device, &product) {
            failures.push(format!("development={development}: {error}"));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

fn write_revisions(
    device: &pool::Device,
    product: &Product,
    revisions: [(&str, &exact_scene::Revision); 2],
) -> Result<()> {
    let documents = device.documents(product)?;
    fs::create_dir_all(&documents).map_err(|e| e.to_string())?;
    for (name, revision) in revisions {
        fs::write(
            documents.join(format!("{name}.json")),
            serde_json::to_vec(revision).unwrap(),
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[test]
#[ignore = "reads the actually mounted UIKit border colours"]
fn inset_border_presents_the_shaded_role_fallback() -> Result<()> {
    use exact_kernel_style::style::roles::{role, role_pair, Column};
    let exact_kernel_style::ColorValue::LightDark(light, dark) =
        role_pair(role("-exact-fill").unwrap(), Column::Apple)
    else {
        panic!("the fill role has a fallback pair")
    };
    let source = contract_source("inset-role", &format!(concat!(
        "component App\n  view\n    column\n",
        "      box width=60 height=20 border-top-width=4 border-top-style=\"inset\" border-top-color=\"-exact-fill\" aria-label=\"Role border\"\n",
        "      box width=60 height=20 border-top-width=4 border-top-style=\"inset\" border-top-color=\"light-dark(#{:08x}, #{:08x})\" aria-label=\"Literal border\"\n",
    ), light.0, dark.0))?;
    fixture_products("inset-role", &source, |device, product| {
        let (tree, _) = launch(
            device,
            product,
            "inset-role.json",
            &["--inset-colours"],
            None,
        )?;
        let borders = &tree["insetColours"];
        if borders[0][0].as_array().is_none_or(|rgba| rgba.len() != 4) || borders[0] != borders[1] {
            return Err(format!(
                "expected role and literal fallback to paint the same inset edge: {tree}"
            )
            .into());
        }
        eprintln!(
            "UIKit inset edges have matching shaded RGBA: {}",
            borders[0]
        );
        Ok(())
    })
}

#[test]
#[ignore = "passes a whole hostless role revision to the simulator fixture decoder"]
fn literal_fixture_refuses_a_role_revision() -> Result<()> {
    use exact_scene::{ColourRole, ColourRoles, Item, Kind, Node, Paint, Producer, Tables};
    let source = contract_source(
        "colour-schema",
        "component App\n  view\n    box width=40 height=20 background-color=\"red\"\n",
    )?;
    let fixture = |role| {
        let mut tables = Tables {
            roots: vec![1],
            items: vec![Item {
                node: Node {
                    node: 1,
                    generation: 1,
                    kind: Kind::Box as u32,
                    ..Node::default()
                },
                children: vec![],
            }],
            ..Tables::default()
        };
        let background = if role { 0 } else { 0xff0000ff };
        let paint = Paint {
            node: 1,
            background_light: background,
            background_dark: background,
            ..Paint::default()
        };
        tables.sides.paints.insert(1, (paint, String::new()));
        if role {
            let row = ColourRoles {
                node: 1,
                background: ColourRole::Fill,
                ..ColourRoles::default()
            };
            tables.sides.colour_roles.insert(1, (row, String::new()));
        }
        Producer::new(1, 1).unwrap().next(tables).unwrap().unwrap()
    };
    let literal = fixture(false);
    let role = fixture(true);
    assert_eq!(
        role.colour_roles.len(),
        1,
        "the producer must supply a role row"
    );
    assert_eq!(role.header.whole, 1);
    fixture_products("colour-schema", &source, |device, product| {
        write_revisions(device, product, [("literal", &literal), ("role", &role)])?;
        let (tree, _) = launch(
            device,
            product,
            "colour-schema.json",
            &["--literal-colour-fixture"],
            None,
        )?;
        if tree["fixtureAccepted"] != json!(["accepted", "refused"]) {
            return Err(format!(
                "literal decoder must refuse the role field: {}",
                tree["fixtureAccepted"]
            )
            .into());
        }
        eprintln!(
            "literal UIKit fixture accepted the literal revision and refused the role revision"
        );
        Ok(())
    })
}

#[test]
#[ignore = "reparents a painted row and reuses its former container on UIKit"]
fn move_row_before_reusing_its_container() -> Result<()> {
    use exact_scene::{flag, Acknowledgement, Item, Kind, Node, Paint, Producer, Tables};
    // A scroll handler links the row pool. Paint selects the view type to reuse.
    let source = contract_source(
        "row-move",
        r#"component App:
  state offset = 0
  action moved(x: number, y: number):
    offset = y
  view:
    scroll scroll=moved height=96:
      for i in range(60) key=i:
        view height=24 background-color="red"
"#,
    )?;
    // Appending row 4 after a stable sibling puts it in the tail batch.
    // Prepending box 9 to control 7 schedules it in the earlier ordering
    // batch. The pool still holds box 3 with row 4 inside it.
    let tree = |moved: bool| {
        let mut tables = Tables {
            roots: vec![1],
            ..Tables::default()
        };
        let mut add = |id: u32, children: &[u32]| {
            let (kind, flags) = match id {
                1 => (Kind::Scroll, flag::SCROLLS),
                7 => (Kind::Pressable, flag::PRESSABLE),
                _ => (Kind::Box, 0),
            };
            tables.items.push(Item {
                node: Node::new(id, 1, kind as u32, flags, 0., 0., 24., 24.),
                children: children.to_vec(),
            });
            if matches!(id, 4 | 6 | 8 | 9) {
                let paint = Paint {
                    node: id,
                    background_light: 0xff0000ff,
                    background_dark: 0xff0000ff,
                    ..Paint::default()
                };
                tables
                    .sides
                    .paints
                    .insert(id.into(), (paint, String::new()));
            }
        };
        add(1, &[2, if moved { 4 } else { 3 }]);
        add(2, &[]);
        if !moved {
            add(3, &[4]);
        }
        add(4, &[5]);
        add(5, &[6]); // No view between the moving row and its painted child.
        add(6, &[7]);
        if moved {
            add(7, &[9, 8]);
            add(9, &[]);
        } else {
            add(7, &[8]);
        }
        add(8, &[]);
        tables
    };
    let mut producer = Producer::new(1, 1)?;
    let whole = producer.next(tree(false))?.unwrap();
    producer.acknowledge(&Acknowledgement::new(1, whole.header.revision, 1))?;
    let delta = producer.next(tree(true))?.unwrap();
    fixture_products("row-move", &source, |device, product| {
        write_revisions(device, product, [("list", &whole), ("move", &delta)])?;
        let (tree, _) = launch(device, product, "row-move.json", &["--move-row"], None)?;
        let result = &tree["rowMove"];
        eprintln!("UIKit row move {result}");
        assert_eq!(result["reused"], true, "{result}");
        assert_eq!(result["retained"], true, "{result}");
        assert_eq!(result["scroll"], json!([2, 4]), "{result}");
        assert_eq!(result["nested"], true, "{result}");
        assert_eq!(result["control"], json!([9, 8]), "{result}");
        Ok(())
    })
}

#[test]
#[ignore = "changes a material and recycles its ancestor on UIKit"]
fn material_children_follow_recycled_containers() -> Result<()> {
    let source = contract_source(
        "material-row",
        concat!(
            include_str!("material-row.contract"),
            r#"      button appearance="none" press=toggle width=200 height=80 backgroundMaterial=(open ? "glass" : "none"):
        button "Inner" press=toggle width=100 height=44
"#
        ),
    )?;
    check_products(
        "material-row",
        &source,
        build::build_app_core_from,
        |device, product| {
            let (tree, _) = launch(
                device,
                product,
                "material-row.json",
                &["--material-row"],
                None,
            )?;
            let hits = &tree["innerHits"];
            let detached = &tree["detached"];
            if *hits != json!([true, true, true]) || *detached != false {
                return Err(format!("inner hits {hits}, detached sibling {detached}").into());
            }
            let changes = &tree["materialChanges"];
            if *changes != 2 {
                return Err(format!("verified {changes} of two material changes").into());
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "remounts two glass controls inside a retained UIKit group"]
fn glass_group_survives_recycled_ancestors() -> Result<()> {
    let source = contract_source("glass-group", include_str!("glass-group.contract"))?;
    check_products(
        "glass-group",
        &source,
        build::build_app_core_from,
        |device, product| {
            let (tree, _) = launch(
                device,
                product,
                "glass-group.json",
                &["--glass-group"],
                None,
            )?;
            let changes = &tree["groupChanges"];
            if *changes != 128 {
                return Err(format!("verified {changes} of 128 glass group changes").into());
            }
            Ok(())
        },
    )
}
