//! A shape named where a module's declaration takes a `shape-name` (LLP
//! 1133.016 D8, D15 item 4): the literal names one of the app's shapes, and
//! the call carries that shape's JSON Schema, in the subset every platform's
//! constrained decoding takes. Optional fields and fields with defaults
//! may be omitted. Named shapes are inlined and enums list their strings.

use crate::CompileError;
use contract_syntax::{Expr, File, ModuleDecl, ShapeDecl, Span, Stmt, TypeExpr};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// Keep literal tool inputs on their module row for the data module's type check (LLP 1133.016 D9).
pub(crate) fn tool_inputs(
    file: &mut File,
    shapes: &HashMap<String, ShapeDecl>,
    field_defaults: &contract_syntax::FieldDefaults,
) {
    fn walk(
        body: &[Stmt],
        module: &ModuleDecl,
        shapes: &HashMap<String, ShapeDecl>,
        field_defaults: &contract_syntax::FieldDefaults,
        out: &mut Vec<Value>,
    ) {
        for stmt in body {
            let args = match stmt {
                Stmt::Send { source, args, .. } if source == &module.name => args,
                Stmt::If {
                    then, otherwise, ..
                } => {
                    walk(then, module, shapes, field_defaults, out);
                    walk(otherwise, module, shapes, field_defaults, out);
                    continue;
                }
                Stmt::Match { some, none, .. } => {
                    walk(&some.1, module, shapes, field_defaults, out);
                    walk(none, module, shapes, field_defaults, out);
                    continue;
                }
                Stmt::MatchArms { arms, .. } => {
                    for arm in arms {
                        walk(&arm.body, module, shapes, field_defaults, out);
                    }
                    continue;
                }
                Stmt::Call { body, .. } => {
                    walk(body, module, shapes, field_defaults, out);
                    continue;
                }
                Stmt::Let { .. }
                | Stmt::Assign { .. }
                | Stmt::Command { .. }
                | Stmt::Send { .. }
                | Stmt::Refresh { .. }
                | Stmt::More { .. }
                | Stmt::Retry { .. } => continue,
            };
            let named = |args: &[Expr], name: &str| {
                args.iter().find_map(|arg| match arg {
                    Expr::NamedArg(n, value, _) if n == name => Some(value.as_ref().clone()),
                    _ => None,
                })
            };
            let Some(Expr::List(tools, _)) = named(args, "tools") else {
                continue;
            };
            for tool in tools {
                let Expr::Call(_, fields, _) = tool else {
                    continue;
                };
                let Some(Expr::Str(name, _)) = named(&fields, "name") else {
                    continue;
                };
                let input = match named(&fields, "inputSchema") {
                    Some(Expr::Str(name, _)) => schema(&name, shapes, field_defaults).ok(),
                    _ => None,
                };
                let tool = json!({ "name": name, "inputSchema": input });
                if !out.contains(&tool) {
                    out.push(tool);
                }
            }
        }
    }
    for module in &mut file.modules {
        let mut sub: Value = serde_json::from_str(&module.substitute).unwrap_or_default();
        if module.package != "@exact/language-model" || sub["handlers"] != "tools[].name" {
            continue;
        }
        let mut inputs = Vec::new();
        for component in &file.components {
            for action in &component.actions {
                walk(&action.body, module, shapes, field_defaults, &mut inputs);
            }
        }
        if !inputs.is_empty() {
            sub["toolInputs"] = Value::Array(inputs);
            module.substitute = sub.to_string();
        }
    }
}

/// The JSON Schema of shape `name`, or why there is none.
pub(crate) fn schema(
    name: &str,
    shapes: &HashMap<String, ShapeDecl>,
    field_defaults: &contract_syntax::FieldDefaults,
) -> Result<Value, String> {
    let mut path = Vec::new();
    record(name, shapes, field_defaults, &mut path)
}

fn record(
    name: &str,
    shapes: &HashMap<String, ShapeDecl>,
    field_defaults: &contract_syntax::FieldDefaults,
    path: &mut Vec<String>,
) -> Result<Value, String> {
    let Some(shape) = shapes.get(name) else {
        return Err(format!("`{name}` is not one of this app's shapes"));
    };
    if path.iter().any(|p| p == name) {
        return Err(format!(
            "`{name}` names itself, which no schema here can hold"
        ));
    }
    path.push(name.to_owned());
    let mut properties = Map::new();
    let mut required = Vec::new();
    for f in &shape.fields {
        let (ty, optional) = match &f.ty {
            TypeExpr::Option(inner, _) => (inner.as_ref(), true),
            ty => (ty, false),
        };
        let has_default = field_defaults.contains_key(&(name.to_owned(), f.name.clone()));
        let mut schema = of(ty, shapes, field_defaults, path)?;
        if optional && has_default {
            schema["type"] = json!([schema["type"], "null"]);
        }
        properties.insert(f.name.clone(), schema);
        if !optional && !has_default {
            required.push(Value::String(f.name.clone()));
        }
    }
    path.pop();
    Ok(json!({ "type": "object", "properties": properties, "required": required }))
}

fn of(
    ty: &TypeExpr,
    shapes: &HashMap<String, ShapeDecl>,
    field_defaults: &contract_syntax::FieldDefaults,
    path: &mut Vec<String>,
) -> Result<Value, String> {
    Ok(match ty {
        TypeExpr::Enum(members, _) => json!({ "type": "string", "enum": members }),
        TypeExpr::Id(_, contract_syntax::IdCarrier::String, _) => json!({ "type": "string" }),
        TypeExpr::Id(_, contract_syntax::IdCarrier::Number, _) => json!({ "type": "number" }),
        TypeExpr::List(item, _) => {
            json!({ "type": "array", "items": of(item, shapes, field_defaults, path)? })
        }
        TypeExpr::BoundedList(item, maximum, _) => {
            json!({ "type": "array", "items": of(item, shapes, field_defaults, path)?, "maxItems": maximum.get() })
        }
        TypeExpr::Option(inner, _) => of(inner, shapes, field_defaults, path)?,
        TypeExpr::Action(..) => return Err("actions cannot appear in a JSON schema".into()),
        TypeExpr::Infer(_) => return Err("inferred types cannot appear in a JSON schema".into()),
        TypeExpr::Named(n, _) => match n.as_str() {
            "string" => json!({ "type": "string" }),
            "number" => json!({ "type": "number" }),
            "bool" => json!({ "type": "boolean" }),
            shape => record(shape, shapes, field_defaults, path)?,
        },
    })
}

/// Each literal shape name `options` write at `paths` (`responseConstraint`,
/// `tools[].inputSchema`) replaced by its schema's JSON text; a computed one,
/// or a name that is no shape, refused.
pub(crate) fn rewrite(
    declared: &str,
    paths: &[String],
    options: &mut [(String, Expr)],
    shapes: &HashMap<String, ShapeDecl>,
    field_defaults: &contract_syntax::FieldDefaults,
    errors: &mut Vec<CompileError>,
) {
    for path in paths {
        let (option, rest) = match path.split_once('.') {
            Some((head, rest)) => (head, Some(rest)),
            None => (path.as_str(), None),
        };
        let (option, each) = match option.strip_suffix("[]") {
            Some(o) => (o, true),
            None => (option, false),
        };
        let Some((_, value)) = options.iter_mut().find(|(n, _)| n == option) else {
            continue;
        };
        let mut at =
            |e: &mut Expr| at_field(e, rest, declared, path, shapes, field_defaults, errors);
        match (each, value) {
            (true, Expr::List(items, _)) => items.iter_mut().for_each(&mut at),
            (true, other) => errors.push(refusal(
                format!(
                    "`{declared}`'s `{option}` is a literal list, so the bake can read each `{}`",
                    rest.unwrap_or("")
                ),
                other.span(),
            )),
            (false, value) => at(value),
        }
    }
}

/// The shape name at `field` of `record` (a record constructor), or `record`
/// itself when there is no field.
fn at_field(
    e: &mut Expr,
    field: Option<&str>,
    declared: &str,
    path: &str,
    shapes: &HashMap<String, ShapeDecl>,
    field_defaults: &contract_syntax::FieldDefaults,
    errors: &mut Vec<CompileError>,
) {
    let target = match field {
        None => Some(e),
        Some(field) => {
            match e {
                Expr::Call(_, args, _) => args.iter_mut().find_map(|a| match a {
                    Expr::NamedArg(n, v, _) if n == field => Some(v.as_mut()),
                    _ => None,
                }),
                other => {
                    errors.push(refusal(
                    format!("`{declared}`'s `{path}` is written in a record literal the bake can read"),
                    other.span(),
                ));
                    None
                }
            }
        }
    };
    let Some(target) = target else { return };
    match target {
        Expr::Str(name, at) => match schema(name, shapes, field_defaults) {
            Ok(s) => *target = Expr::Str(s.to_string(), *at),
            Err(why) => errors.push(refusal(format!("`{declared}`'s `{path}`: {why}"), *at)),
        },
        // An omitted option stays omitted.
        Expr::None(_) => {}
        other => errors.push(refusal(
            format!("`{declared}`'s `{path}` names a shape by a literal, `\"Title\"`, so the bake can write its schema"),
            other.span(),
        )),
    }
}

fn refusal(message: String, span: Span) -> CompileError {
    CompileError {
        pass: "use",
        id: "contract-module-shape-name".into(),
        message,
        span,
        file: None,
        related: Box::new([]),
    }
}

#[test]
fn bounded_lists_export_each_array_maximum() {
    let file = contract_syntax::parse("type Props = {\n  rows: number[2][8],\n}\n").unwrap();
    let shapes = file
        .shapes
        .into_iter()
        .map(|row| (row.name.clone(), row))
        .collect();
    let actual = schema("Props", &shapes, &Default::default()).unwrap();
    assert_eq!(
        actual["properties"]["rows"],
        json!({
            "type": "array", "maxItems": 8,
            "items": {"type": "array", "maxItems": 2, "items": {"type": "number"}}
        })
    );
}

#[test]
fn field_defaults_allow_omission_in_input_schema() {
    let file = contract_syntax::parse(
        r#"type Row = { id: string, pin: bool = true, seen: bool? = false }
"#,
    )
    .unwrap();
    let shapes = file
        .shapes
        .iter()
        .map(|s| (s.name.clone(), s.clone()))
        .collect();
    let schema = schema("Row", &shapes, &file.names.vnext().unwrap().field_defaults).unwrap();
    assert_eq!(schema["required"], json!(["id"]));
    assert_eq!(
        schema["properties"]["seen"]["type"],
        json!(["boolean", "null"])
    );
    assert_eq!(schema["properties"]["pin"]["type"], "boolean");
}
