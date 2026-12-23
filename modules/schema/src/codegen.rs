//! Multi-target typed code generator from one Contract-typed schema
//! (LLP 1172.008 E3, E8, E13).
//!
//! Emits Swift 6, Kotlin, Rust, TypeScript `.d.ts` + JS unit-test mock harness,
//! `exact vocab` entries, Markdown reference docs, and `buildServer.json` BSP metadata.

use crate::{
    EnumDecl, ExecutionAffinity, FieldDecl, ModuleSchema, OperationDecl, ShapeDecl, TypeRef,
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::{self, Write as _};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedFile {
    pub relative_path: String,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VocabEntry {
    pub package_id: String,
    pub kind: String,
    pub name: String,
    pub slice: String,
    pub doc: String,
}

/// Reachable ID entities in lexical order and enums and shapes in declaration order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReachableTypes<'a> {
    pub ids: BTreeSet<&'a str>,
    pub enums: Vec<&'a EnumDecl>,
    pub shapes: Vec<&'a ShapeDecl>,
}

impl ReachableTypes<'_> {
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty() && self.enums.is_empty() && self.shapes.is_empty()
    }
}

fn view_types(view: &crate::ViewDecl) -> impl Iterator<Item = &TypeRef> {
    view.props
        .iter()
        .chain(view.commands.iter().flat_map(|c| &c.args))
        .map(|f| &f.ty)
        .chain(view.events.iter().map(|e| &e.payload))
}

fn nested(ty: &TypeRef) -> impl Iterator<Item = &TypeRef> {
    std::iter::successors(Some(ty), |ty| match ty {
        TypeRef::Option { inner } | TypeRef::List { item: inner, .. } => Some(inner),
        _ => None,
    })
}

/// The types `slices` reach: each type named by their operations (arguments,
/// result and callbacks), published values, streams and views, and each type named by a
/// field of a reached shape, to a fixed point. This is a slice's type projection in its
/// `target_schema_digest` too, so a type no requested slice reaches is neither generated
/// nor hashed for it (P9).
pub fn reachable_types<'a>(schema: &'a ModuleSchema, slices: &[&str]) -> ReachableTypes<'a> {
    let wanted = |slice: &String| slices.contains(&slice.as_str());
    let mut pending: Vec<&TypeRef> = Vec::new();
    for op in schema.operations.iter().filter(|o| wanted(&o.slice)) {
        pending.extend(op.args.iter().map(|f| &f.ty));
        pending.push(&op.result);
        for cb in &op.callbacks {
            pending.extend(cb.args.iter().map(|f| &f.ty));
            pending.push(&cb.result);
        }
    }
    for pv in schema.published_values.iter().filter(|p| wanted(&p.slice)) {
        pending.push(&pv.ty);
    }
    for st in schema.streams.iter().filter(|s| wanted(&s.slice)) {
        pending.push(&st.item);
    }
    for v in schema.views.iter().filter(|v| wanted(&v.slice)) {
        pending.extend(view_types(v));
    }
    let shapes: BTreeMap<&str, &ShapeDecl> = if schema.shapes.is_empty() {
        BTreeMap::new()
    } else {
        schema.shapes.iter().map(|s| (s.name.as_str(), s)).collect()
    };
    let mut ids = BTreeSet::new();
    let mut reached: BTreeSet<&str> = BTreeSet::new();
    while let Some(ty) = pending.pop() {
        match nested(ty).last() {
            Some(TypeRef::Id { entity }) => {
                ids.insert(entity.as_str());
            }
            Some(TypeRef::Named { name }) if reached.insert(name) => {
                if let Some(shape) = shapes.get(name.as_str()) {
                    pending.extend(shape.fields.iter().map(|f| &f.ty));
                }
            }
            _ => {}
        }
    }
    ReachableTypes {
        ids,
        enums: (schema.enums.iter())
            .filter(|e| reached.contains(e.name.as_str()))
            .collect(),
        shapes: (schema.shapes.iter())
            .filter(|s| reached.contains(s.name.as_str()))
            .collect(),
    }
}

/// Refuses an empty slice list, a slice `schema` does not declare and a slice named twice.
fn declared_slices(schema: &ModuleSchema, slices: &[&str]) -> Result<(), String> {
    let package = &schema.package_id;
    if slices.is_empty() {
        return Err(format!("{package}: name at least one slice to generate"));
    }
    for (i, slice) in slices.iter().enumerate() {
        if schema.slice(slice).is_none() {
            let declared: Vec<&str> = schema.slices.iter().map(|s| s.name.as_str()).collect();
            return Err(format!(
                "{package} declares no slice `{slice}`; its slices are: {}",
                declared.join(", ")
            ));
        }
        if slices[..i].contains(slice) {
            return Err(format!("{package}: slice `{slice}` is named twice"));
        }
    }
    Ok(())
}

fn operations<'a>(schema: &'a ModuleSchema, slice: &str) -> Vec<&'a OperationDecl> {
    (schema.operations.iter())
        .filter(|o| o.slice == slice)
        .collect()
}

/// Swift and Kotlin argument types preserve underscores in operation identifiers.
pub fn args_name<'a>(schema: &'a ModuleSchema, op: &'a OperationDecl) -> impl fmt::Display + 'a {
    let prefix = pascal_slug(&schema.package_id);
    let name = pascal_ident(&op.name);
    fmt::from_fn(move |f| write!(f, "{prefix}_{name}Args"))
}

fn callback_name(type_prefix: &str, op: &OperationDecl, callback: &str) -> String {
    format!(
        "{type_prefix}_{}_{}Callback",
        pascal_ident(&op.name),
        pascal_ident(callback)
    )
}

fn interface_name(type_prefix: &str, slice: &str) -> String {
    format!("{type_prefix}{}Slice", pascal_slug(slice))
}

#[derive(Clone, Copy)]
enum DeclSource<'a> {
    Id(&'a str),
    Enum(&'a str),
    Shape(&'a str),
    OpArgs(&'a str, &'a str),
    OpCallback(&'a str, &'a str, &'a str),
    SliceInterface(&'a str),
    SliceTrait(&'a str),
    Provider(&'a str),
    View(&'a str),
    SharedTypesFile,
    SliceFile(&'a str),
}

impl fmt::Display for DeclSource<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Id(entity) => write!(f, "Id<{entity}>"),
            Self::Enum(name) => write!(f, "enum `{name}`"),
            Self::Shape(name) => write!(f, "shape `{name}`"),
            Self::OpArgs(slice, op) => write!(f, "slice `{slice}` operation `{op}` arguments"),
            Self::OpCallback(slice, op, cb) => {
                write!(f, "slice `{slice}` operation `{op}` callback `{cb}`")
            }
            Self::SliceInterface(slice) => write!(f, "slice `{slice}` interface"),
            Self::SliceTrait(slice) => write!(f, "slice `{slice}` trait"),
            Self::Provider(id) => write!(f, "provider of `{id}`"),
            Self::View(tag) => write!(f, "view `{tag}`"),
            Self::SharedTypesFile => f.write_str("the shared types file"),
            Self::SliceFile(slice) => write!(f, "slice `{slice}`"),
        }
    }
}

fn check_distinct<'a>(
    package: &str,
    what: &str,
    entries: impl IntoIterator<Item = (Cow<'a, str>, DeclSource<'a>)>,
) -> Result<(), String> {
    let mut first: HashMap<Cow<'a, str>, DeclSource<'a>> = HashMap::new();
    let mut clashes = Vec::new();
    for (name, source) in entries {
        if let Some(&earlier) = first.get(&name) {
            clashes.push(format!(
                "{earlier} and {source} both generate {what} `{name}`"
            ));
        } else {
            first.insert(name, source);
        }
    }
    if clashes.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{package}: {}; rename one of each pair",
        clashes.join("; ")
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Language {
    Swift,
    Kotlin,
    Rust,
}

fn check_declarations<'a>(
    schema: &'a ModuleSchema,
    slices: &[&'a str],
    types: &ReachableTypes<'a>,
    language: Language,
) -> Result<(), String> {
    use DeclSource::*;
    let prefix = pascal_slug(&schema.package_id);
    let mut entries = Vec::new();
    for e in &types.enums {
        entries.push((Cow::Borrowed(e.name.as_str()), Enum(&e.name)));
    }
    for s in &types.shapes {
        entries.push((Cow::Borrowed(s.name.as_str()), Shape(&s.name)));
    }
    let mut record = |name: String, source| entries.push((Cow::Owned(name), source));
    if language == Language::Swift {
        for &entity in &types.ids {
            record(format!("ExactId_{entity}"), Id(entity));
        }
    }
    for &slice in slices {
        for op in schema.operations.iter().filter(|op| op.slice == slice) {
            let source = OpArgs(slice, &op.name);
            if language == Language::Rust {
                record(rust_args(&op.name), source);
                continue;
            }
            record(args_name(schema, op).to_string(), source);
            for cb in &op.callbacks {
                record(
                    callback_name(&prefix, op, &cb.name),
                    OpCallback(slice, &op.name, &cb.name),
                );
            }
        }
        if language == Language::Rust {
            record(rust_shim(schema, slice), SliceTrait(slice));
        } else {
            record(interface_name(&prefix, slice), SliceInterface(slice));
        }
    }
    if language == Language::Swift && schema.kind == crate::ModuleKind::AppLocal {
        record(swift_provider(&prefix), Provider(&schema.package_id));
        for v in &schema.views {
            record(swift_view(&prefix, &v.name), View(&v.name));
        }
    }
    check_distinct(&schema.package_id, "the declaration", entries)
}

fn types_label(slices: &[&str]) -> String {
    format!("types of slices: {}", slices.join(", "))
}

/// One target language's file layout and emitters, shared by its single-slice and package
/// generators.
struct Native<'a> {
    language: Language,
    path: fn(&ModuleSchema, &str) -> String,
    header: &'a dyn Fn(&str) -> String,
    types: fn(&mut String, &ReachableTypes),
    slice: fn(&mut String, &ModuleSchema, &str),
}

fn native_slice(
    schema: &ModuleSchema,
    slice: &str,
    native: &Native,
) -> Result<GeneratedFile, String> {
    declared_slices(schema, &[slice])?;
    let types = reachable_types(schema, &[slice]);
    check_declarations(schema, &[slice], &types, native.language)?;
    let mut out = (native.header)(&format!("slice: {slice}"));
    (native.types)(&mut out, &types);
    (native.slice)(&mut out, schema, slice);
    Ok(GeneratedFile {
        relative_path: (native.path)(schema, slice),
        content: out,
    })
}

fn native_package(
    schema: &ModuleSchema,
    slices: &[&str],
    native: &Native,
) -> Result<Vec<GeneratedFile>, String> {
    declared_slices(schema, slices)?;
    let types = reachable_types(schema, slices);
    check_declarations(schema, slices, &types, native.language)?;
    let mut files: Vec<(GeneratedFile, DeclSource<'_>)> = Vec::with_capacity(slices.len() + 1);
    if !types.enums.is_empty()
        || !types.shapes.is_empty()
        || (native.language == Language::Swift && !types.ids.is_empty())
    {
        let mut out = (native.header)(&types_label(slices));
        (native.types)(&mut out, &types);
        let path = (native.path)(schema, "types");
        files.push((
            GeneratedFile {
                relative_path: path,
                content: out,
            },
            DeclSource::SharedTypesFile,
        ));
    }
    for &slice in slices {
        let mut out = (native.header)(&format!("slice: {slice}"));
        (native.slice)(&mut out, schema, slice);
        files.push((
            GeneratedFile {
                relative_path: (native.path)(schema, slice),
                content: out,
            },
            DeclSource::SliceFile(slice),
        ));
    }
    check_distinct(
        &schema.package_id,
        "the file",
        files
            .iter()
            .map(|(file, src)| (Cow::Borrowed(file.relative_path.as_str()), *src)),
    )?;
    Ok(files.into_iter().map(|(file, _)| file).collect())
}

pub(crate) mod names;
use names::Position::{Argument, Operation, TypeKeyword};
pub use names::{
    host_identifiers, pascal_slug, swift_command, swift_event, swift_label, swift_member,
    swift_provider, swift_type_name, swift_view,
};
use names::{
    kotlin, kotlin_case, pascal_ident, rust, rust_args, rust_case, rust_command, rust_event,
    rust_field, rust_shim, snake_case, snake_ident, snake_slug, swift_case, ts,
};

/// Generates Swift 6 (`-swift-version 6`) strict-concurrency typed stubs importing
/// `module_alias` (`ExactModules` or `ExactModules_<ToolchainABI>`) for one slice, with the
/// enums and shapes it reaches ([`reachable_types`]) and no other. Two slices of one package
/// compiled into one target take [`generate_swift6_package`] instead, which declares each
/// type once. Refuses two sources of one top-level name.
/// Contains zero `[String: Any]` dictionaries and zero mutable `static var`.
pub fn generate_swift6(
    schema: &ModuleSchema,
    slice: &str,
    module_alias: &str,
) -> Result<GeneratedFile, String> {
    let header = |label: &str| swift_header(schema, label, module_alias);
    native_slice(schema, slice, &swift_native(&header))
}

/// Generates one Swift target for `slices` of one package: `{prefix}_types.swift` declares
/// each enum and shape the slices reach, once (omitted when they reach none), and
/// `{prefix}_{slice}.swift` holds each slice's argument structs, callback handles and
/// protocol. Refuses an empty, unknown or repeated slice name, two sources of one top-level
/// name, and a slice whose file is the types file.
pub fn generate_swift6_package(
    schema: &ModuleSchema,
    slices: &[&str],
    module_alias: &str,
) -> Result<Vec<GeneratedFile>, String> {
    let header = |label: &str| swift_header(schema, label, module_alias);
    native_package(schema, slices, &swift_native(&header))
}

fn swift_native<'a>(header: &'a dyn Fn(&str) -> String) -> Native<'a> {
    Native {
        language: Language::Swift,
        path: swift_path,
        header,
        types: emit_swift_types,
        slice: emit_swift_slice,
    }
}

fn swift_path(schema: &ModuleSchema, stem: &str) -> String {
    format!(
        "generated/swift/{}_{stem}.swift",
        pascal_slug(&schema.package_id)
    )
}

fn swift_header(schema: &ModuleSchema, label: &str, module_alias: &str) -> String {
    let mut out = String::with_capacity(2048);
    writeln!(
        out,
        "// Generated by exact-module-schema for {} ({label}).",
        schema.package_id
    )
    .unwrap();
    writeln!(out, "// Do not edit by hand (LLP 1172.008 E3, P15).").unwrap();
    writeln!(out, "import {module_alias}\n").unwrap();
    out
}

fn emit_swift_types(out: &mut String, types: &ReachableTypes) {
    for entity in &types.ids {
        writeln!(
            out,
            "public struct ExactId_{entity}: Swift.RawRepresentable, Codable, Swift.Hashable, Sendable {{
    public let rawValue: String
    public init(rawValue: String) {{ self.rawValue = rawValue }}
}}\n"
        )
        .unwrap();
    }
    for e in &types.enums {
        emit_swift_enum(out, e);
    }
    for s in &types.shapes {
        writeln!(
            out,
            "public struct {}: Sendable, Equatable {{",
            swift_type_name(&s.name)
        )
        .unwrap();
        emit_swift_fields(out, &s.fields);
        writeln!(out, "}}\n").unwrap();
    }
}

/// The argument structs, callback handles and protocol of `slice`.
fn emit_swift_slice(out: &mut String, schema: &ModuleSchema, slice: &str) {
    let type_prefix = pascal_slug(&schema.package_id);
    let ops = operations(schema, slice);
    for op in &ops {
        let args = args_name(schema, op);
        writeln!(out, "public struct {args}: Sendable, Equatable {{").unwrap();
        emit_swift_fields(out, &op.args);
        writeln!(out, "    public func validate() throws {{").unwrap();
        for f in &op.args {
            emit_swift_validation(out, &f.name, &f.ty, f.optional);
        }
        writeln!(out, "    }}").unwrap();
        writeln!(out, "}}\n").unwrap();

        for cb in &op.callbacks {
            writeln!(
                out,
                "public struct {}: Sendable {{",
                callback_name(&type_prefix, op, &cb.name)
            )
            .unwrap();
            writeln!(out, "    public let authority: CallbackAuthority").unwrap();
            writeln!(out, "    public let budgetMs: UInt32 = {}", cb.budget_ms).unwrap();
            writeln!(out, "    public init(authority: CallbackAuthority) {{").unwrap();
            writeln!(out, "        self.authority = authority").unwrap();
            writeln!(out, "    }}").unwrap();
            writeln!(out, "}}\n").unwrap();
        }
    }

    writeln!(
        out,
        "public protocol {}: ExactModuleSlice, Sendable {{",
        interface_name(&type_prefix, slice)
    )
    .unwrap();
    for op in &ops {
        if op.affinity == ExecutionAffinity::Main {
            writeln!(out, "    @MainActor").unwrap();
        }
        writeln!(
            out,
            "    func {}(context: CallContext, args: {}) async throws -> {}",
            swift_member(&op.name),
            args_name(schema, op),
            SwiftType(&op.result, false)
        )
        .unwrap();
    }
    writeln!(out, "    func destroy(sessionId: UInt64) async").unwrap();
    writeln!(out, "}}").unwrap();
}

fn emit_swift_enum(out: &mut String, e: &EnumDecl) {
    writeln!(
        out,
        "public enum {}: String, Sendable, Equatable, CaseIterable {{",
        swift_type_name(&e.name)
    )
    .unwrap();
    for m in &e.members {
        writeln!(out, "    case {} = {:?}", swift_member(&swift_case(m)), m).unwrap();
    }
    writeln!(out, "}}\n").unwrap();
}

fn emit_swift_fields(out: &mut String, fields: &[FieldDecl]) {
    for f in fields {
        writeln!(
            out,
            "    public let {}: {}",
            swift_member(&f.name),
            SwiftType(&f.ty, f.optional)
        )
        .unwrap();
    }
    write!(out, "    public init(").unwrap();
    let mut self_arg = Cow::Borrowed("_self");
    for (i, f) in fields.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        write!(out, "{}", swift_member(&f.name)).unwrap();
        // Even in backticks a parameter named self hides the instance.
        if f.name == "self" {
            while fields.iter().any(|field| field.name == self_arg) {
                self_arg.to_mut().push('_');
            }
            write!(out, " {self_arg}").unwrap();
        }
        write!(out, ": {}", SwiftType(&f.ty, f.optional)).unwrap();
        if f.optional {
            out.push_str(" = nil");
        }
    }
    writeln!(out, ") {{").unwrap();
    for f in fields {
        let member = swift_member(&f.name);
        let value = match f.name.as_str() {
            "self" => self_arg.as_ref(),
            name => name,
        };
        writeln!(out, "        self.{member} = {}", swift_member(value)).unwrap();
    }
    writeln!(out, "    }}").unwrap();
}

fn has_swift_validation(ty: &TypeRef) -> bool {
    match ty {
        TypeRef::Int { min, max } => min.is_some() || max.is_some(),
        TypeRef::Float { .. } => true,
        TypeRef::String { max_bytes } => max_bytes.is_some(),
        _ => false,
    }
}

fn emit_swift_validation(out: &mut String, name: &str, ty: &TypeRef, optional: bool) {
    if !has_swift_validation(ty) {
        return;
    }
    let indent = if optional { "            " } else { "        " };
    let member = swift_member(name);
    let prefix = if name == "self" { "self." } else { "" };
    let field = format_args!("{prefix}{member}");
    let val = if optional { format_args!("v") } else { field };
    if optional {
        writeln!(out, "        if let v = {field} {{").unwrap();
    }
    fn bounds<T: fmt::Display>(
        out: &mut String,
        field: &str,
        value: fmt::Arguments,
        indent: &str,
        min: &Option<T>,
        max: &Option<T>,
    ) {
        if let Some(lo) = min {
            writeln!(out, "{indent}if {value} < {lo} {{ throw ModuleCallError.invalidArgument(field: {field:?}, detail: \"below minimum {lo}\") }}").unwrap();
        }
        if let Some(hi) = max {
            writeln!(out, "{indent}if {value} > {hi} {{ throw ModuleCallError.invalidArgument(field: {field:?}, detail: \"above maximum {hi}\") }}").unwrap();
        }
    }
    match ty {
        TypeRef::Int { min, max } => bounds(out, name, val, indent, min, max),
        TypeRef::Float { min, max } => {
            writeln!(out, "{indent}if !{val}.isFinite {{ throw ModuleCallError.invalidArgument(field: {name:?}, detail: \"must be finite\") }}").unwrap();
            bounds(out, name, val, indent, min, max);
        }
        TypeRef::String {
            max_bytes: Some(max),
        } => {
            writeln!(out, "{indent}if {val}.utf8.count > {max} {{ throw ModuleCallError.invalidArgument(field: {name:?}, detail: \"exceeds {max} bytes\") }}").unwrap();
        }
        _ => {}
    }
    if optional {
        writeln!(out, "        }}").unwrap();
    }
}

struct SwiftType<'a>(&'a TypeRef, bool);

impl fmt::Display for SwiftType<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut ends_opt = false;
        match self.0 {
            TypeRef::Unit => f.write_str("Void")?,
            TypeRef::Bool => f.write_str("Bool")?,
            TypeRef::Int { .. } => f.write_str("Int64")?,
            TypeRef::Float { .. } => f.write_str("Double")?,
            TypeRef::Id { entity } => write!(f, "ExactId_{entity}")?,
            TypeRef::String { .. } => f.write_str("String")?,
            TypeRef::Bytes { .. } => f.write_str("[UInt8]")?,
            TypeRef::Option { inner } => {
                write!(f, "{}?", SwiftType(inner, false))?;
                ends_opt = true;
            }
            TypeRef::List { item, .. } => write!(f, "[{}]", SwiftType(item, false))?,
            TypeRef::Handle { .. } => f.write_str("ModuleHandleRef")?,
            TypeRef::Named { name } => {
                write!(f, "{}", swift_type_name(name))?;
                ends_opt = name.ends_with('?');
            }
        }
        if self.1 && !ends_opt {
            f.write_str("?")?;
        }
        Ok(())
    }
}

pub fn swift_type(ty: &TypeRef, optional: bool) -> String {
    format!("{}", SwiftType(ty, optional))
}

/// Generates typed Kotlin bindings for one slice, with zero `JSONObject` hand-parsing and
/// direct push callbacks, and the enums and shapes it reaches ([`reachable_types`]) and no
/// other. Two slices of one package compiled into one app take [`generate_kotlin_package`]
/// instead, which declares each type once. Refuses two sources of one top-level name.
pub fn generate_kotlin(schema: &ModuleSchema, slice: &str) -> Result<GeneratedFile, String> {
    let header = |label: &str| kotlin_header(schema, label);
    native_slice(schema, slice, &kotlin_native(&header))
}

/// Generates one Kotlin package for `slices` of one package: `{prefix}_types.kt` declares
/// each enum and shape the slices reach, once (omitted when they reach none), and
/// `{prefix}_{slice}.kt` holds each slice's argument classes, callback handles and
/// interface. Refuses an empty, unknown or repeated slice name, two sources of one top-level
/// name, and a slice whose file is the types file.
pub fn generate_kotlin_package(
    schema: &ModuleSchema,
    slices: &[&str],
) -> Result<Vec<GeneratedFile>, String> {
    let header = |label: &str| kotlin_header(schema, label);
    native_package(schema, slices, &kotlin_native(&header))
}

fn kotlin_native<'a>(header: &'a dyn Fn(&str) -> String) -> Native<'a> {
    Native {
        language: Language::Kotlin,
        path: kotlin_path,
        header,
        types: emit_kotlin_types,
        slice: emit_kotlin_slice,
    }
}

fn kotlin_path(schema: &ModuleSchema, stem: &str) -> String {
    format!(
        "generated/kotlin/{}_{stem}.kt",
        pascal_slug(&schema.package_id)
    )
}

fn kotlin_header(schema: &ModuleSchema, label: &str) -> String {
    let mut out = String::with_capacity(2048);
    writeln!(
        out,
        "// Generated by exact-module-schema for {} ({label}).",
        schema.package_id
    )
    .unwrap();
    writeln!(
        out,
        "package exact.modules.{}\n",
        snake_slug(&schema.package_id)
    )
    .unwrap();
    writeln!(out, "import exact.runtime.CallContext").unwrap();
    writeln!(out, "import exact.runtime.CallbackAuthority").unwrap();
    writeln!(out, "import exact.runtime.ModuleHandleRef\n").unwrap();
    out
}

fn emit_kotlin_fields(out: &mut String, fields: &[FieldDecl]) {
    for (i, f) in fields.iter().enumerate() {
        let comma = if i + 1 == fields.len() { "" } else { "," };
        writeln!(
            out,
            "    val {}: {}{comma}",
            kotlin(&f.name),
            KotlinType(&f.ty, f.optional)
        )
        .unwrap();
    }
}

fn emit_kotlin_types(out: &mut String, types: &ReachableTypes) {
    for e in &types.enums {
        writeln!(out, "enum class {}(val wire: String) {{", kotlin(&e.name)).unwrap();
        for (i, m) in e.members.iter().enumerate() {
            let sep = if i + 1 == e.members.len() { ";" } else { "," };
            writeln!(out, "    {}({:?}){sep}", kotlin_case(m), m).unwrap();
        }
        writeln!(out, "}}\n").unwrap();
    }
    for s in &types.shapes {
        writeln!(out, "data class {}(", kotlin(&s.name)).unwrap();
        emit_kotlin_fields(out, &s.fields);
        writeln!(out, ")\n").unwrap();
    }
}

/// The argument classes, callback handles and interface of `slice`.
fn emit_kotlin_slice(out: &mut String, schema: &ModuleSchema, slice: &str) {
    let type_prefix = pascal_slug(&schema.package_id);
    let ops = operations(schema, slice);
    for op in &ops {
        let args = args_name(schema, op);
        if op.args.is_empty() {
            writeln!(out, "object {args} {{").unwrap();
            writeln!(out, "    fun validate() {{}}").unwrap();
            writeln!(out, "}}\n").unwrap();
        } else {
            writeln!(out, "data class {args}(").unwrap();
            emit_kotlin_fields(out, &op.args);
            writeln!(out, ") {{").unwrap();
            writeln!(out, "    fun validate() {{").unwrap();
            for f in &op.args {
                if let TypeRef::Int { min, max } = &f.ty {
                    let name = &f.name;
                    let member = kotlin(name);
                    let mut bound = |op, limit, detail| {
                        if f.optional {
                            writeln!(out, "        {member}?.let {{ require(it {op} {limit}L) {{ \"{name}: {detail} {limit}\" }} }}").unwrap();
                        } else {
                            writeln!(out, "        require({member} {op} {limit}L) {{ \"{name}: {detail} {limit}\" }}").unwrap();
                        }
                    };
                    if let Some(lo) = min {
                        bound(">=", lo, "below minimum");
                    }
                    if let Some(hi) = max {
                        bound("<=", hi, "above maximum");
                    }
                }
            }
            writeln!(out, "    }}").unwrap();
            writeln!(out, "}}\n").unwrap();
        }
        for cb in &op.callbacks {
            writeln!(
                out,
                "data class {}(",
                callback_name(&type_prefix, op, &cb.name)
            )
            .unwrap();
            writeln!(out, "    val authority: CallbackAuthority,").unwrap();
            writeln!(out, ") {{").unwrap();
            writeln!(out, "    val budgetMs: Long").unwrap();
            writeln!(out, "        get() = {}L", cb.budget_ms).unwrap();
            writeln!(out, "}}\n").unwrap();
        }
    }

    writeln!(out, "interface {} {{", interface_name(&type_prefix, slice)).unwrap();
    for op in &ops {
        writeln!(
            out,
            "    suspend fun {}(context: CallContext, args: {}): {}",
            kotlin(&op.name),
            args_name(schema, op),
            KotlinType(&op.result, false)
        )
        .unwrap();
    }
    writeln!(out, "    fun destroy(sessionId: Long)").unwrap();
    writeln!(out, "}}").unwrap();
}

struct KotlinType<'a>(&'a TypeRef, bool);

impl fmt::Display for KotlinType<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut ends_opt = false;
        match self.0 {
            TypeRef::Unit => f.write_str("Unit")?,
            TypeRef::Bool => f.write_str("Boolean")?,
            TypeRef::Int { .. } => f.write_str("Long")?,
            TypeRef::Float { .. } => f.write_str("Double")?,
            TypeRef::Id { .. } | TypeRef::String { .. } => f.write_str("String")?,
            TypeRef::Bytes { .. } => f.write_str("ByteArray")?,
            TypeRef::Option { inner } => {
                write!(f, "{}?", KotlinType(inner, false))?;
                ends_opt = true;
            }
            TypeRef::List { item, .. } => write!(f, "List<{}>", KotlinType(item, false))?,
            TypeRef::Handle { .. } => f.write_str("ModuleHandleRef")?,
            TypeRef::Named { name } => {
                write!(f, "{}", kotlin(name))?;
                ends_opt = name.ends_with('?');
            }
        }
        if self.1 && !ends_opt {
            f.write_str("?")?;
        }
        Ok(())
    }
}

/// Generates typed Rust bindings and binary-wire validation helpers (zero JSON crossings).
/// Declares the enums and shapes `slice` reaches ([`reachable_types`]) and no other, and
/// refuses two sources of one top-level name.
pub fn generate_rust(schema: &ModuleSchema, slice: &str) -> Result<GeneratedFile, String> {
    rust_bindings(schema, slice, false)
}

fn emit_rust_struct(out: &mut String, name: &str, fields: &[FieldDecl]) {
    writeln!(out, "#[derive(Clone, Debug, PartialEq)]").unwrap();
    writeln!(out, "pub struct {name} {{").unwrap();
    for f in fields {
        writeln!(
            out,
            "    pub {}: {},",
            snake_ident(&f.name),
            RustType(&f.ty, f.optional)
        )
        .unwrap();
    }
    writeln!(out, "}}\n").unwrap();
}

fn rust_bindings(schema: &ModuleSchema, slice: &str, linux: bool) -> Result<GeneratedFile, String> {
    declared_slices(schema, &[slice])?;
    let types = reachable_types(schema, &[slice]);
    let mod_name = format!("{}_{}", snake_slug(&schema.package_id), snake_slug(slice));
    let ops = operations(schema, slice);
    let trait_name = rust_shim(schema, slice);
    check_declarations(schema, &[slice], &types, Language::Rust)?;
    let mut out = String::with_capacity(2048);
    writeln!(
        out,
        "// Generated by exact-module-schema for {} (slice: {slice}).",
        schema.package_id
    )
    .unwrap();
    writeln!(out, "// Do not edit by hand (LLP 1172.008 E3, P15).").unwrap();
    writeln!(out, "#![forbid(unsafe_code)]\n").unwrap();

    for e in &types.enums {
        writeln!(out, "#[derive(Clone, Copy, Debug, PartialEq, Eq)]").unwrap();
        writeln!(out, "pub enum {} {{", rust(&e.name)).unwrap();
        for m in &e.members {
            writeln!(out, "    {},", rust_case(m)).unwrap();
        }
        writeln!(out, "}}\n").unwrap();
    }

    for s in &types.shapes {
        emit_rust_struct(&mut out, &rust(&s.name), &s.fields);
    }

    for op in &ops {
        let args = rust_args(&op.name);
        emit_rust_struct(&mut out, &args, &op.args);
        writeln!(out, "impl {args} {{").unwrap();
        writeln!(out, "    pub fn validate(&self) -> Result<(), String> {{").unwrap();
        for f in &op.args {
            emit_rust_validation(&mut out, f);
        }
        writeln!(out, "        Ok(())").unwrap();
        writeln!(out, "    }}").unwrap();
        writeln!(out, "}}\n").unwrap();
    }

    if linux {
        return Ok(GeneratedFile {
            relative_path: "api.rs".into(),
            content: out,
        });
    }
    writeln!(out, "pub trait {trait_name}: Send + Sync {{").unwrap();
    for op in &ops {
        writeln!(
            out,
            "    fn {}(&self, args: &{}) -> Result<{}, String>;",
            snake_ident(&op.name),
            rust_args(&op.name),
            RustType(&op.result, false)
        )
        .unwrap();
    }
    writeln!(out, "    fn destroy(&self, session_id: u64);").unwrap();
    writeln!(out, "}}").unwrap();

    Ok(GeneratedFile {
        relative_path: format!("generated/rust/{mod_name}.rs"),
        content: out,
    })
}

mod linux;

/// Emit the worker and GTK bindings of a Linux package (LLP 1231.000 D29).
pub fn generate_linux(schema: &ModuleSchema) -> Result<String, String> {
    let id = &schema.package_id;
    if !schema.streams.is_empty() || !schema.published_values.is_empty() {
        return Err(format!("Linux has no streams or published values for {id}"));
    }
    if schema.operations.is_empty() && schema.views.is_empty() {
        return Err(format!("{id} needs an operation or view on Linux"));
    }
    let mut out = rust_bindings(schema, "core", true)?.content;
    out.push_str("pub use exact_linux::providers::Context;\n");
    out.push_str("use exact_linux::providers::{Fields, Json, Service};\n");
    linux::results(schema, &mut out)?;
    linux::emit(schema, &mut out)?;
    linux::operations(schema, &mut out)?;
    Ok(out)
}

fn emit_rust_validation(out: &mut String, f: &FieldDecl) {
    let name = snake_case(&f.name);
    let (field, key) = rust_field(&f.name, &name);
    match &f.ty {
        TypeRef::Int { min, max } => {
            if let Some(lo) = min {
                if f.optional {
                    writeln!(out, "        if let Some(v) = self.{field} {{ if v < {lo} {{ return Err(\"{key}: below minimum {lo}\".into()); }} }}").unwrap();
                } else {
                    writeln!(out, "        if self.{field} < {lo} {{ return Err(\"{key}: below minimum {lo}\".into()); }}").unwrap();
                }
            }
            if let Some(hi) = max {
                if f.optional {
                    writeln!(out, "        if let Some(v) = self.{field} {{ if v > {hi} {{ return Err(\"{key}: above maximum {hi}\".into()); }} }}").unwrap();
                } else {
                    writeln!(out, "        if self.{field} > {hi} {{ return Err(\"{key}: above maximum {hi}\".into()); }}").unwrap();
                }
            }
        }
        TypeRef::Float { min, max } => {
            let value = if f.optional {
                write!(out, "        if let Some(v) = self.{field} {{ ").unwrap();
                format_args!("v")
            } else {
                out.push_str("        ");
                format_args!("self.{field}")
            };
            write!(
                out,
                "if !{value}.is_finite() {{ return Err(\"{key}: must be finite\".into()); }}"
            )
            .unwrap();
            if let Some(lo) = min {
                write!(
                    out,
                    " if {value} < {lo:?} {{ return Err(\"{key}: below minimum {lo}\".into()); }}"
                )
                .unwrap();
            }
            if let Some(hi) = max {
                write!(
                    out,
                    " if {value} > {hi:?} {{ return Err(\"{key}: above maximum {hi}\".into()); }}"
                )
                .unwrap();
            }
            out.push_str(if f.optional { " }\n" } else { "\n" });
        }
        _ => {}
    }
}

struct RustType<'a>(&'a TypeRef, bool);

impl fmt::Display for RustType<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let already_opt = match self.0 {
            TypeRef::Option { .. } => true,
            TypeRef::Named { name } => name.starts_with("Option<"),
            _ => false,
        };
        let wrap = self.1 && !already_opt;
        if wrap {
            f.write_str("Option<")?;
        }
        match self.0 {
            TypeRef::Unit => f.write_str("()")?,
            TypeRef::Bool => f.write_str("bool")?,
            TypeRef::Int { .. } => f.write_str("i64")?,
            TypeRef::Float { .. } => f.write_str("f64")?,
            TypeRef::Id { .. } | TypeRef::String { .. } => f.write_str("String")?,
            TypeRef::Bytes { .. } => f.write_str("Vec<u8>")?,
            TypeRef::Option { inner } => write!(f, "Option<{}>", RustType(inner, false))?,
            TypeRef::List { item, .. } => write!(f, "Vec<{}>", RustType(item, false))?,
            TypeRef::Handle { .. } => f.write_str("u64")?,
            TypeRef::Named { name } => write!(f, "{}", rust(name))?,
        }
        if wrap {
            f.write_str(">")?;
        }
        Ok(())
    }
}

/// Generates TypeScript `.d.ts` definitions from the schema (LLP 1172.008 E3).
pub fn generate_typescript_dts(schema: &ModuleSchema) -> GeneratedFile {
    let mut out = String::with_capacity(1024);
    writeln!(
        out,
        "// Generated by exact-module-schema for {}.",
        schema.package_id
    )
    .unwrap();
    writeln!(out, "declare module {:?} {{", schema.package_id).unwrap();
    let mut aliases = BTreeSet::new();
    let mut declaration = |out: &mut String, kind: &str, name: &str, at| {
        let ident = ts(name, at);
        if ident != name {
            aliases.insert(name.to_owned());
            write!(out, "  {kind} {ident}").unwrap();
        } else {
            write!(out, "  export {kind} {name}").unwrap();
        }
    };
    for e in &schema.enums {
        declaration(&mut out, "type", &e.name, TypeKeyword);
        out.push_str(" = ");
        for (i, m) in e.members.iter().enumerate() {
            if i > 0 {
                out.push_str(" | ");
            }
            write!(out, "{m:?}").unwrap();
        }
        out.push_str(";\n");
    }
    for s in &schema.shapes {
        declaration(&mut out, "interface", &s.name, TypeKeyword);
        out.push_str(" {\n");
        for f in &s.fields {
            let opt = if f.optional { "?" } else { "" };
            writeln!(out, "    {}{opt}: {};", f.name, TsType(&f.ty)).unwrap();
        }
        writeln!(out, "  }}").unwrap();
    }
    for op in &schema.operations {
        declaration(&mut out, "function", &op.name, Operation);
        out.push('(');
        for (i, f) in op.args.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            let opt = if f.optional { "?" } else { "" };
            write!(out, "{}{opt}: {}", ts(&f.name, Argument), TsType(&f.ty)).unwrap();
        }
        writeln!(out, "): Promise<{}>;", TsType(&op.result)).unwrap();
    }
    for name in aliases {
        writeln!(out, "  export {{ {} as {name} }};", ts(&name, TypeKeyword)).unwrap();
    }
    writeln!(out, "}}").unwrap();
    GeneratedFile {
        relative_path: format!("generated/ts/{}.d.ts", snake_slug(&schema.package_id)),
        content: out,
    }
}

/// Generates a JS unit-test mock harness for direct `app.ts` unit testing (LLP 1172.008 E13).
pub fn generate_js_mock_harness(schema: &ModuleSchema) -> GeneratedFile {
    let mut out = String::with_capacity(512 + schema.operations.len() * 140);
    writeln!(
        out,
        "// Generated unit-test mock harness for {} (LLP 1172.008 E13).",
        schema.package_id
    )
    .unwrap();
    writeln!(out, "export function createMock(overrides = {{}}) {{").unwrap();
    writeln!(out, "  const calls = [];").unwrap();
    writeln!(out, "  return {{").unwrap();
    writeln!(out, "    calls,").unwrap();
    for op in &schema.operations {
        writeln!(
            out,
            "    async {}(...args) {{ calls.push({{ op: {:?}, args }}); if (overrides.{}) return overrides.{}(...args); throw new Error(\"unmocked operation: {}::{}\"); }},",
            op.name, op.name, op.name, op.name, schema.package_id, op.name
        )
        .unwrap();
    }
    writeln!(out, "  }};").unwrap();
    writeln!(out, "}}").unwrap();
    GeneratedFile {
        relative_path: format!("generated/ts/{}.mock.mjs", snake_slug(&schema.package_id)),
        content: out,
    }
}

/// Generates `exact vocab` entries and Markdown reference docs from the schema (LLP 1172.008 E3).
pub fn generate_vocab_and_docs(schema: &ModuleSchema) -> (Vec<VocabEntry>, String) {
    let mut entries =
        Vec::with_capacity(schema.operations.len() + schema.streams.len() + schema.views.len());
    let mut md = String::with_capacity(256 + schema.doc.len() + entries.capacity() * 64);
    writeln!(md, "# {}\n", schema.package_id).unwrap();
    if !schema.doc.is_empty() {
        md.push_str(&schema.doc);
        md.push_str("\n\n");
    }
    md.push_str("## Operations\n\n");
    for op in &schema.operations {
        entries.push(VocabEntry {
            package_id: schema.package_id.clone(),
            kind: "operation".into(),
            name: op.name.clone(),
            slice: op.slice.clone(),
            doc: op.doc.clone(),
        });
        writeln!(md, "- `{}` (slice `{}`): {}", op.name, op.slice, op.doc).unwrap();
    }
    if !schema.streams.is_empty() {
        md.push_str("\n## Streams\n\n");
        for st in &schema.streams {
            entries.push(VocabEntry {
                package_id: schema.package_id.clone(),
                kind: "stream".into(),
                name: st.name.clone(),
                slice: st.slice.clone(),
                doc: st.doc.clone(),
            });
            writeln!(md, "- `{}` (slice `{}`): {}", st.name, st.slice, st.doc).unwrap();
        }
    }
    if !schema.views.is_empty() {
        md.push_str("\n## Views\n\n");
        for v in &schema.views {
            entries.push(VocabEntry {
                package_id: schema.package_id.clone(),
                kind: "view".into(),
                name: v.name.clone(),
                slice: v.slice.clone(),
                doc: v.doc.clone(),
            });
            writeln!(md, "- `<{}>` (slice `{}`): {}", v.name, v.slice, v.doc).unwrap();
        }
    }
    (entries, md)
}

/// Generates `buildServer.json` BSP metadata for SourceKit-LSP editor resolution (LLP 1172.008 E8).
pub fn generate_build_server_json(
    app_name: &str,
    module_alias: &str,
    swift_module_paths: &[String],
) -> String {
    let doc = serde_json::json!({
        "name": "exact-build-server",
        "version": "1",
        "bspVersion": "2.0",
        "languages": ["swift"],
        "argv": ["exact", "bsp", "--app", app_name, "--module-alias", module_alias],
        "modulePaths": swift_module_paths,
    });
    serde_json::to_string_pretty(&doc).unwrap()
}

struct TsType<'a>(&'a TypeRef);

impl fmt::Display for TsType<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            TypeRef::Unit => f.write_str("void"),
            TypeRef::Bool => f.write_str("boolean"),
            TypeRef::Int { .. } | TypeRef::Float { .. } => f.write_str("number"),
            TypeRef::Id { .. } | TypeRef::String { .. } => f.write_str("string"),
            TypeRef::Bytes { .. } => f.write_str("Uint8Array"),
            TypeRef::Option { inner } => write!(f, "{} | null", TsType(inner)),
            TypeRef::List { item, .. } => write!(f, "Array<{}>", TsType(item)),
            TypeRef::Handle { handle_kind, .. } => write!(f, "ExactHandle<{handle_kind:?}>"),
            TypeRef::Named { name } => f.write_str(&ts(name, TypeKeyword)),
        }
    }
}

fn rust_type(ty: &TypeRef, optional: bool) -> String {
    format!("{}", RustType(ty, optional))
}
