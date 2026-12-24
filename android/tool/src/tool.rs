include!("preflight.rs");

macro_rules! bail {
    ($($message:tt)+) => {
        return Err(format!($($message)+))
    };
}

macro_rules! reject_if {
    ($invalid:expr => $($message:tt)+) => {
        if $invalid {
            bail!($($message)+);
        }
    };
}

mod activity;
mod build;
mod delivery;
mod game;
#[cfg(test)]
#[path = "../tests/fixtures/hybrid.rs"]
mod hybrid_fixture;
mod hybrid_verify;
mod ledger;
mod native_views;
#[path = "../../hybrid/compile/plan.rs"]
mod plan;
pub use plan::{
    needs_child_order, needs_gestures, needs_material_backdrop, read_plan, reads_viewport_scheme,
    uses_ime,
};
mod verify;
mod world_table;

use exact_toolchain_api::android_sdk::TARGET_SDK;
const PAGE: u64 = 16384;
const LIBRARY: &str = "lib/arm64-v8a/libhello_android.so";
const PLAN: &str = "assets/hello.plan";

#[derive(Clone, Copy, Debug)]
pub enum Product {
    Hello,
    Reference,
}

impl Product {
    pub fn package(self) -> &'static str {
        match self {
            Self::Hello => "com.exact.hello",
            Self::Reference => "com.exact.android.reference",
        }
    }

    pub fn apk_name(self) -> &'static str {
        match self {
            Self::Hello => "hello.apk",
            Self::Reference => "reference.apk",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sizes {
    pub apk: u64,
    pub library: u64,
    pub dex: u64,
    pub resources: u64,
    pub plan: u64,
    pub signature: u64,
    pub zip_overhead: u64,
}

pub fn preflight() -> Result<()> {
    if cfg!(windows) {
        return hybrid_preflight(false, None);
    }
    sdk::Sdk::resolve(&workspace()?, true).map(drop)
}

/// An `exactTime()` record carries `utcOffset` by default, so look for a read of that field or of the whole record.
pub fn reads_utc_offset(plan: &exact_plan::Plan) -> bool {
    use exact_plan::Opcode;
    let mut found = false;
    plan.each_code(&mut |code| {
        let mut ops = exact_plan::bytecode::instructions_of(plan.code_at(code))
            .flatten()
            .peekable();
        while let Some(op) = ops.next().filter(|_| !found) {
            if op.op != Opcode::LoadResource {
                continue;
            }
            let row = &plan.resources[op.args[0] as usize];
            let offset = plan.field_index(row.ty, "utcOffset");
            let field = ops.peek().filter(|next| next.op == Opcode::Field);
            found = plan.str(row.source) == exact_origin_state::time::SOURCE
                && offset.is_some()
                && field.is_none_or(|field| Some(field.args[0] as usize) == offset);
        }
    });
    found
}

pub fn uses_single_line_inputs(plan: &exact_plan::Plan) -> bool {
    use exact_core_plan::{node_bindings, vocab::NodeType, vocab::PropId, BindingKey};
    plan.nodes.iter().any(|node| {
        node.node_type == NodeType::TextInput as u8
            && !node_bindings(plan, &node)
                .any(|b| b.is_prop(PropId::SemanticTag) && b.direct_text(plan) == Some("textarea"))
    })
}

pub use build::build;
pub use game::{
    build_game, build_game_with_key, game_signer, verify_bundles, verify_game_apk, GameSizes,
};
#[cfg(windows)]
pub use hybrid_verify::{bundled_image, check_resource_plan, package_hybrid, package_hybrid_to};
pub use hybrid_verify::{
    check_hybrid_entries, check_play_input, minimum_sdk, parse_verify_hybrid_args,
    verify_hybrid_apk, HybridSizes, HybridVerifyOptions,
};
pub use native_views::{check_manifests, stage_android_native_views, stage_hybrid};
pub use world_table::{
    generate_world_table, parse_app_worlds, world_stem, Baker, GeneratedWorldTable, WorldSpec,
};

impl Sizes {
    fn parts(self) -> [(&'static str, u64); 7] {
        [
            ("apk", self.apk),
            ("library", self.library),
            ("dex", self.dex),
            ("resources", self.resources),
            ("plan", self.plan),
            ("signature", self.signature),
            ("zip_overhead", self.zip_overhead),
        ]
    }

    fn check(self, ceiling: Self) -> Result<()> {
        let failures: Vec<_> = self
            .parts()
            .into_iter()
            .zip(ceiling.parts())
            .filter(|((_, actual), (_, limit))| actual > limit)
            .map(|((name, actual), (_, limit))| {
                format!("{name} exceeds its ledger ceiling ({actual} > {limit} B)")
            })
            .collect();
        if failures.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "{}; inspect android/ledger.toml",
                failures.join(", ")
            ))
        }
    }
}
