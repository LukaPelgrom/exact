//! Local head entries use the same asset checks, fingerprints and cache as images.
use super::{hashed_path, Collected};
use crate::plan::Plan;
use exact_diag::Diagnostic;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

fn same_origin_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
}

fn strings(input: &Value, keys: &[&str]) -> Map<String, Value> {
    keys.iter()
        .filter_map(|&key| Some((key.into(), input[key].as_str()?.into())))
        .collect()
}

fn share_target(
    plan: &Plan,
    target: &Value,
    warnings: &mut Vec<Diagnostic>,
) -> Result<Value, String> {
    let action = target["action"]
        .as_str()
        .filter(|path| same_origin_path(path))
        .ok_or("share_target.action needs a same-origin path")?;
    // Only the compiled table knows which paths pages= publishes.
    if plan.route_pattern(action).is_none() {
        return Err(format!(
            "Set share_target.action to a published route. No page matches {action:?}"
        ));
    }
    let params = strings(&target["params"], &["title", "text", "url"]);
    if params.is_empty() {
        return Err("Name a title, text or url field in share_target.params".into());
    }
    for (i, name) in params.values().enumerate() {
        if params.values().take(i).any(|other| name == other) {
            return Err("Use distinct names for the fields in share_target.params".into());
        }
    }
    if target["method"] == "POST"
        || target["params"].get("files").is_some()
        || target["enctype"] == "multipart/form-data"
    {
        let mut warning = Diagnostic::new(
            crate::diagnostic::SHARE_TARGET,
            "The static site receives share_target text fields as GET query parameters. It cannot receive POST requests or files.",
        );
        warning.doc = "web/REFERENCE.md#refusals".into();
        warnings.push(warning);
    }
    Ok(json!({
        "action": action,
        "method": "GET",
        "enctype": "application/x-www-form-urlencoded",
        "params": params,
    }))
}

pub(super) fn emit(
    plan: &Plan,
    m: &Value,
    site: &mut Collected,
    mut add: impl FnMut(&mut Collected, &str) -> Result<(), String>,
) -> Result<(), String> {
    let mut url = |value: &Value, suffixes: &[&str]| {
        let path = value.as_str().unwrap_or_default();
        let path = path.strip_prefix('/').unwrap_or(path);
        if !path.starts_with("assets/")
            || !path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
            || !suffixes.iter().any(|suffix| path.ends_with(suffix))
        {
            return Err(format!(
                "Web head asset {path:?} needs a local assets/ path of type {}",
                suffixes.join(", ")
            ));
        }
        add(site, path)?;
        Ok(format!("/{}", site.fingerprints[path].published_path))
    };
    let mut html = String::new();
    let rows: &[Value] = match m.pointer("/host/web/head") {
        None => &[],
        Some(Value::Array(rows)) => rows,
        Some(_) => return Err("host.web.head needs an array".into()),
    };
    for row in rows {
        if let Some(script) = row.get("script") {
            if script["defer"] != true || script.as_object().is_none_or(|s| s.len() != 2) {
                return Err("host.web.head script needs src and defer=true".into());
            }
            let src = url(&script["src"], &[".js"])?;
            html.push_str(&format!(r#"<script defer src="{src}"></script>"#));
        } else if let Some(link) = row.get("link") {
            if link["rel"] != "stylesheet" || link.as_object().is_none_or(|s| s.len() != 2) {
                return Err("host.web.head link needs href and rel=stylesheet".into());
            }
            let href = url(&link["href"], &[".css"])?;
            html.push_str(&format!(r#"<link rel="stylesheet" href="{href}">"#));
        } else {
            return Err("host.web.head supports stylesheet links and deferred scripts".into());
        }
        if row.as_object().is_none_or(|r| r.len() != 1) {
            return Err("host.web.head needs one tag per entry".into());
        }
    }
    let mut icons = Vec::new();
    for icon in m["icons"].as_array().into_iter().flatten() {
        let src = url(&icon["src"], &[".png", ".svg", ".ico", ".webp"])?;
        if icons.is_empty() {
            html.push_str(&format!(r#"<link rel="icon" href="{src}">"#));
        }
        let mut item = strings(icon, &["sizes", "type", "purpose"]);
        item.insert("src".into(), src.into());
        icons.push(Value::Object(item));
    }
    site.head = html;
    let target = m.get("share_target");
    let Some(start) = m["start_url"].as_str().filter(|_| !icons.is_empty()) else {
        return match target {
            Some(_) => Err("To publish share_target, set start_url and supply icons".into()),
            None => Ok(()),
        };
    };
    if !same_origin_path(start) {
        return Err("start_url needs a same-origin path".into());
    }
    let mut public = strings(
        m,
        &[
            "id",
            "name",
            "short_name",
            "display",
            "start_url",
            "theme_color",
            "background_color",
        ],
    );
    public.insert("icons".into(), icons.into());
    if let Some(mode) = m["launch_handler"]["client_mode"].as_str() {
        public.insert("launch_handler".into(), json!({"client_mode":mode}));
    }
    if let Some(target) = target {
        let share = share_target(plan, target, &mut site.warnings)?;
        public.insert("share_target".into(), share);
    }
    let bytes = serde_json::to_vec(&public).unwrap();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    let path = hashed_path("assets/app.webmanifest", &digest);
    site.head
        .push_str(&format!(r#"<link rel="manifest" href="/{path}">"#));
    site.files.insert(path, bytes);
    Ok(())
}
