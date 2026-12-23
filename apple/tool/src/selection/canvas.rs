use super::{has_node, literal_string, node_props, scene_table};
use crate::{tool_command, Result};
use exact_plan::{NodesRow, Plan};
use exact_schema::{NodeType, PropId};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(crate) struct CanvasSelection {
    pub drawers: Vec<String>,
    pub has_undrawn: bool,
    pub refusals: Vec<(usize, String)>,
    pub single_refusal: Option<String>,
}

/// Select drawer admission without consulting or building the app data crate.
pub(crate) fn app_drawers_requested(plan: &Plan, app: &Path, compile_only: bool) -> bool {
    !compile_only && app.join("data/Cargo.toml").is_file() && has_node(plan, NodeType::Canvas)
}

pub(crate) fn app_canvas(plan: &Plan, app: &Path, compile_only: bool) -> Result<Vec<String>> {
    return_if!(!app_drawers_requested(plan, app, compile_only) => Ok(Vec::new()));
    canvas(plan, app)
}

pub(crate) fn canvas(plan: &Plan, app: &Path) -> Result<Vec<String>> {
    let selected = canvas_selection(plan, app, false, None)?;
    if selected.refusals.is_empty() {
        Ok(selected.drawers)
    } else if selected.refusals.len() == 1 && selected.single_refusal.is_some() {
        Err(selected.single_refusal.unwrap().into())
    } else {
        Err(selected
            .refusals
            .into_iter()
            .map(|(_, message)| message)
            .collect::<Vec<_>>()
            .join("\n")
            .into())
    }
}

pub(crate) fn resident_canvas(
    plan: &Plan,
    app: &Path,
    target: Option<&Path>,
) -> Result<CanvasSelection> {
    canvas_selection(plan, app, true, target)
}

pub(crate) fn drawing_worker(app: &Path, target: Option<&Path>) -> Result<PathBuf> {
    crate::raise_open_file_limit();
    let hourly = std::env::var_os("EXACT_HOURLY_PRIVATE_TARGET");
    match target.or_else(|| hourly.as_deref().map(Path::new)) {
        Some(target) => Ok(exact_engine_carrier::built_drawing_in(app, target)?),
        None => Ok(exact_engine_carrier::built_drawing(app)?),
    }
}

/// A Canvas surface is 2D when the app data source registers its name.
fn canvas_selection(
    plan: &Plan,
    app: &Path,
    resident: bool,
    target: Option<&Path>,
) -> Result<CanvasSelection> {
    let mut names = BTreeSet::new();
    let mut surfaces = Vec::new();
    let mut refusals = Vec::new();
    for (site, node) in plan.nodes.iter().enumerate() {
        if node.node_type != NodeType::Canvas as u8 {
            continue;
        }
        let Some(surface) = node.surface else {
            refusals.push((site, format!("UIKit cannot present Canvas without a surface on plan node {site}; name a registered drawer")));
            continue;
        };
        let surface = plan.surface(surface);
        let name = plan.str(surface.name);
        if !resident {
            if let Err(error) = check_canvas_colour(plan, node, site, name) {
                refusals.push((site, error.to_string()));
            }
        }
        surfaces.push((site, node, name, surface.args.len as usize));
        names.insert(name);
    }
    if names.is_empty() || (!resident && !refusals.is_empty()) {
        return Ok(CanvasSelection {
            refusals,
            ..Default::default()
        });
    }
    let roster = (|| -> Result<Vec<(String, usize)>> {
        reject_if!(!app.join("data/Cargo.toml").is_file() =>
            "no data/Cargo.toml crate in app directory".into());
        let worker = drawing_worker(app, target)?;
        let output = tool_command(worker)
            .current_dir(app)
            .arg("--drawers")
            .output()?;
        reject_if!(!output.status.success() =>
            String::from_utf8_lossy(&output.stderr).into_owned().into());
        serde_json::from_slice(&output.stdout).map_err(|error| {
            format!("the data module supplied an invalid drawer roster: {error}").into()
        })
    })();
    let drawers = match roster {
        Ok(drawers) => drawers,
        Err(error) => {
            let single_refusal = Some(format!("UIKit cannot present Canvas {names:?}: {error}"));
            refusals.extend(surfaces.into_iter().map(|(site, _, name, _)| {
                (
                    site,
                    format!(
                        "UIKit cannot present Canvas surface `{name}` on plan node {site}: {error}"
                    ),
                )
            }));
            return Ok(CanvasSelection {
                refusals,
                single_refusal,
                ..Default::default()
            });
        }
    };
    let drawers: BTreeMap<_, _> = drawers.into_iter().collect();
    let (selected, missing): (Vec<_>, Vec<_>) = names
        .into_iter()
        .partition(|name| drawers.contains_key(*name));
    let has_undrawn = !missing.is_empty();
    for &(site, _, name, bound) in &surfaces {
        if let Some(&declared) = drawers.get(name).filter(|&&declared| declared != bound) {
            refusals.push((site, format!("UIKit cannot present Canvas plan node {site} (surface `{name}`). Bound argument count is {bound}. The drawer declares {declared}.")));
        }
    }
    let scene = scene_table();
    let fallback = scene["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "Canvas")
        .and_then(|row| row["uikit_gpu_children_only"]["diagnostic"].as_str());
    let mut single_refusal = None;
    if has_undrawn && (!resident || selected.is_empty() || fallback.is_none()) {
        single_refusal = Some(format!(
            "UIKit cannot present Canvas surfaces {missing:?}; register each drawer in canvas_surfaces"
        ));
        for (site, _, name, _) in &surfaces {
            if !drawers.contains_key(*name) {
                refusals.push((*site, format!("UIKit cannot present Canvas surfaces [\"{name}\"] on plan node {site}; register the drawer in canvas_surfaces")));
            }
        }
    }
    if resident {
        for (site, node, name, _) in surfaces
            .iter()
            .copied()
            .filter(|(_, _, name, _)| drawers.contains_key(*name))
        {
            if let Err(error) = check_canvas_colour(plan, node, site, name) {
                refusals.push((site, error.to_string()));
            }
        }
        if let Some(diagnostic) = fallback.filter(|_| !selected.is_empty()) {
            for (site, _, name, _) in surfaces
                .into_iter()
                .filter(|(_, _, name, _)| !drawers.contains_key(*name))
            {
                eprintln!("UIKit plan node {site}, GPU surface `{name}`: {diagnostic}");
            }
        }
    }
    Ok(CanvasSelection {
        drawers: selected.into_iter().map(str::to_owned).collect(),
        has_undrawn,
        refusals,
        single_refusal,
    })
}

fn check_canvas_colour(plan: &Plan, node: NodesRow, site: usize, name: &str) -> Result<()> {
    if let Some(binding) = node_props(plan, &node).find(|b| b.id == PropId::ColorSpace as u16) {
        let colour = literal_string(plan, binding.expr).unwrap_or("computed");
        reject_if!(colour != "srgb" =>
            "UIKit cannot present Canvas plan node {site} (surface `{name}`): color-space `{colour}`; use `srgb`");
    }
    Ok(())
}
