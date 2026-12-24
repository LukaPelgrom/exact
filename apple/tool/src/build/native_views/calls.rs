//! Typed trampolines live in the provider target with its internal provider class.
use exact_module_schema::{codegen, FieldDecl, ModuleSchema, StreamContract, TypeRef};
use std::fmt::Write;

pub const WORKER: &str = "\
bool exact_mac_calls_transfer(void *, void *);\n\
void *exact_ibex_local_bridge_create(void);\n\
void exact_ibex_local_bridge_complete(void *, uint64_t, bool, const uint8_t *, size_t);\n\
void exact_ibex_local_bridge_cancel(void *);\n\
void exact_ibex_local_bridge_free(void *);\n\
bool exact_ibex_carrier_call_local(void *, void *, const uint8_t *, size_t, const uint8_t *, size_t, void *, void (*)(void *, uint64_t, const uint8_t *, size_t, const uint8_t *, size_t), const uint8_t **, size_t *);\n";

pub const HEADER: &str = "\
void exact_app_modules_take(void *, void *, bool, void (*)(void *, uint64_t, uint64_t, uint64_t, uint64_t, bool, uint32_t, uint32_t, const uint8_t *, size_t, const uint8_t *, size_t), void (*)(void *, uint64_t));\n\
bool exact_app_modules_live(void *, uint64_t);\n\
bool exact_app_modules_publish(void *, uint64_t, const uint8_t *, size_t);\n\
bool exact_app_modules_reply(void *, uint64_t, bool, const uint8_t *, size_t);\n";

fn record(schema: &ModuleSchema, fields: &[FieldDecl], depth: usize) -> Option<String> {
    let layout = fields
        .iter()
        .filter_map(|field| {
            let value = layout(schema, &field.ty, depth)?;
            Some(format!("{:?}: {value}", field.name))
        })
        .collect::<Vec<_>>();
    (!layout.is_empty()).then(|| format!(".record([{}])", layout.join(", ")))
}

fn layout(schema: &ModuleSchema, ty: &TypeRef, depth: usize) -> Option<String> {
    match ty {
        TypeRef::Bytes { .. } => Some(".bytes".into()),
        TypeRef::Option { inner } => layout(schema, inner, depth),
        TypeRef::List { item, .. } => {
            layout(schema, item, depth).map(|child| format!(".list({child})"))
        }
        TypeRef::Named { name } if depth < schema.shapes.len() => {
            let shape = schema.shapes.iter().find(|s| s.name == *name)?;
            record(schema, &shape.fields, depth + 1)
        }
        _ => None,
    }
}

pub(super) fn input(schema: &ModuleSchema, fields: &[FieldDecl]) -> String {
    match record(schema, fields, 0) {
        Some(layout) => format!("ExactByteLayout{layout}.transcode(bytes, toProvider: true)"),
        None => "bytes".into(),
    }
}

// Check the original Int64. The plan represents both int and number as binary64.
// Named records check their own fields in encode(to:).
fn integer_predicate(ty: &TypeRef, optional: bool) -> Option<String> {
    let inner = match ty {
        TypeRef::Option { inner } => inner.as_ref(),
        _ if optional => ty,
        TypeRef::Int { .. } => return Some("$0.magnitude <= 9_007_199_254_740_991".into()),
        TypeRef::List { item, .. } => {
            return integer_predicate(item, false).map(|p| format!("$0.allSatisfy({{ {p} }})"))
        }
        _ => return None,
    };
    integer_predicate(inner, false).map(|p| format!("$0.map({{ {p} }}) ?? true"))
}

pub(super) fn encode(schema: &ModuleSchema, ty: &TypeRef) -> String {
    let value = match integer_predicate(ty, false) {
        Some(predicate) => format!("_ExactUnsafeInteger.checked(result) {{ {predicate} }}"),
        None => "result".into(),
    };
    let json = format!("JSONEncoder().encode({value})");
    match layout(schema, ty, 0) {
        Some(layout) => format!("ExactByteLayout{layout}.transcode({json}, toProvider: false)"),
        None => json,
    }
}

fn codable_record(name: &str, fields: &[FieldDecl], out: &mut String) {
    let name = codegen::swift_type_name(name);
    if !fields.iter().any(|f| {
        f.optional
            || matches!(f.ty, TypeRef::Option { .. })
            || integer_predicate(&f.ty, false).is_some()
    }) {
        writeln!(out, "extension {name}: Codable {{}}").unwrap();
        return;
    }
    // Synthesized Encodable omits nil properties. A record has every key,
    // with null for an empty option. Decodable still supplies CodingKeys.
    writeln!(out, "extension {name}: Codable {{").unwrap();
    out.push_str(
        "  public func encode(to encoder: Swift.Encoder) throws {
    var fields = encoder.container(keyedBy: CodingKeys.self)
",
    );
    for field in fields {
        let key = codegen::swift_member(&field.name);
        let value = match integer_predicate(&field.ty, field.optional) {
            Some(predicate) => format!(
                "_ExactUnsafeInteger.checked(self.{key}, at: encoder.codingPath + [CodingKeys.{key}]) {{ {predicate} }}"
            ),
            None => format!("self.{key}"),
        };
        writeln!(out, "    try fields.encode({value}, forKey: .{key})").unwrap();
    }
    out.push_str("  }\n}\n");
}

pub(super) fn adapter(schema: &ModuleSchema, module: &str, provider_type: &str, out: &mut String) {
    let slices: Vec<_> = schema.slices.iter().map(|s| s.name.as_str()).collect();
    let types = codegen::reachable_types(schema, &slices);
    for shape in types.shapes {
        codable_record(&shape.name, &shape.fields, out);
    }
    for e in types.enums {
        writeln!(
            out,
            "extension {}: Codable {{}}",
            codegen::swift_type_name(&e.name)
        )
        .unwrap();
    }
    return_if!(
        schema.operations.is_empty()
            && schema.published_values.is_empty()
            && schema.streams.is_empty()
    );
    for op in &schema.operations {
        let arg = codegen::args_name(schema, op);
        writeln!(out, "extension {arg}: Decodable {{}}").unwrap();
    }
    writeln!(out,r#"
@MainActor public func {module}Invoke(_ instance: ExactModule, _ name: String, _ context: CallContext, _ bytes: Data, _ publish: @MainActor (Data) -> Bool = {{ _ in false }}) async throws -> Data {{
  guard let provider = instance as? {provider_type} else {{ throw ModuleCallError.declaredRefusal(reason: "wrong provider") }}
  switch name {{"#).unwrap();
    for op in &schema.operations {
        let name = &op.name;
        let method = codegen::swift_member(name);
        let arg = codegen::args_name(schema, op);
        let result = codegen::swift_type(&op.result, false);
        let input = input(schema, &op.args);
        let activation = if op.requires_user_activation {
            r#"    guard context.userActivation && context.foreground else { throw ModuleCallError.declaredRefusal(reason: "Presentation needs a foreground user action") }
"#
        } else {
            ""
        };
        writeln!(
            out,
            r#"  case {name:?}:
{activation}    let args = try JSONDecoder().decode({arg}.self, from: {input})
    try args.validate()
    let call: (CallContext, {arg}) async throws -> {result} = provider.{method}(context:args:)"#
        )
        .unwrap();
        if op.result == TypeRef::Unit {
            out.push_str("    try await call(context, args)\n    return Data(\"null\".utf8)\n");
        } else {
            let output = encode(schema, &op.result);
            writeln!(
                out,
                r#"    let result = try await call(context, args)
    try Swift.Task.checkCancellation()
    return try {output}"#
            )
            .unwrap();
        }
    }
    for stream in &schema.streams {
        let item = codegen::swift_type(&stream.item, false);
        let name = &stream.name;
        let member = codegen::swift_member(name);
        let output = encode(schema, &stream.item);
        if matches!(stream.contract, StreamContract::LatestValue { .. }) {
            writeln!(
                out,
                r#"  case {name:?}:
    let latest = ExactLatestSamples<{item}>(provider.context)
    return try await latest.observe(provider.{member}(context: context), publish) {{ result in
      try {output}
    }}"#
            )
            .unwrap();
            continue;
        }
        writeln!(
            out,
            r#"  case {name:?}:
    let stream: AsyncStream<{item}> = provider.{member}(context: context)
    var last: Data?
    for await result in stream {{
      try Swift.Task.checkCancellation()
      let sample = try {output}
      guard publish(sample) else {{ throw CancellationError() }}
      last = sample
    }}
    guard let last else {{ throw ModuleCallError.declaredRefusal(reason: "empty stream") }}
    return last"#
        )
        .unwrap();
    }
    for value in &schema.published_values {
        let result = codegen::swift_type(&value.ty, false);
        let name = &value.name;
        let member = codegen::swift_member(name);
        let output = encode(schema, &value.ty);
        writeln!(
            out,
            r#"  case {name:?}:
    let result: {result} = provider.{member}
    return try {output}"#
        )
        .unwrap();
    }
    out.push_str("  default: throw ModuleCallError.declaredRefusal(reason: name)\n  }\n}\n");
    if schema
        .streams
        .iter()
        .any(|stream| matches!(stream.contract, StreamContract::LatestValue { .. }))
    {
        out.push_str(include_str!("../../../../native-views/LatestSamples.swift"));
    }
}

pub(super) struct Operation {
    pub(super) key: String,
    pub(super) module: String,
    pub(super) name: String,
    pub(super) grants: String,
}

// This file belongs to the host. Only the session owner may acquire a live instance
// and bind its grants. The registration library never sees AppModuleHost.
pub(super) const HOST: &str = r#"import Foundation
import struct ExactModules.CallContext
@MainActor func invokeAppModule(_ host: AppModuleHost, _ target: String, _ context: CallContext, _ bytes: Data, _ publish: @MainActor (Data) -> Bool = { _ in false }) async throws -> Data {
  try await invokeRegisteredModule({ type, grants in
    guard let provider = host.module(type) else { return nil }
    (host.services as? ExactSDKHost)?.bind(provider.context, context, grants: grants)
    return provider
  }, target, context, bytes, publish)
}
"#;

pub(super) fn registry(entries: &[Operation], commands: &str, separate: bool, out: &mut String) {
    let mut operations = String::new();
    for Operation {
        key,
        module,
        name,
        grants,
    } in entries
    {
        writeln!(operations, "  case {key:?}:").unwrap();
        if separate {
            writeln!(
                operations,
                "    if let provider = resolve({module}Provider(), [{grants}]) {{"
            )
            .unwrap();
        } else {
            writeln!(
                operations,
                r#"    if let provider = host.module({module}Provider()) {{
      (host.services as? ExactSDKHost)?.bind(provider.context, context, grants: [{grants}])"#
            )
            .unwrap();
        }
        writeln!(
            operations,
            r#"      return try await {module}Invoke(provider, {name:?}, context, bytes, publish)
    }}"#
        )
        .unwrap();
    }
    let (imports, access, entry, default) = if separate {
        ("import ExactModules", "@inline(never) public ",
        "invokeRegisteredModule(_ resolve: @MainActor (ExactModule.Type, Set<String>) -> ExactModule?", "")
    } else {
        (
            "import struct ExactModules.CallContext\nimport enum ExactModules.ModuleCallError",
            "",
            "invokeAppModule(_ host: AppModuleHost",
            " = { _ in false }",
        )
    };
    writeln!(out,r#"
import Foundation
{imports}
{access}func appModuleCommand(_ target: String) -> (String, String)? {{
  switch target {{
{commands}
  default: return nil
  }}
}}

@MainActor {access}func {entry}, _ target: String, _ context: CallContext, _ bytes: Data, _ publish: @MainActor (Data) -> Bool{default}) async throws -> Data {{
  switch target {{
{operations}
  default: break
  }}
  throw ModuleCallError.declaredRefusal(reason: target)
}}"#).unwrap();
}

pub const VIEW_ONLY_ACK:&str = "@MainActor func completeModuleCommands(_ view: SessionView, _ accepted: Bool) { AppModuleHost.attached(to: view)?.applied(accepted) }\n";

pub(crate) fn pump(modules: bool, js: bool, views: bool, hatches: bool, out: &mut String) {
    if modules || views {
        out.push_str(super::NAVIGATION_ITEM_HOOK);
    }
    if views {
        out.push_str(super::NATIVE_VIEW_HOOKS);
        if !modules {
            out.push_str(VIEW_ONLY_ACK);
        }
    } else if modules || hatches {
        out.push_str("@MainActor func disposeNativeViews(_ view: SessionView) { AppModuleHost.detach(from: view) }\n");
    }
    if hatches {
        out.push_str(super::HATCH_HOOKS);
    }

    match (modules,js) {
        (true,true) => out.push_str(r#"
@MainActor func pumpIbexCarrier(_ view: SessionView) -> Bool {
  guard let session = view.session else { return false }
  for _ in 0..<2 {
    view.pumpAppModules()
    if let worker = IbexCarrierHost.attached(to: view), !worker.pump(session) {
      view.refuse("The app worker stopped. Reopen this screen.")
      break
    }
  }
  return false
}
"#),
        (true,false) => out.push_str("@MainActor func pumpIbexCarrier(_ view: SessionView) -> Bool { view.pumpAppModules(); return false }\n"),
        (false,true) => out.push_str(r#"
@MainActor func pumpIbexCarrier(_ view: SessionView) -> Bool {
  guard let session = view.session, let worker = IbexCarrierHost.attached(to: view) else { return false }
  if !worker.pump(session) {
    view.refuse("The app worker stopped. Reopen this screen.")
  }
  return false
}
extension SessionView {
  @inline(__always) func transferIbexImports(_: UnsafeMutableRawPointer?) -> Bool { false }
  @inline(__always) func dispatchIbexImports() {}
}
"#),
        (false,false) => {}
    }
}
