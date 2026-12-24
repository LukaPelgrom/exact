//! Typed input traits and UIKit mappings declared in the scene table.
use super::*;

// The tool emits C headers for both product layouts. Device builds generate
// the Rust record only for the layout selected by their plan.
pub fn select_fields(table: &mut Value) {
    if env::var_os("CARGO_CFG_EXACT_CORE_PRODUCT").is_some()
        && matches!(env::var("CARGO_CFG_TARGET_OS").as_deref(), Ok("ios" | "android"))
    {
        for row in table["tables"].as_array_mut().unwrap() {
            row["fields"].as_array_mut().unwrap().retain(|field| {
                field[2]["optional"].as_str().is_none_or(|key| {
                    env::var_os(format!("CARGO_CFG_EXACT_{}", key.to_uppercase())).is_some()
                })
            });
        }
    }
}

fn optional<'a>(fields: &'a [Value], name: &str) -> Option<&'a str> {
    let field = fields.iter().find(|field| field[0] == name)?;
    let key = field[2]["optional"].as_str()?;
    assert_eq!(field[1], "u32");
    Some(key)
}

pub fn attributes(fields: &[Value], defaults: &[Value], name: &str) -> &'static str {
    if optional(fields, name).is_some() {
        "#[serde(default, skip_serializing_if = \"is_zero\")]\n"
    } else if defaults.iter().any(|field| field[0] == name) {
        "#[serde(default)]\n"
    } else {
        ""
    }
}

pub fn member(fields: &[Value], name: &str, ty: &str) -> String {
    match optional(fields, name) {
        Some(key) => format!("#ifndef EXACT_NO_{}\n{ty} {name};\n#endif", key.to_uppercase()),
        None => format!("{ty} {name};"),
    }
}

fn numbered_events(rows: &[Value]) -> impl Iterator<Item = (usize, &str)> {
    rows.iter().map(|row| {
        let wire = usize::try_from(row[1].as_u64().unwrap()).unwrap();
        (wire, s(&row[0]))
    })
}

pub fn generate(table: &Value, rust: &mut String, swift: &mut String) {
    if list(&table["tables"])
        .iter()
        .any(|r| list(&r["fields"]).iter().any(|f| f[2]["optional"].is_string()))
    {
        rust.push_str("fn is_zero(n: &u32) -> bool { *n == 0 }\n");
    }
    if list(&table["tables"]).iter().any(|r| r["feature"] == "admission") {
        enumeration(rust, swift, "ScopeScheme", list(&table["scope_schemes"]));
        enumeration(rust, swift, "ScopeAccent", list(&table["scope_accents"]));
    }
    if let Some(events) = table["native_events"].as_array() {
        let mut events = numbered_events(events).collect::<Vec<_>>();
        events.sort_unstable_by_key(|row| row.0);
        let mut fields = events.clone();
        fields.extend(numbered_events(list(&table["native_field_events"])));
        fields.sort_unstable_by_key(|row| row.0);
        let (mut core_swift, mut field_swift) = (String::new(), String::new());
        if env::var_os("CARGO_CFG_EXACT_CANVAS_FIELD_EVENTS").is_some() {
            enumeration_numbered(rust, &mut field_swift, "NativeEvent", &fields, None);
            enumeration_numbered(&mut String::new(), &mut core_swift, "NativeEvent", &events, None);
        } else {
            enumeration_numbered(rust, &mut core_swift, "NativeEvent", &events, None);
            enumeration_numbered(
                &mut String::new(),
                &mut field_swift,
                "NativeEvent",
                &fields,
                None,
            );
        }
        w!(swift, "#if CANVAS_FIELD_EVENTS\n{field_swift}#else\n{core_swift}#endif\n");
    }
    if let Some(commands) = table["native_commands"].as_object() {
        let actions = [
            ("ShowModal", "show-modal"),
            ("Close", "close"),
            ("Show", "show-popover"),
            ("Hide", "hide-popover"),
            ("Toggle", "toggle-popover"),
        ];
        w!(
            rust,
            "pub fn dialog_command(action: exact_schema::DialogAction) -> u32 {{ match action {{"
        );
        for (action, name) in actions {
            let id = commands[name].as_u64().unwrap();
            w!(rust, "exact_schema::DialogAction::{action} => {id},");
        }
        w!(rust, "}} }}\n");
        let cases =
            commands.iter().map(|(name, id)| format!("{name:?} => Ok({id}),")).collect::<String>();
        w!(rust,"pub fn native_command(value:&str) -> Result<u32,String> {{ match value.to_ascii_lowercase().as_str() {{ {cases}_ => Err(format!(\"command `{{value}}` has no native presentation; use show-modal, close, request-close or a popover command\")) }} }}\n");
    }
    for (name, rows) in table["field_traits"].as_object().unwrap() {
        let cases = rows
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let words = r[0]
                    .as_str()
                    .unwrap()
                    .split(' ')
                    .map(|s| format!("{s:?}"))
                    .collect::<Vec<_>>()
                    .join(" | ");
                format!("{words} => Ok({i}),\n")
            })
            .collect::<String>();
        w!(rust,"pub fn field_{name}(value: &str) -> Result<u32,String> {{ match value {{ {cases}_ => Err(format!(\"{name} `{{value}}` has no UIKit meaning; use a token in scene/tables/scene.json\")) }} }}\n");
        if name == "content" {
            let cases = rows.as_array().unwrap().iter().enumerate().map(|(i,r)| {
                let value = r[1].as_str().unwrap();
                let value = if value == "nil" { "nil".into() } else { format!(".{value}") };
                if let Some(version) = r.get(2).and_then(Value::as_str) {
                    format!("case {i}: if #available(iOS {version}, *) {{ return {value} }}; preconditionFailure(\"autocomplete requires iOS {version}\")\n")
                } else { format!("case {i}: return {value}\n") }
            }).collect::<String>();
            w!(swift,"#if canImport(UIKit)\nimport UIKit\nfunc fieldContent(_ value: UInt32) -> UITextContentType? {{ switch value {{ {cases}default: preconditionFailure(\"unknown content type; regenerate scene\") }} }}\n#endif\n");
        } else {
            let ty = match name.as_str() {
                "capitalization" => "UITextAutocapitalizationType",
                "keyboard" => "UIKeyboardType",
                "returnkey" => "UIReturnKeyType",
                _ => panic!("unknown field trait"),
            };
            let cases = rows
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
                .map(|(i, r)| format!("case {i}: return .{}\n", s(&r[1])))
                .collect::<String>();
            w!(swift,"#if canImport(UIKit)\nimport UIKit\nfunc field_{name}(_ value: UInt32) -> {ty} {{ switch value {{ {cases}default: preconditionFailure(\"unknown {name}; regenerate scene\") }} }}\n#endif\n");
        }
    }
}

pub(super) fn select_interest(table: &mut Value) {
    if std::env::var_os("CARGO_CFG_EXACT_INTEREST").is_none() {
        return;
    }
    for row in table["tables"].as_array_mut().unwrap() {
        if row.get("interest_fields").is_some() {
            row["native_fields"] = row["interest_fields"].take();
            row["default_fields"] = row["native_fields"].clone();
            let range = row["interest_commands"].take();
            let fields = row["fields"].as_array_mut().unwrap();
            fields.iter_mut().find(|f| f[0] == "command").unwrap()[2] = range;
        }
    }
}
