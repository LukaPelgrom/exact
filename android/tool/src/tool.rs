include!("preflight.rs");

mod activity;
mod build;
mod delivery;
mod game;
mod hybrid_verify;
mod ledger;
mod native_views;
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
    sdk::Sdk::resolve(&workspace()?, true).map(|_| ())
}

pub use build::build;
pub use game::{
    build_game, build_game_with_key, game_signer, verify_bundles, verify_game_apk, GameSizes,
};
pub use hybrid_verify::{
    check_hybrid_entries, parse_verify_hybrid_args, verify_hybrid_apk, HybridSizes,
    HybridVerifyOptions,
};
pub use native_views::stage_android_native_views;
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
