//! App-owned Swift packages (LLP 1172.008.003 D2–D5).
use crate::build::swift_link::{self, SimulatorJobs};
use crate::{root, run_swift, strings};
pub use exact_apple_stamp::plist::APPLE_SIGN_IN;
use exact_apple_stamp::{plist::Entitlements, SdkTarget};
use exact_module_schema::{codegen, local, Target};
use exact_plan::Plan;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Packages {
    providers: Vec<Provider>,
    temporary_files: bool,
    safari_services: bool,
    pub apple_sign_in: bool,
    pub(in crate::build) receipt: Option<Vec<u8>>,
    graph: super::sdk::Graph,
    lock: PathBuf,
    operations: Vec<super::calls::Operation>,
    commands: String,
    bindings: String,
    pub(in crate::build) legacy: Vec<PathBuf>,
    pub(super) legacy_root: Option<PathBuf>,
    pub purposes: BTreeMap<String, String>,
    background_modes: BTreeSet<String>,
    pub(super) routes: BTreeMap<String, String>,
    pub callbacks: BTreeSet<String>,
    pub(super) installed_abi: bool,
    pub(super) resident: bool,
    pub views: bool,
    pub calls: bool,
    pub background_calls: bool,
    pub hatches: Vec<String>,
}

struct Provider {
    view_package: Option<String>,
    bindings: String,
    module: String,
    directory: PathBuf,
    sources: Vec<PathBuf>,
}

pub fn has_calls(plan: &Plan) -> bool {
    plan.modules
        .iter()
        .any(|m| plan.str(m.package).starts_with("local/"))
}

pub fn has_views(plan: &Plan) -> bool {
    plan.views
        .iter()
        .any(|v| plan.str(v.package).starts_with("local/"))
}

pub(crate) struct LegacyRequests<'a> {
    pub(crate) uses: Vec<(exact_plan::NodesId, Option<&'a str>)>,
    pub(crate) hatches: Vec<String>,
}

pub(crate) fn legacy_requests(plan: &Plan, target: Target) -> LegacyRequests<'_> {
    let ios = exact_plan::Plan::hatch_platform_bit("ios");
    let declared: BTreeSet<&str> = if target == Target::Ios {
        plan.hatches
            .iter()
            .filter_map(|h| {
                let w = plan.str(h.word);
                ((h.platforms & ios) != 0 && !w.is_empty() && w != "arranged-panes").then_some(w)
            })
            .collect()
    } else {
        BTreeSet::new()
    };
    let (mut seen, mut uses, mut used_hatches, mut dynamic) =
        (BTreeSet::new(), Vec::new(), BTreeSet::new(), false);
    for (index, node) in plan.nodes.iter().enumerate() {
        for id in node.bindings.iter() {
            let b = plan.binding(id);
            if b.kind != exact_plan::BindingKind::Prop {
                continue;
            }
            if b.id == exact_schema::PropId::NativeViewModuleName as u16 {
                let tag = crate::selection::literal_string(plan, b.expr);
                let is_local = tag
                    .and_then(|name| plan.view_named(name))
                    .is_some_and(|v| plan.str(v.package).starts_with("local/"));
                if !is_local && seen.insert(tag) {
                    uses.push((exact_plan::NodesId(index as u32), tag));
                }
            } else if !declared.is_empty() && b.id == exact_schema::PropId::Hatch as u16 {
                match crate::selection::literal_string(plan, b.expr) {
                    Some(w) if declared.contains(w) => {
                        used_hatches.insert(w.to_owned());
                    }
                    Some(_) => {}
                    None => dynamic = true,
                }
            }
        }
    }
    let hatches = if dynamic {
        declared.into_iter().map(str::to_owned).collect()
    } else {
        used_hatches.into_iter().collect()
    };
    LegacyRequests { uses, hatches }
}

#[cfg(test)]
pub(crate) fn reachable_ios_app_hatches(plan: &Plan) -> Vec<String> {
    legacy_requests(plan, Target::Ios).hatches
}

pub fn ios(plan: &Plan, app: &Path) -> Result<Packages, String> {
    resolve(plan, app, Target::Ios)
}

pub fn macos(plan: &Plan, app: &Path) -> Result<Packages, String> {
    resolve(plan, app, Target::Macos)
}

fn resolve(plan: &Plan, app: &Path, target: Target) -> Result<Packages, String> {
    check(plan, app, target).map_err(|errors| {
        errors
            .into_iter()
            .map(|error| error.message)
            .collect::<Vec<_>>()
            .join("\n")
    })
}

pub struct ViewRefusal {
    pub node: Option<exact_plan::NodesId>,
    pub message: String,
    pub(crate) cause: RefusalCause,
}

pub(crate) enum RefusalCause {
    MissingProvider,
    MissingPurpose(&'static str),
    Configuration,
}

impl From<String> for ViewRefusal {
    fn from(message: String) -> Self {
        Self {
            node: None,
            message,
            cause: RefusalCause::Configuration,
        }
    }
}

impl From<local::AppleAccessError> for ViewRefusal {
    fn from(error: local::AppleAccessError) -> Self {
        Self {
            node: None,
            message: error.message,
            cause: error
                .missing_purpose
                .map_or(RefusalCause::Configuration, RefusalCause::MissingPurpose),
        }
    }
}

pub fn check_macos(plan: &Plan, app: &Path) -> Result<Packages, Vec<ViewRefusal>> {
    check(plan, app, Target::Macos)
}

pub(crate) fn check(plan: &Plan, app: &Path, target: Target) -> Result<Packages, Vec<ViewRefusal>> {
    check_with_requests(plan, app, target, legacy_requests(plan, target))
}

pub(crate) fn check_with_requests(
    plan: &Plan,
    app: &Path,
    target: Target,
    LegacyRequests {
        uses,
        hatches: reachable_hatches,
    }: LegacyRequests<'_>,
) -> Result<Packages, Vec<ViewRefusal>> {
    let general = |message: String| vec![ViewRefusal::from(message)];
    let mut result = Packages {
        calls: has_calls(plan),
        routes: local::protocol_routes(app).map_err(general)?,
        lock: app.join("modules/Package.resolved"),
        views: has_views(plan) || !uses.is_empty(),
        ..Packages::default()
    };
    if !uses.is_empty() || !reachable_hatches.is_empty() {
        let legacy = super::discover_swift_sources(app).map_err(general)?;
        if !legacy.is_empty() {
            result.legacy_root = Some(app.join("modules/apple"));
            result.legacy = legacy;
            result.hatches = reachable_hatches;
        } else if !uses.is_empty() {
            const FIX: &str =
                "Define an `ExactModule` subclass and `let exactModule: ExactModule.Type = ...`.";
            return Err(uses
                .into_iter()
                .map(|(node, tag)| {
                    let view = tag.map_or_else(
                        || "A native view".into(),
                        |name| format!("Native view `{name}`"),
                    );
                    ViewRefusal {
                        node: Some(node),
                        cause: RefusalCause::MissingProvider,
                        message: format!(
                            "{view} requires an implementation in `modules/apple/*.swift`. {FIX}"
                        ),
                    }
                })
                .collect());
        }
    }
    resolve_packages(plan, app, target, result).map_err(|error| vec![error])
}

fn resolve_packages(
    plan: &Plan,
    app: &Path,
    target: Target,
    mut result: Packages,
) -> Result<Packages, ViewRefusal> {
    let mut seen = BTreeMap::new();
    if let Some(id) = plan
        .package_extensions()
        .into_values()
        .find(|id| *id == local::browser::PACKAGE_ID)
    {
        return Err(
            format!("Use openBrowser from {id} in a standalone app without collections.").into(),
        );
    }
    for id in local::provider_ids(plan) {
        let schemas = (
            exact_pkg_media::schema,
            exact_pkg_notifications::schema,
            exact_pkg_in_app_browser::schema,
        );
        let mut provider = local::apple_provider(app, target, plan, id, &root(), schemas)?;
        let schema = provider.schema;
        if cfg!(test)
            && schema.package_id == local::media::PACKAGE_ID
            && app == root().join("modules/packages/media/tests/ios")
        {
            provider.sources.push(app.join("AudioInput.swift"));
        }
        let module = codegen::pascal_slug(&schema.package_id);
        let mut provider_type = codegen::swift_provider(&module);
        if schema.package_id == local::media::PACKAGE_ID && !schema.streams.is_empty() {
            provider_type.insert_str(0, "Metered");
        }
        if let Some(first) = seen.insert(module.clone(), id) {
            return Err(format!("Swift target {module} belongs to both {first} and {id}").into());
        }
        let access = provider.access;
        result.apple_sign_in |= access.names.iter().any(|name| name == APPLE_SIGN_IN);
        result.temporary_files |= provider.temporary_files;
        result.safari_services |=
            target == Target::Ios && schema.package_id == local::browser::PACKAGE_ID;
        result.purposes.extend(access.purposes);
        result.background_modes.extend(access.background_modes);
        result.callbacks.extend(access.schemes);
        let grants = access
            .names
            .iter()
            .map(|name| format!("{name:?}"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut bindings = String::new();
        for slice in &schema.slices {
            bindings
                .push_str(&codegen::generate_swift6(&schema, &slice.name, "ExactModules")?.content);
        }
        bindings.push_str("import Foundation\nimport ExactAppModules\n");
        writeln!(
            bindings,
            "@MainActor public func {module}Provider() -> ExactModule.Type {{ {provider_type}.self }}"
        )
        .unwrap();
        // Updates may use any public sibling of this package. Generate the
        // complete dispatch table while keeping unselected packages absent.
        result.views |= !schema.views.is_empty();
        for decl in &schema.views {
            let tag = local::view_tag(id, &decl.name);
            writeln!(
                result.bindings,
                "  case {tag:?}: return ({module}Provider(), {:?})",
                decl.name
            )
            .unwrap();
            for command in &decl.commands {
                let key = format!("{id}.{}.{}", decl.name, command.name);
                writeln!(
                    result.commands,
                    "  case {key:?}: return ({tag:?}, {:?})",
                    command.name
                )
                .unwrap();
            }
        }
        for view in plan.views.iter().filter(|v| plan.str(v.package) == id) {
            let tag = plan.str(view.tag);
            reject_if!(!schema
                .views
                .iter()
                .any(|d| local::view_tag(id, &d.name) == tag) =>
                "{id} has no view for {tag}");
        }
        super::calls::adapter(&schema, &module, &provider_type, &mut bindings);
        super::views::emit(&schema, &module, &provider_type, &mut bindings);
        if bindings.contains("ExactByteLayout.") {
            bindings.push_str(include_str!("../../../../native-views/NativeBytes.swift"));
        }
        for row in plan.modules.iter().filter(|m| plan.str(m.package) == id) {
            let name = plan.str(row.declared);
            reject_if!(schema.streams.iter().any(|s| s.name == name) != row.live =>
                "{id}.{name} has an incompatible subscription mode");
            if row.live {
                continue;
            }
            if let Some((view, method)) = name.split_once('.') {
                let tag = local::view_tag(id, view);
                let metadata: serde_json::Value = serde_json::from_str(plan.str(row.substitute))
                    .map_err(|e| format!("{id}.{name}: {e}"))?;
                reject_if!(metadata["viewCommand"]["tag"] != tag
                    || metadata["viewCommand"]["command"] != method
                    || !schema
                        .views
                        .iter()
                        .any(|v| v.name == view && v.commands.iter().any(|c| c.name == method)) =>
                    "{id} does not declare view command {name}");
                continue;
            }
            if schema.operations.iter().any(|op| op.name == name) {
                result.background_calls |= row.send && schema.package_id.starts_with("local/");
            } else if !schema.published_values.iter().any(|v| v.name == name) {
                return Err(format!("{id} does not provide {name}").into());
            }
        }
        for name in schema
            .operations
            .iter()
            .map(|op| &op.name)
            .chain(schema.published_values.iter().map(|v| &v.name))
            .chain(schema.streams.iter().map(|s| &s.name))
        {
            result.operations.push(super::calls::Operation {
                key: format!("{id}.{name}"),
                module: module.clone(),
                name: name.clone(),
                grants: grants.clone(),
            });
        }
        result.graph.select(&provider.directory)?;
        result.providers.push(Provider {
            view_package: (!schema.views.is_empty()).then_some(schema.package_id),
            module,
            sources: provider.sources,
            directory: provider.directory,
            bindings,
        });
    }
    result.calls |= !result.operations.is_empty() || !result.commands.is_empty();
    result
        .routes
        .retain(|scheme, _| !result.callbacks.contains(scheme));
    if let Some(record) = local::release_record(app, plan, target)? {
        if record.background_audio {
            result.background_modes.insert("audio".into());
        }
        result.receipt = Some(serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?);
    }
    Ok(result)
}

/// The app links one defining image for shared SDK types. A package is its own
/// Swift target, so names of app authors' private helpers and files can repeat.
pub struct Build<'a> {
    pub out: &'a Path,
    pub cache: &'a Path,
    pub resources: &'a Path,
    pub sdk: &'a str,
    pub sdk_name: &'a str,
    pub triple: &'a str,
    pub has_exact_modules: bool,
}

#[derive(Clone, Copy)]
enum Product {
    Archive,
    PublicAPI,
    InstalledProvider,
    InstalledRegistration,
}

fn development_flags(sdk: &str, cache: &Path, help: &str) -> Vec<String> {
    if sdk == "macosx" {
        let mut flags = strings(&["-Onone"]);
        let combined = "-no-emit-module-separately-wmo";
        if help.split_whitespace().any(|arg| arg == combined) {
            flags.push(combined.into());
        }
        return flags;
    }
    let mut flags = strings(&["-Osize"]);
    flags.extend(super::reuse::swift_cache_options(cache, help));
    flags
}

fn swift_archive(out: &Path, name: &str) -> PathBuf {
    out.join(format!("lib{name}.a"))
}

impl Build<'_> {
    fn compile_registration(
        &self,
        registry: String,
        search: &[String],
        product: Product,
        flags: &[String],
    ) -> Result<PathBuf, String> {
        let source = self.out.join("ExactRegistration.swift");
        fs::write(&source, registry).map_err(|e| e.to_string())?;
        self.compile("ExactRegistration", &[source], search, product, flags)
    }

    fn compile(
        &self,
        name: &str,
        sources: &[PathBuf],
        search: &[String],
        product: Product,
        compiler_flags: &[String],
    ) -> Result<PathBuf, String> {
        let mut command = swift_link::module_command(
            name,
            "6",
            self.sdk,
            self.triple,
            compiler_flags.iter().cloned(),
        );
        let archive = matches!(product, Product::Archive | Product::PublicAPI);
        let output = if archive {
            command.extend(strings(&[
                "-I",
                &self.out.display().to_string(),
                "-emit-library",
                "-static",
            ]));
            swift_archive(self.out, name)
        } else {
            command.push("-emit-object".into());
            self.out.join(format!("{name}.o"))
        };
        if !matches!(product, Product::InstalledRegistration) {
            swift_link::emit_module(&mut command, self.out, name);
        }
        if matches!(product, Product::PublicAPI | Product::InstalledRegistration) {
            command.push("-enable-library-evolution".into());
        }
        if matches!(product, Product::PublicAPI) {
            swift_link::emit_interface(&mut command, self.out, name);
        }
        command.extend_from_slice(search);
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        command.extend(sources.iter().map(|p| {
            if !archive {
                if let Ok(relative) = p.strip_prefix(&cwd) {
                    return Path::new(".").join(relative).display().to_string();
                }
            }
            p.display().to_string()
        }));
        command.extend(["-o".into(), output.display().to_string()]);
        let result = if archive {
            run_swift(&command, self.cache)
        } else {
            crate::run_swift_in(Path::new("."), &command, self.cache)
        };
        result
            .map(|_| output)
            .map_err(|e| format!("compile Swift package {name}: {e:?}"))
    }
}

#[derive(Clone, Copy)]
enum Composition<'a> {
    Embedded,
    Development,
    Installed(&'a Path),
}

impl Packages {
    pub(in crate::build) fn ios_entitlements(
        &self,
        manifest: &contract::Manifest,
        identifier: &str,
        sdk: SdkTarget,
        development: bool,
        account: bool,
    ) -> Entitlements {
        let mut entitlements = Entitlements::new(
            manifest,
            identifier,
            sdk,
            development,
            self.views || self.calls,
            account,
        );
        if self.apple_sign_in {
            entitlements.enable_apple_sign_in();
        }
        if self.push_notifications() {
            entitlements.enable_push(sdk == SdkTarget::Simulator || development);
        }
        entitlements
    }

    pub(in crate::build) fn push_notifications(&self) -> bool {
        self.operations
            .iter()
            .any(|op| op.module == "ExactNotifications" && op.name == "subscribePush")
    }

    pub(in crate::build) fn has_module(&self, name: &str) -> bool {
        self.providers.iter().any(|p| p.module == name)
    }

    /// Publish a fixed registration surface even when the sample app does not use every entry.
    pub(in crate::build) fn enable_installed_abi(&mut self) {
        self.installed_abi = true;
        self.calls = true;
        self.views = true;
    }

    /// Compile only the selected app code. The caller supplies the matching host
    /// object and links the two SDK archives once in the final executable.
    pub fn attach_installed(&self, ctx: &Build<'_>, sdk_dir: &Path) -> Result<Vec<String>, String> {
        reject_if!(!self.can_register() =>
            "the installed host supports only local Swift providers without temporary files");
        fs::create_dir_all(ctx.out).map_err(|e| e.to_string())?;
        let mode = Composition::Installed(sdk_dir);
        let mut flags = strings(&["-Onone"]);
        // Swift otherwise embeds absolute provider paths in runtime diagnostics.
        if let Some(root) = self.lock.parent().and_then(Path::parent) {
            for arg in ["-file-prefix-map", "-debug-prefix-map"] {
                flags.extend([arg.into(), format!("{}=app", root.display())]);
            }
            flags.extend(strings(&["-file-compilation-dir", "app"]));
        }
        let mut registry = String::new();
        self.register_routes(&mut registry);
        let (mut args, mut search) = self.compile_providers(ctx, mode, &flags, &mut registry)?;
        self.emit_registration(&mut registry, mode);
        // Providers see only the SDKs. Only registration imports the selected
        // providers, so a removed provider cannot leak into a later build.
        search.extend(["-I".into(), ctx.out.display().to_string()]);
        let object =
            ctx.compile_registration(registry, &search, Product::InstalledRegistration, &flags)?;
        args.insert(0, object.display().to_string());
        self.write_receipt(ctx)?;
        Ok(args)
    }

    pub(in crate::build) fn apply_plist(&self, opts: &mut exact_apple_stamp::plist::PlistOptions) {
        opts.usage_descriptions.extend(self.purposes.clone());
        opts.add_background_modes(self.background_modes.iter().cloned());
        opts.authentication_schemes = self.callbacks.iter().cloned().collect();
        for scheme in self.url_schemes() {
            opts.add_url_scheme(&scheme);
        }
    }

    pub fn has_hatches(&self) -> bool {
        !self.hatches.is_empty()
    }

    pub fn local_views(&self) -> bool {
        self.installed_abi || !self.bindings.is_empty()
    }

    fn needs_capture_permission(&self) -> bool {
        self.installed_abi
            || self.purposes.contains_key("NSCameraUsageDescription")
            || self.purposes.contains_key("NSMicrophoneUsageDescription")
    }

    /// The plan orders packages by extension name. Within a package prefer
    /// platform sources over shared Apple sources, then sort by path.
    /// Name a toolchain view by package because its sources live outside the app.
    pub(in crate::build) fn first_ios_provider(&self, app: &Path) -> Option<String> {
        self.providers.iter().find_map(|p| {
            p.sources
                .iter()
                .filter(|path| path.starts_with(app))
                .min_by_key(|path| (!path.starts_with(&p.directory), *path))
                .and_then(|path| path.strip_prefix(app).ok())
                .map(|path| path.to_string_lossy().replace('\\', "/"))
                .or_else(|| p.view_package.clone())
        })
    }

    pub fn selected(&self) -> bool {
        !self.providers.is_empty() || !self.legacy.is_empty()
    }

    pub(in crate::build) fn provider_archives(&self, out: &Path) -> Vec<PathBuf> {
        self.providers
            .iter()
            .map(|p| swift_archive(out, &p.module))
            .collect()
    }

    pub fn attach(
        &self,
        ctx: &Build<'_>,
        sources: &mut Vec<PathBuf>,
    ) -> Result<Vec<String>, String> {
        self.attach_swift(ctx, sources, None)
    }

    pub(in crate::build) fn simulator_jobs(
        &self,
        out: &Path,
        id: &str,
    ) -> crate::Result<Option<SimulatorJobs>> {
        #[cfg(unix)]
        if let (Some(cache), Some(root)) = (out.parent(), &self.legacy_root) {
            if self.providers.is_empty()
                && !root.join("SDK").exists()
                && !root.join("Frameworks").exists()
            {
                // A default argument in one file can capture another file's
                // location. Keep the whole provider on real paths in that case.
                for source in &self.legacy {
                    let text = fs::read_to_string(source)?;
                    return_if!(text.contains("#file") || text.contains("#sourceLocation") =>
                        Ok(None));
                }
                return Ok(Some(SimulatorJobs::share(cache, id, root, out)?));
            }
        }
        Ok(None)
    }

    pub fn can_reuse_host(&self) -> bool {
        !self.providers.is_empty() && self.can_register()
    }

    fn can_register(&self) -> bool {
        !self.temporary_files && self.legacy.is_empty() && self.legacy_root.is_none()
    }

    /// SwiftPM keeps its own checkout and build directory with the app.
    pub fn shares_compiler_work(&self) -> bool {
        self.legacy.is_empty() && self.legacy_root.is_none() && !self.graph.has_packages()
    }

    pub fn attach_development(
        &self,
        ctx: &Build<'_>,
        sources: &mut Vec<PathBuf>,
    ) -> Result<Vec<String>, String> {
        return_if!(!self.can_reuse_host() => self.attach(ctx, sources));
        let help = crate::run("xcrun", &strings(&["swiftc", "-help-hidden"]))?;
        self.attach_swift(ctx, sources, Some(&help))
    }

    fn write_receipt(&self, ctx: &Build<'_>) -> Result<(), String> {
        if let Some(bytes) = &self.receipt {
            fs::write(ctx.resources.join("ExactModules.json"), bytes).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    // A provider can import an earlier provider from the same output
    // directory. Preserve that order if a source names a sibling.
    fn independent_providers(&self) -> bool {
        self.shares_compiler_work()
            && self.providers.len() > 1
            && self.providers.iter().all(|p| {
                p.sources.iter().all(|path| {
                    fs::read_to_string(path).is_ok_and(|source| {
                        self.providers.iter().all(|other| {
                            p.module == other.module || !source.contains(&other.module)
                        })
                    })
                })
            })
    }

    fn compile_providers(
        &self,
        ctx: &Build<'_>,
        mode: Composition<'_>,
        flags: &[String],
        registry: &mut String,
    ) -> Result<(Vec<String>, Vec<String>), String> {
        let mut graph = self.graph.clone();
        let mut args = Vec::new();
        let mut search = Vec::new();
        if let Some(root) = &self.legacy_root {
            graph.select(root)?;
            graph.frameworks(root, ctx.sdk_name)?;
        }
        if self.providers.is_empty() && !matches!(mode, Composition::Installed(_)) {
            search.extend(graph.build(ctx, &self.lock, &mut args)?);
            args.extend_from_slice(&search);
            graph.link(ctx.resources, ctx.triple, &mut args)?;
            return Ok((args, search));
        }
        let separate = !matches!(mode, Composition::Embedded);
        let product = if let Composition::Installed(sdk) = mode {
            search.extend(["-I".into(), sdk.display().to_string()]);
            Product::InstalledProvider
        } else {
            Product::Archive
        };
        if separate {
            registry.push_str("import ExactAppModules\n");
        } else {
            registry.push_str("@_exported import ExactAppModules\n");
        }
        for provider in &self.providers {
            graph.frameworks(&provider.directory, ctx.sdk_name)?;
        }
        let mut libs = vec![];
        search.extend(graph.build(ctx, &self.lock, &mut libs)?);
        let mut frameworks = vec![];
        graph.link(ctx.resources, ctx.triple, &mut frameworks)?;
        if !separate {
            args.extend_from_slice(&search);
        }
        search.extend(
            frameworks
                .chunks_exact(2)
                .filter(|x| x[0] == "-F")
                .flatten()
                .cloned(),
        );
        let compile = |provider: &Provider| {
            let name = &provider.module;
            let glue = ctx.out.join(format!("{name}Bindings.swift"));
            fs::write(&glue, &provider.bindings).map_err(|e| e.to_string())?;
            let mut files = provider.sources.clone();
            files.push(glue);
            ctx.compile(name, &files, &search, product, flags)
        };
        let parallel = matches!(mode, Composition::Development)
            && ctx.sdk_name == "macosx"
            && self.independent_providers();
        for group in self.providers.chunks(if parallel { 6 } else { 1 }) {
            let outputs = if let [only] = group {
                vec![compile(only)?]
            } else {
                std::thread::scope(|scope| {
                    let jobs: Vec<_> = group.iter().map(|p| scope.spawn(|| compile(p))).collect();
                    jobs.into_iter()
                        .map(|job| job.join().map_err(|_| "Swift provider build panicked")?)
                        .collect::<Result<Vec<_>, String>>()
                })?
            };
            for (provider, output) in group.iter().zip(outputs) {
                let name = &provider.module;
                if separate {
                    registry.push_str("internal ");
                }
                writeln!(registry, "import {name}").unwrap();
                args.push(if matches!(product, Product::InstalledProvider) {
                    output.display().to_string()
                } else {
                    format!("-l{name}")
                });
            }
        }
        if self.safari_services {
            args.extend(strings(&["-framework", "SafariServices"]));
        }
        args.extend(libs);
        args.extend(frameworks);
        Ok((args, search))
    }

    fn emit_registration(&self, registry: &mut String, mode: Composition<'_>) {
        let installed = matches!(mode, Composition::Installed(_));
        let separate = !matches!(mode, Composition::Embedded);
        if self.calls || installed {
            super::calls::registry(&self.operations, &self.commands, separate, registry);
        }
        if self.views || installed {
            registry.push_str("@MainActor ");
            if separate {
                registry.push_str("@inline(never) public ");
            }
            registry.push_str("func exactAppModule(_ tag: String) -> (ExactModule.Type, String)? {\n  switch tag {\n");
            registry.push_str(&self.bindings);
            if self.legacy.is_empty() {
                registry.push_str("  default: return nil\n");
            } else {
                registry.push_str("  default: return (exactModule, tag)\n");
            }
            registry.push_str("  }\n}\n");
        }
        if self.has_hatches() {
            registry.push_str(
                "@MainActor func exactAppHatch(_ name: String) -> ExactModule.Type? {\n  switch name {\n",
            );
            for word in &self.hatches {
                writeln!(registry, "  case {word:?}: return exactModule").unwrap();
            }
            registry.push_str("  default: return nil\n  }\n}\n");
        }
    }

    /// Pass the active driver's help to select separate development targets.
    pub fn attach_swift(
        &self,
        ctx: &Build<'_>,
        sources: &mut Vec<PathBuf>,
        development_help: Option<&str>,
    ) -> Result<Vec<String>, String> {
        let development = development_help.filter(|_| self.can_reuse_host());
        let separate = development.is_some();
        let mut registry = String::new();
        if let Some(swift) =
            self.route_source(ctx.sdk_name == "macosx", separate.then_some(&mut registry))
        {
            let path = ctx.out.join("ProtocolRoutes.swift");
            fs::write(&path, swift).map_err(|e| e.to_string())?;
            sources.push(path);
        }
        return_if!(!self.selected() => Ok(Vec::new()));
        let sdk = root().join("modules/apple-runtime");
        let mut args = Vec::new();
        // Embedded release SDK modules link statically into one executable; app-owned
        // provider archives keep reflection metadata so Mirror sees their stored fields.
        let (mode, mut flags, sdk_product, sdk_flags) = match development {
            Some(help) => {
                let flags = development_flags(ctx.sdk_name, ctx.cache, help);
                (
                    Composition::Development,
                    flags.clone(),
                    Product::PublicAPI,
                    flags,
                )
            }
            None => (
                Composition::Embedded,
                strings(&["-Osize", "-Xfrontend", "-mergeable-traps"]),
                Product::Archive,
                strings(&[
                    "-Osize",
                    "-Xfrontend",
                    "-disable-reflection-metadata",
                    "-Xfrontend",
                    "-mergeable-traps",
                ]),
            ),
        };
        if self.providers.is_empty() {
            sources.push(sdk.join("ExactAppModules.swift"));
        } else {
            if !ctx.has_exact_modules {
                ctx.compile(
                    "ExactModules",
                    &[sdk.join("ExactModules.swift")],
                    &[],
                    sdk_product,
                    &sdk_flags,
                )?;
            }
            let mut runtime = vec![
                sdk.join("ExactAppModules.swift"),
                sdk.join("ExactSDK.swift"),
            ];
            // The published SDK must support later grants, independent of the
            // example app. Each service checks the current call and manifest.
            if self.needs_capture_permission() {
                runtime.push(sdk.join("ExactCapturePermission.swift"));
            }
            if self.temporary_files {
                runtime.push(sdk.join("ExactTemporaryFiles.swift"));
            }
            if self.installed_abi || !self.callbacks.is_empty() {
                runtime.push(sdk.join("ExactAuthentication.swift"));
            }
            ctx.compile("ExactAppModules", &runtime, &[], sdk_product, &sdk_flags)?;
            args.extend(strings(&["-L", &ctx.out.display().to_string()]));
            if separate {
                args.push("-lExactRegistration".into());
            }
        }
        if ctx.sdk_name == "iphoneos" && std::env::var_os("EXACT_DEVICE_DSYM").is_some() {
            flags.push("-gline-tables-only".into());
        }
        let (links, search) = self.compile_providers(ctx, mode, &flags, &mut registry)?;
        args.extend(links);
        if !self.providers.is_empty() {
            args.push("-lExactAppModules".into());
            if !ctx.has_exact_modules {
                args.push("-lExactModules".into());
            }
        }
        let host = root().join("apple/native-views");
        sources.push(host.join("NativeProviders.swift"));
        if self.calls {
            sources.push(host.join("NativeCalls.swift"));
        }
        if self.views {
            sources.push(host.join("NativeMount.swift"));
        }
        if !self.legacy.is_empty() && ctx.sdk_name != "macosx" {
            sources.push(host.join("ExactHatchProvider.swift"));
        }
        sources.extend(self.legacy.iter().cloned());
        self.emit_registration(&mut registry, mode);
        if separate {
            ctx.compile_registration(registry, &search, Product::PublicAPI, &flags)?;
            registry =
                "@_exported import ExactAppModules\n@_exported import ExactRegistration\n".into();
            if self.calls {
                registry.push_str(super::calls::HOST);
            }
        }
        let path = ctx.out.join("AppModules.swift");
        fs::write(&path, registry).map_err(|e| e.to_string())?;
        sources.push(path);
        self.write_receipt(ctx)?;
        Ok(args)
    }
}

#[cfg(test)]
#[path = "local_tests.rs"]
mod tests;

#[cfg(all(test, target_os = "macos"))]
#[path = "registration_tests.rs"]
mod registration_tests;
