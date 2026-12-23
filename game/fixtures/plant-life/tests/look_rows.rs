//! Plant Life's presentation-only tuning rows and their authoring text.

use exact_game_core::authoring::{describe, Node, Role};
use exact_game_plant_life::tuning::{Daylight, Framing, Night, Tone, Tuning};
use exact_game_plant_life::Drawn;

#[test]
fn every_tuning_field_has_an_editor_hint() {
    let description = describe::<Drawn, Tuning>().expect("Plant Life's description");
    let mut fields = 0;
    for tool in description
        .tools
        .iter()
        .filter(|tool| tool.role == Role::Look)
    {
        let Node::Record(_, _, _, members) = &description.nodes[tool.node as usize] else {
            panic!("{} is not a record", tool.path);
        };
        for member in members
            .iter()
            .flat_map(|m| match &description.nodes[m.node as usize] {
                Node::Record(_, _, _, nested) => nested.as_slice(),
                _ => std::slice::from_ref(m),
            })
        {
            assert!(
                matches!(description.nodes[member.node as usize], Node::Hint { .. }),
                "{}::{} has no hint",
                tool.path,
                member.name
            );
            fields += 1;
        }
    }
    assert_eq!(fields, 37);

    let Daylight {
        sun_strength: _,
        sun_noon: _,
        sun_horizon: _,
        sun_shadows: _,
        fill_night: _,
        fill_day: _,
        fill_colour: _,
        fill_direction: _,
        sky_zenith: _,
        sky_horizon: _,
        sky_ground: _,
        sky_grey: _,
        cloud_cover: _,
        sun_disc: _,
        ambient: _,
        fog_density: _,
        fog_falloff: _,
        fog_base: _,
    } = Daylight::default();
    let Night {
        lantern_colour: _,
        lantern_strength: _,
        moon_strength: _,
        moon_colour: _,
        begins_below_horizon: _,
    } = Night::default();
    let Framing {
        eye_height: _,
        eye_distance: _,
        look_height: _,
        lens_angle: _,
        near_plane: _,
    } = Framing::default();
    let Tone {
        bloom:
            exact_game_post::Bloom {
                threshold: _,
                intensity: _,
                radius: _,
            },
        curve: _,
        exposure: _,
        contrast: _,
        saturation: _,
        lift: _,
        gain: _,
    } = Tone::default();
}

#[test]
fn every_weather_and_view_has_saved_rows() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/looks/picture.scene"))
        .expect("Plant Life's look text");
    for row in [
        "looks of Daylight",
        "  clear ",
        "  rain ",
        "  snow ",
        "  storm ",
        "looks of Night",
        "  night ",
        "looks of Framing",
        "  garden ",
        "  overview ",
        "looks of Tone",
        "  default ",
    ] {
        assert!(text.contains(row), "missing `{row}`");
    }
}

#[test]
fn the_game_declares_every_read_key_and_finalizes_its_assets() {
    use exact_game_core::authoring::Row;
    assert_eq!(Daylight::KEYS, ["clear", "rain", "snow", "storm"]);
    assert_eq!(Night::KEYS, ["night"]);
    assert_eq!(Framing::KEYS, ["garden", "overview"]);
    assert_eq!(Tone::KEYS, ["default"]);
    assert_eq!(
        describe::<Drawn, Tuning>().unwrap().assets.len(),
        exact_game_plant_life::art::paths().len()
    );
}

/// Reads every saved scalar through the same description and text the panel receives.
fn saved_hints(description: exact_game_core::authoring::Description) -> Result<usize, String> {
    let desc = exact_game_scene_text::Desc::read(&description.export()).unwrap();
    let files = vec![(
        "picture.scene".into(),
        include_str!("../looks/picture.scene").into(),
    )];
    let verdict = exact_game_scene_text::check(&desc, &files);
    assert!(verdict.diagnostics.is_empty(), "{:?}", verdict.diagnostics);
    let mut scalars = 0;
    for part in verdict.parts {
        let Node::Record(_, _, _, members) = &description.nodes[part.node.unwrap() as usize] else {
            panic!("a look record");
        };
        for (key, row) in part.rows {
            for member in members {
                // The saved Bloom record is checked against its three literal values
                // in lighting/rows; each scalar uses the effect's own hint.
                if let Node::Record(_, _, _, nested) = &description.nodes[member.node as usize] {
                    let field = row
                        .fields
                        .iter()
                        .find(|field| field.tag == member.tag)
                        .unwrap();
                    let bloom: exact_game_post::Bloom = exact_game_core::data::decode(
                        &row.bytes[field.bytes.0 as usize..field.bytes.1 as usize],
                    )
                    .unwrap();
                    for (value, member) in [bloom.threshold, bloom.intensity, bloom.radius]
                        .into_iter()
                        .zip(nested)
                    {
                        let Node::Hint {
                            extent: Some([min, max]),
                            step: Some(step),
                            ..
                        } = description.nodes[member.node as usize]
                        else {
                            return Err(format!("{} has no extent or step", member.name));
                        };
                        let v = f64::from(value);
                        assert!(min < v && v < max);
                        assert_eq!(value, (min + ((v - min) / step).round() * step) as f32);
                        scalars += 1;
                    }
                    continue;
                }
                let Node::Hint {
                    node,
                    extent,
                    step,
                    kind,
                    ..
                } = &description.nodes[member.node as usize]
                else {
                    return Err(format!("{}.{} has no hint", part.name, member.name));
                };
                let count = match description.nodes[*node as usize] {
                    Node::Leaf(9) => 1,
                    Node::Array { item, n }
                        if description.nodes[item as usize] == Node::Leaf(9) =>
                    {
                        n
                    }
                    Node::Leaf(0) | Node::Enum(..) => continue,
                    _ => panic!("classify the hinted shape of {}", member.name),
                };
                let [min, max] = extent.ok_or_else(|| format!("{} has no extent", member.name))?;
                let step = step.ok_or_else(|| format!("{} has no step", member.name))?;
                let field = row
                    .fields
                    .iter()
                    .find(|field| field.tag == member.tag)
                    .unwrap();
                let bytes = &row.bytes[field.bytes.0 as usize..field.bytes.1 as usize];
                assert_eq!(bytes.len(), count as usize * 4);
                for bytes in bytes.as_chunks::<4>().0 {
                    let value = f32::from_le_bytes(*bytes);
                    let v = f64::from(value);
                    let at = format!("{}.{key}.{} = {value}", part.name, member.name);
                    if v < min || v > max {
                        return Err(format!("{at} outside {min}..={max}"));
                    }
                    let own_bound = (kind == "colour" || member.name == "cloud_cover")
                        && (value == 0.0 || value == 1.0);
                    if !own_bound && (v == min || v == max) {
                        return Err(format!("{at} has no headroom"));
                    }
                    let snapped = (min + ((v - min) / step).round() * step) as f32;
                    if value != snapped {
                        return Err(format!("{at} is off step {step} from {min}"));
                    }
                    if member.name == "sun_disc" && kind != "angle" {
                        return Err("sun_disc needs an angle hint".into());
                    }
                    scalars += 1;
                }
            }
        }
    }
    Ok(scalars)
}

#[test]
fn every_saved_value_rests_on_its_hint_with_headroom() {
    let count = saved_hints(describe::<Drawn, Tuning>().unwrap()).unwrap();
    println!("{count} saved scalar channels lie on their steps and inside their extents");
    assert!(count > 32);
}

#[test]
#[cfg(debug_assertions)]
fn seeded_hint_step_off_a_saved_value_is_refused() {
    let mut description = describe::<Drawn, Tuning>().unwrap();
    let tool = description
        .tools
        .iter()
        .find(|tool| tool.role == Role::Look && tool.path.ends_with("Daylight"))
        .unwrap();
    let Node::Record(_, _, _, members) = &description.nodes[tool.node as usize] else {
        unreachable!()
    };
    let index = members
        .iter()
        .find(|m| m.name == "sun_strength")
        .unwrap()
        .node as usize;
    let Node::Hint { step, .. } = &mut description.nodes[index] else {
        unreachable!()
    };
    *step = Some(0.1);
    assert!(saved_hints(description)
        .unwrap_err()
        .contains("sun_strength = 1.36 is off step 0.1"));
}
