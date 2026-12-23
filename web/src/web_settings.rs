//! Standalone web pages persist root slots by plan digest or a declared settings key.
use super::{slot_decoder, Plan};
use crate::control_emission::optional;
use crate::resource::quote;
use crate::routes::select_template;
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, num::NonZeroU32};

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    #[serde(default)]
    namespace: String,
    version: NonZeroU32,
    slots: BTreeMap<String, Slot>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Slot {
    #[serde(default)]
    from: Vec<Legacy>,
    #[serde(default)]
    scope: Scope,
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Scope {
    #[default]
    Origin,
    Window,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Legacy {
    key: String,
    #[serde(default)]
    path: Vec<String>,
}

pub(crate) fn runtime(
    plan: &Plan,
    persisted: &[(usize, u32)],
    settings: Option<&Settings>,
) -> Result<String, String> {
    let account = crate::admission::auth::declared(plan);
    let mut plain = 0;
    let mut windows = 0;
    let mut has_imports = false;
    let mut rows = Vec::with_capacity(persisted.len());
    for &(index, id) in persisted {
        let slot = &plan.slots[id as usize];
        let name = plan.str(slot.name);
        let decode = slot_decoder(plan, slot.ty)
            .ok_or_else(|| format!("persisted slot {name} has unsupported static-web type"))?;
        let Some((key, choice)) = settings.and_then(|s| s.named(name)) else {
            plain += 1;
            rows.push(format!("[{index},PERSIST_PRE+{},{decode}]", quote(name)));
            continue;
        };
        let window = if matches!(choice.scope, Scope::Window) {
            windows += 1;
            ",1"
        } else {
            ""
        };
        let imports: Vec<_> = choice.from.iter().map(|s| (&s.key, &s.path)).collect();
        has_imports |= !imports.is_empty();
        let imports =
            crate::sanitize::escape_inline_script(&serde_json::to_string(&imports).unwrap());
        rows.push(format!("[{index},{key},{decode},{imports}{window}]"));
    }
    let prefix = optional(plain > 0, || {
        let digest = crate::web_keep::plan_digest12(plan);
        format!("PERSIST_PRE='exact:persist:v1:{digest}:',")
    });
    // A legacy value has no confirmed owner.
    let script = select_template(include_str!("web-settings.js"), "account", account);
    let script = select_template(&script, "legacy", has_imports && !account);
    let script = select_template(&script, "window", windows > 0);
    let script = select_template(&script, "origin", windows < rows.len());
    let script = select_template(&script, "settings", plain < rows.len());
    let script = crate::events::compact_script(&script);
    Ok(format!(
        "const {prefix}PERSIST_SLOTS=[{}];\n{script}",
        rows.join(",")
    ))
}

impl Settings {
    fn named(&self, name: &str) -> Option<(String, &Slot)> {
        let slot = self.slots.get(name)?;
        let key = format!("exact:settings:{}:{}:{name}", self.namespace, self.version);
        Some((quote(&key), slot))
    }

    pub(crate) fn read(manifest: &Value, plan: &Plan) -> Result<Option<Self>, String> {
        let Some(raw) = manifest.get("web_settings") else {
            return Ok(None);
        };
        let mut settings: Self =
            serde_json::from_value(raw.clone()).map_err(|why| format!("web_settings: {why}"))?;
        if raw.get("namespace").is_none() {
            settings.namespace = manifest["app"]["id"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
        }
        if settings.namespace.is_empty()
            || !settings
                .namespace
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(
                "web_settings.namespace needs letters, digits, dots, hyphens or underscores".into(),
            );
        }
        if settings.slots.is_empty() {
            return Err("web_settings.slots needs at least one root persisted state".into());
        }
        for (name, slot) in &settings.slots {
            if !plan
                .slots
                .iter()
                .any(|s| s.persist && s.owner.is_none() && plan.str(s.name) == name)
            {
                return Err(format!(
                    "web_settings.slots.{name} must name a root state declared persist"
                ));
            }
            if slot
                .from
                .iter()
                .any(|s| s.key.is_empty() || s.key.starts_with("exact:settings:"))
            {
                return Err(format!("web_settings.slots.{name}.from needs a named legacy key outside the stable settings namespace"));
            }
        }
        Ok(Some(settings))
    }
}
