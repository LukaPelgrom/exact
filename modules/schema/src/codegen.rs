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

/// The enums and shapes a set of slices reaches, each in schema declaration order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReachableTypes<'a> {
    pub enums: Vec<&'a EnumDecl>,
    pub shapes: Vec<&'a ShapeDecl>,
}

impl ReachableTypes<'_> {
    pub fn is_empty(&self) -> bool {
        self.enums.is_empty() && self.shapes.is_empty()
    }
}

/// The enums and shapes `slices` reach: each type named by their operations (arguments,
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
        pending.extend(v.props.iter().map(|f| &f.ty));
        for c in &v.commands {
            pending.extend(c.args.iter().map(|f| &f.ty));
        }
        pending.extend(v.events.iter().map(|e| &e.payload));
    }
    let shapes: BTreeMap<&str, &ShapeDecl> = if schema.shapes.is_empty() {
        BTreeMap::new()
    } else {
        schema.shapes.iter().map(|s| (s.name.as_str(), s)).collect()
    };
    let mut reached: BTreeSet<&str> = BTreeSet::new();
    while let Some(ty) = pending.pop() {
        match ty {
            TypeRef::Named { name } => {
                if reached.insert(name) {
                    if let Some(shape) = shapes.get(name.as_str()) {
                        pending.extend(shape.fields.iter().map(|f| &f.ty));
                    }
                }
            }
            TypeRef::Option { inner } => pending.push(inner),
            TypeRef::List { item, .. } => pending.push(item),
            _ => {}
        }
    }
    ReachableTypes {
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

fn args_name(type_prefix: &str, op: &OperationDecl) -> String {
    format!("{type_prefix}_{}Args", pascal_ident(&op.name))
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
    Enum(&'a str),
    Shape(&'a str),
    OpArgs(&'a str, &'a str),
    OpCallback(&'a str, &'a str, &'a str),
    SliceInterface(&'a str),
    SliceTrait(&'a str),
    SharedTypesFile,
    SliceFile(&'a str),
}

impl fmt::Display for DeclSource<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Enum(name) => write!(f, "enum `{name}`"),
            Self::Shape(name) => write!(f, "shape `{name}`"),
            Self::OpArgs(slice, op) => write!(f, "slice `{slice}` operation `{op}` arguments"),
            Self::OpCallback(slice, op, cb) => {
                write!(f, "slice `{slice}` operation `{op}` callback `{cb}`")
            }
            Self::SliceInterface(slice) => write!(f, "slice `{slice}` interface"),
            Self::SliceTrait(slice) => write!(f, "slice `{slice}` trait"),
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

fn check_native_declarations<'a>(
    schema: &'a ModuleSchema,
    slices: &[&'a str],
    types: &ReachableTypes<'a>,
) -> Result<(), String> {
    let type_prefix = pascal_slug(&schema.package_id);
    let mut first: HashMap<Cow<'a, str>, DeclSource<'a>> =
        HashMap::with_capacity(types.enums.len() + types.shapes.len() + slices.len() * 4);
    let mut clashes = Vec::new();
    let mut record = |name: Cow<'a, str>, source: DeclSource<'a>| {
        if let Some(&earlier) = first.get(&name) {
            clashes.push(format!(
                "{earlier} and {source} both generate the declaration `{name}`"
            ));
        } else {
            first.insert(name, source);
        }
    };
    for e in &types.enums {
        record(Cow::Borrowed(e.name.as_str()), DeclSource::Enum(&e.name));
    }
    for s in &types.shapes {
        record(Cow::Borrowed(s.name.as_str()), DeclSource::Shape(&s.name));
    }
    for &slice in slices {
        for op in schema.operations.iter().filter(|o| o.slice == slice) {
            record(
                Cow::Owned(args_name(&type_prefix, op)),
                DeclSource::OpArgs(slice, &op.name),
            );
            for cb in &op.callbacks {
                record(
                    Cow::Owned(callback_name(&type_prefix, op, &cb.name)),
                    DeclSource::OpCallback(slice, &op.name, &cb.name),
                );
            }
        }
        record(
            Cow::Owned(interface_name(&type_prefix, slice)),
            DeclSource::SliceInterface(slice),
        );
    }
    if clashes.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{}: {}; rename one of each pair",
        schema.package_id,
        clashes.join("; ")
    ))
}

fn types_label(slices: &[&str]) -> String {
    format!("types of slices: {}", slices.join(", "))
}

/// One target language's file layout and emitters, shared by its single-slice and package
/// generators.
struct Native<'a> {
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
    check_native_declarations(schema, &[slice], &types)?;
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
    check_native_declarations(schema, slices, &types)?;
    let mut files: Vec<(GeneratedFile, DeclSource<'_>)> = Vec::with_capacity(slices.len() + 1);
    if !types.is_empty() {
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
    for e in &types.enums {
        emit_swift_enum(out, e);
    }
    for s in &types.shapes {
        emit_swift_shape(out, s);
    }
}

/// The argument structs, callback handles and protocol of `slice`.
fn emit_swift_slice(out: &mut String, schema: &ModuleSchema, slice: &str) {
    let type_prefix = PascalSlug(&schema.package_id);
    let ops = operations(schema, slice);
    for op in &ops {
        let op_pascal = PascalIdent(&op.name);
        writeln!(
            out,
            "public struct {type_prefix}_{op_pascal}Args: Sendable, Equatable {{"
        )
        .unwrap();
        for f in &op.args {
            writeln!(
                out,
                "    public let {}: {}",
                f.name,
                SwiftType(&f.ty, f.optional)
            )
            .unwrap();
        }
        write!(out, "    public init(").unwrap();
        for (i, f) in op.args.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            write!(out, "{}: {}", f.name, SwiftType(&f.ty, f.optional)).unwrap();
        }
        writeln!(out, ") {{").unwrap();
        for f in &op.args {
            writeln!(out, "        self.{} = {}", f.name, f.name).unwrap();
        }
        writeln!(out, "    }}").unwrap();
        writeln!(out, "    public func validate() throws {{").unwrap();
        for f in &op.args {
            emit_swift_validation(out, &f.name, &f.ty, f.optional);
        }
        writeln!(out, "    }}").unwrap();
        writeln!(out, "}}\n").unwrap();

        for cb in &op.callbacks {
            writeln!(
                out,
                "public struct {type_prefix}_{op_pascal}_{}Callback: Sendable {{",
                PascalIdent(&cb.name)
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
        "public protocol {type_prefix}{}Slice: ExactModuleSlice, Sendable {{",
        PascalSlug(slice)
    )
    .unwrap();
    for op in &ops {
        if op.affinity == ExecutionAffinity::Main {
            writeln!(out, "    @MainActor").unwrap();
        }
        writeln!(
            out,
            "    func {}(context: CallContext, args: {type_prefix}_{}Args) async throws -> {}",
            op.name,
            PascalIdent(&op.name),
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
        e.name
    )
    .unwrap();
    for m in &e.members {
        writeln!(out, "    case {} = {:?}", SwiftCaseIdent(m), m).unwrap();
    }
    writeln!(out, "}}\n").unwrap();
}

fn emit_swift_shape(out: &mut String, s: &ShapeDecl) {
    writeln!(out, "public struct {}: Sendable, Equatable {{", s.name).unwrap();
    for f in &s.fields {
        writeln!(
            out,
            "    public let {}: {}",
            f.name,
            SwiftType(&f.ty, f.optional)
        )
        .unwrap();
    }
    write!(out, "    public init(").unwrap();
    for (i, f) in s.fields.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        write!(out, "{}: {}", f.name, SwiftType(&f.ty, f.optional)).unwrap();
    }
    writeln!(out, ") {{").unwrap();
    for f in &s.fields {
        writeln!(out, "        self.{} = {}", f.name, f.name).unwrap();
    }
    writeln!(out, "    }}").unwrap();
    writeln!(out, "}}\n").unwrap();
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
    let val = if optional { "v" } else { name };
    if optional {
        writeln!(out, "        if let v = {name} {{").unwrap();
    }
    match ty {
        TypeRef::Int { min, max } => {
            if let Some(lo) = min {
                writeln!(
                    out,
                    "{indent}if {val} < {lo} {{ throw ModuleCallError.invalidArgument(field: {:?}, detail: \"below minimum {lo}\") }}",
                    name
                )
                .unwrap();
            }
            if let Some(hi) = max {
                writeln!(
                    out,
                    "{indent}if {val} > {hi} {{ throw ModuleCallError.invalidArgument(field: {:?}, detail: \"above maximum {hi}\") }}",
                    name
                )
                .unwrap();
            }
        }
        TypeRef::Float { min, max } => {
            writeln!(
                out,
                "{indent}if !{val}.isFinite {{ throw ModuleCallError.invalidArgument(field: {:?}, detail: \"must be finite\") }}",
                name
            )
            .unwrap();
            if let Some(lo) = min {
                writeln!(
                    out,
                    "{indent}if {val} < {lo} {{ throw ModuleCallError.invalidArgument(field: {:?}, detail: \"below minimum {lo}\") }}",
                    name
                )
                .unwrap();
            }
            if let Some(hi) = max {
                writeln!(
                    out,
                    "{indent}if {val} > {hi} {{ throw ModuleCallError.invalidArgument(field: {:?}, detail: \"above maximum {hi}\") }}",
                    name
                )
                .unwrap();
            }
        }
        TypeRef::String {
            max_bytes: Some(max),
        } => {
            writeln!(
                out,
                "{indent}if {val}.utf8.count > {max} {{ throw ModuleCallError.invalidArgument(field: {:?}, detail: \"exceeds {max} bytes\") }}",
                name
            )
            .unwrap();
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
            TypeRef::String { .. } => f.write_str("String")?,
            TypeRef::Bytes { .. } => f.write_str("[UInt8]")?,
            TypeRef::Option { inner } => {
                write!(f, "{}?", SwiftType(inner, false))?;
                ends_opt = true;
            }
            TypeRef::List { item, .. } => write!(f, "[{}]", SwiftType(item, false))?,
            TypeRef::Handle { .. } => f.write_str("ModuleHandleRef")?,
            TypeRef::Named { name } => {
                f.write_str(name)?;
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
        SnakeSlug(&schema.package_id)
    )
    .unwrap();
    writeln!(out, "import exact.runtime.CallContext").unwrap();
    writeln!(out, "import exact.runtime.CallbackAuthority").unwrap();
    writeln!(out, "import exact.runtime.ModuleHandleRef\n").unwrap();
    out
}

fn emit_kotlin_types(out: &mut String, types: &ReachableTypes) {
    for e in &types.enums {
        writeln!(out, "enum class {}(val wire: String) {{", e.name).unwrap();
        for (i, m) in e.members.iter().enumerate() {
            let sep = if i + 1 == e.members.len() { ";" } else { "," };
            writeln!(out, "    {}({:?}){sep}", UpperSnake(m), m).unwrap();
        }
        writeln!(out, "}}\n").unwrap();
    }
    for s in &types.shapes {
        writeln!(out, "data class {}(", s.name).unwrap();
        for (i, f) in s.fields.iter().enumerate() {
            let comma = if i + 1 == s.fields.len() { "" } else { "," };
            writeln!(
                out,
                "    val {}: {}{comma}",
                f.name,
                KotlinType(&f.ty, f.optional)
            )
            .unwrap();
        }
        writeln!(out, ")\n").unwrap();
    }
}

/// The argument classes, callback handles and interface of `slice`.
fn emit_kotlin_slice(out: &mut String, schema: &ModuleSchema, slice: &str) {
    let type_prefix = PascalSlug(&schema.package_id);
    let ops = operations(schema, slice);
    for op in &ops {
        let op_pascal = PascalIdent(&op.name);
        if op.args.is_empty() {
            writeln!(out, "object {type_prefix}_{op_pascal}Args {{").unwrap();
            writeln!(out, "    fun validate() {{}}").unwrap();
            writeln!(out, "}}\n").unwrap();
        } else {
            writeln!(out, "data class {type_prefix}_{op_pascal}Args(").unwrap();
            for (i, f) in op.args.iter().enumerate() {
                let comma = if i + 1 == op.args.len() { "" } else { "," };
                writeln!(
                    out,
                    "    val {}: {}{comma}",
                    f.name,
                    KotlinType(&f.ty, f.optional)
                )
                .unwrap();
            }
            writeln!(out, ") {{").unwrap();
            writeln!(out, "    fun validate() {{").unwrap();
            for f in &op.args {
                if let TypeRef::Int { min, max } = &f.ty {
                    if let Some(lo) = min {
                        if f.optional {
                            writeln!(
                                out,
                                "        {}?.let {{ require(it >= {lo}L) {{ \"{}: below minimum {lo}\" }} }}",
                                f.name, f.name
                            )
                            .unwrap();
                        } else {
                            writeln!(
                                out,
                                "        require({} >= {lo}L) {{ \"{}: below minimum {lo}\" }}",
                                f.name, f.name
                            )
                            .unwrap();
                        }
                    }
                    if let Some(hi) = max {
                        if f.optional {
                            writeln!(
                                out,
                                "        {}?.let {{ require(it <= {hi}L) {{ \"{}: above maximum {hi}\" }} }}",
                                f.name, f.name
                            )
                            .unwrap();
                        } else {
                            writeln!(
                                out,
                                "        require({} <= {hi}L) {{ \"{}: above maximum {hi}\" }}",
                                f.name, f.name
                            )
                            .unwrap();
                        }
                    }
                }
            }
            writeln!(out, "    }}").unwrap();
            writeln!(out, "}}\n").unwrap();
        }
        for cb in &op.callbacks {
            writeln!(
                out,
                "data class {type_prefix}_{op_pascal}_{}Callback(",
                PascalIdent(&cb.name)
            )
            .unwrap();
            writeln!(out, "    val authority: CallbackAuthority,").unwrap();
            writeln!(out, ") {{").unwrap();
            writeln!(out, "    val budgetMs: Long").unwrap();
            writeln!(out, "        get() = {}L", cb.budget_ms).unwrap();
            writeln!(out, "}}\n").unwrap();
        }
    }

    writeln!(out, "interface {type_prefix}{}Slice {{", PascalSlug(slice)).unwrap();
    for op in &ops {
        writeln!(
            out,
            "    suspend fun {}(context: CallContext, args: {type_prefix}_{}Args): {}",
            op.name,
            PascalIdent(&op.name),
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
            TypeRef::String { .. } => f.write_str("String")?,
            TypeRef::Bytes { .. } => f.write_str("ByteArray")?,
            TypeRef::Option { inner } => {
                write!(f, "{}?", KotlinType(inner, false))?;
                ends_opt = true;
            }
            TypeRef::List { item, .. } => write!(f, "List<{}>", KotlinType(item, false))?,
            TypeRef::Handle { .. } => f.write_str("ModuleHandleRef")?,
            TypeRef::Named { name } => {
                f.write_str(name)?;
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

fn rust_bindings(schema: &ModuleSchema, slice: &str, linux: bool) -> Result<GeneratedFile, String> {
    declared_slices(schema, &[slice])?;
    let types = reachable_types(schema, &[slice]);
    let mod_name = format!("{}_{}", SnakeSlug(&schema.package_id), SnakeSlug(slice));
    let ops = operations(schema, slice);
    let trait_name = format!("{}Shim", PascalSlug(&mod_name));
    check_distinct(
        &schema.package_id,
        "the declaration",
        types
            .enums
            .iter()
            .map(|e| (Cow::Borrowed(e.name.as_str()), DeclSource::Enum(&e.name)))
            .chain(
                types
                    .shapes
                    .iter()
                    .map(|s| (Cow::Borrowed(s.name.as_str()), DeclSource::Shape(&s.name))),
            )
            .chain(ops.iter().map(|op| {
                (
                    Cow::Owned(format!("{}Args", PascalIdent(&op.name))),
                    DeclSource::OpArgs(slice, &op.name),
                )
            }))
            .chain(std::iter::once((
                Cow::Borrowed(trait_name.as_str()),
                DeclSource::SliceTrait(slice),
            ))),
    )?;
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
        writeln!(out, "pub enum {} {{", e.name).unwrap();
        for m in &e.members {
            writeln!(out, "    {},", PascalSlug(m)).unwrap();
        }
        writeln!(out, "}}\n").unwrap();
    }

    for s in &types.shapes {
        writeln!(out, "#[derive(Clone, Debug, PartialEq)]").unwrap();
        writeln!(out, "pub struct {} {{", s.name).unwrap();
        for f in &s.fields {
            writeln!(
                out,
                "    pub {}: {},",
                SnakeIdent(&f.name),
                RustType(&f.ty, f.optional)
            )
            .unwrap();
        }
        writeln!(out, "}}\n").unwrap();
    }

    for op in &ops {
        let op_pascal = PascalIdent(&op.name);
        writeln!(out, "#[derive(Clone, Debug, PartialEq)]").unwrap();
        writeln!(out, "pub struct {op_pascal}Args {{").unwrap();
        for f in &op.args {
            writeln!(
                out,
                "    pub {}: {},",
                SnakeIdent(&f.name),
                RustType(&f.ty, f.optional)
            )
            .unwrap();
        }
        writeln!(out, "}}\n").unwrap();
        writeln!(out, "impl {op_pascal}Args {{").unwrap();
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
            "    fn {}(&self, args: &{}Args) -> Result<{}, String>;",
            SnakeIdent(&op.name),
            PascalIdent(&op.name),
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
    let field = SnakeIdent(&f.name);
    match &f.ty {
        TypeRef::Int { min, max } => {
            if let Some(lo) = min {
                if f.optional {
                    writeln!(out, "        if let Some(v) = self.{field} {{ if v < {lo} {{ return Err(\"{field}: below minimum {lo}\".into()); }} }}").unwrap();
                } else {
                    writeln!(out, "        if self.{field} < {lo} {{ return Err(\"{field}: below minimum {lo}\".into()); }}").unwrap();
                }
            }
            if let Some(hi) = max {
                if f.optional {
                    writeln!(out, "        if let Some(v) = self.{field} {{ if v > {hi} {{ return Err(\"{field}: above maximum {hi}\".into()); }} }}").unwrap();
                } else {
                    writeln!(out, "        if self.{field} > {hi} {{ return Err(\"{field}: above maximum {hi}\".into()); }}").unwrap();
                }
            }
        }
        TypeRef::Float { min, max } => {
            if f.optional {
                write!(out, "        if let Some(v) = self.{field} {{ ").unwrap();
                write!(
                    out,
                    "if !v.is_finite() {{ return Err(\"{field}: must be finite\".into()); }}"
                )
                .unwrap();
                if let Some(lo) = min {
                    write!(
                        out,
                        " if v < {lo:?} {{ return Err(\"{field}: below minimum {lo}\".into()); }}"
                    )
                    .unwrap();
                }
                if let Some(hi) = max {
                    write!(
                        out,
                        " if v > {hi:?} {{ return Err(\"{field}: above maximum {hi}\".into()); }}"
                    )
                    .unwrap();
                }
                writeln!(out, " }}").unwrap();
            } else {
                write!(
                    out,
                    "        if !self.{field}.is_finite() {{ return Err(\"{field}: must be finite\".into()); }}"
                )
                .unwrap();
                if let Some(lo) = min {
                    write!(
                        out,
                        " if self.{field} < {lo:?} {{ return Err(\"{field}: below minimum {lo}\".into()); }}"
                    )
                    .unwrap();
                }
                if let Some(hi) = max {
                    write!(
                        out,
                        " if self.{field} > {hi:?} {{ return Err(\"{field}: above maximum {hi}\".into()); }}"
                    )
                    .unwrap();
                }
                out.push('\n');
            }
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
            TypeRef::String { .. } => f.write_str("String")?,
            TypeRef::Bytes { .. } => f.write_str("Vec<u8>")?,
            TypeRef::Option { inner } => write!(f, "Option<{}>", RustType(inner, false))?,
            TypeRef::List { item, .. } => write!(f, "Vec<{}>", RustType(item, false))?,
            TypeRef::Handle { .. } => f.write_str("u64")?,
            TypeRef::Named { name } => f.write_str(name)?,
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
    for e in &schema.enums {
        write!(out, "  export type {} = ", e.name).unwrap();
        for (i, m) in e.members.iter().enumerate() {
            if i > 0 {
                out.push_str(" | ");
            }
            write!(out, "{m:?}").unwrap();
        }
        out.push_str(";\n");
    }
    for s in &schema.shapes {
        writeln!(out, "  export interface {} {{", s.name).unwrap();
        for f in &s.fields {
            let opt = if f.optional { "?" } else { "" };
            writeln!(out, "    {}{opt}: {};", f.name, TsType(&f.ty)).unwrap();
        }
        writeln!(out, "  }}").unwrap();
    }
    for op in &schema.operations {
        write!(out, "  export function {}(", op.name).unwrap();
        for (i, f) in op.args.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            let opt = if f.optional { "?" } else { "" };
            write!(out, "{}{opt}: {}", f.name, TsType(&f.ty)).unwrap();
        }
        writeln!(out, "): Promise<{}>;", TsType(&op.result)).unwrap();
    }
    writeln!(out, "}}").unwrap();
    GeneratedFile {
        relative_path: format!("generated/ts/{}.d.ts", SnakeSlug(&schema.package_id)),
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
        relative_path: format!("generated/ts/{}.mock.mjs", SnakeSlug(&schema.package_id)),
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
            TypeRef::String { .. } => f.write_str("string"),
            TypeRef::Bytes { .. } => f.write_str("Uint8Array"),
            TypeRef::Option { inner } => write!(f, "{} | null", TsType(inner)),
            TypeRef::List { item, .. } => write!(f, "Array<{}>", TsType(item)),
            TypeRef::Handle { handle_kind, .. } => write!(f, "ExactHandle<{handle_kind:?}>"),
            TypeRef::Named { name } => f.write_str(name),
        }
    }
}

#[derive(Clone, Copy)]
struct PascalSlug<'a>(&'a str);

impl fmt::Display for PascalSlug<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for part in self
            .0
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|part| !part.is_empty())
        {
            write!(f, "{}", PascalIdent(part))?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct PascalIdent<'a>(&'a str);

impl fmt::Display for PascalIdent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut chars = self.0.chars();
        if let Some(first) = chars.next() {
            f.write_char(first.to_ascii_uppercase())?;
            f.write_str(chars.as_str())?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct SnakeSlug<'a>(&'a str);

impl fmt::Display for SnakeSlug<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for part in self
            .0
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|part| !part.is_empty())
        {
            if !first {
                f.write_char('_')?;
            }
            first = false;
            for ch in part.chars() {
                f.write_char(ch.to_ascii_lowercase())?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct SnakeIdent<'a>(&'a str);

impl fmt::Display for SnakeIdent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, ch) in self.0.chars().enumerate() {
            if ch.is_ascii_uppercase() {
                if i > 0 {
                    f.write_char('_')?;
                }
                f.write_char(ch.to_ascii_lowercase())?;
            } else {
                f.write_char(ch)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct SwiftCaseIdent<'a>(&'a str);

impl fmt::Display for SwiftCaseIdent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut cap_next = false;
        for ch in self.0.chars() {
            if ch == '-' || ch == '_' {
                cap_next = true;
            } else if cap_next {
                f.write_char(ch.to_ascii_uppercase())?;
                cap_next = false;
            } else {
                f.write_char(ch)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct UpperSnake<'a>(&'a str);

impl fmt::Display for UpperSnake<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for ch in self.0.chars() {
            if ch == '-' {
                f.write_char('_')?;
            } else {
                f.write_char(ch.to_ascii_uppercase())?;
            }
        }
        Ok(())
    }
}

pub fn pascal_slug(s: &str) -> String {
    format!("{}", PascalSlug(s))
}

fn pascal_ident(s: &str) -> String {
    format!("{}", PascalIdent(s))
}

fn snake_slug(s: &str) -> String {
    format!("{}", SnakeSlug(s))
}

fn snake_ident(s: &str) -> String {
    format!("{}", SnakeIdent(s))
}

fn rust_type(ty: &TypeRef, optional: bool) -> String {
    format!("{}", RustType(ty, optional))
}
