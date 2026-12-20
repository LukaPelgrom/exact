//! Single authoritative E14 execution-mode globals table shared across Web and `ibex3`
//! (`LLP 1209.001` D1, `LLP 1172.005` E14, `P11`/`P15`).

/// The four Exact 3 JavaScript execution modes (`LLP 1209.001` D1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExecutionMode {
    /// Mode 1: Stateless v1 call (`LLP 1198` D3) — fresh/reset realm per call, no network/timers.
    StatelessCall,
    /// Mode 2: Stateful data actor (`LLP 1192` D1) — isolated runtime per session/account epoch.
    StatefulActor,
    /// Mode 3: Build / SSR bake (`render=build`) — pure deterministic subset; clock/entropy taints.
    BuildBake,
    /// Mode 4: Driven verification (`exact verify --seed`) — deterministic seekable clock/entropy/timers.
    DrivenVerify,
}

/// Access policy for one global identifier in a given [`ExecutionMode`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GlobalAccess {
    /// The mode allows access without a grant. Builds must still check that
    /// the target supplies the built-in (LLP 1172.005 E14).
    Allowed,
    /// Available through a marked host door; any read taints `BuildBake` (`render=build` refuses).
    MarkedTaintsBuild,
    /// Available only when explicitly declared in `app.json` (zero unused cost, P9).
    OptInManifest,
    /// Available only when the corresponding network/capability grant is declared.
    GrantChecked,
    /// Strictly absent or fail-closed (`typeof name === "undefined"` or refusal).
    Forbidden,
}

/// Optional `crypto.subtle` algorithm groups (`LLP 1209.001` D1, P9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SubtleCryptoGroup {
    HashMac,
    SymmetricAead,
    AsymmetricSign,
}

/// One row of the authoritative E14 execution-mode globals table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlobalRule {
    pub name: &'static str,
    pub stateless: GlobalAccess,
    pub actor: GlobalAccess,
    pub build_bake: GlobalAccess,
    pub driven_verify_stateless: GlobalAccess,
    pub driven_verify_actor: GlobalAccess,
}

impl GlobalRule {
    pub const fn access(self, mode: ExecutionMode, actor_context: bool) -> GlobalAccess {
        match mode {
            ExecutionMode::StatelessCall => self.stateless,
            ExecutionMode::StatefulActor => self.actor,
            ExecutionMode::BuildBake => self.build_bake,
            ExecutionMode::DrivenVerify => {
                if actor_context {
                    self.driven_verify_actor
                } else {
                    self.driven_verify_stateless
                }
            }
        }
    }
}

use GlobalAccess::{Allowed, Forbidden, GrantChecked, MarkedTaintsBuild, OptInManifest};

const COMMON: [GlobalAccess; 5] = [Allowed; 5];
const MARKED: [GlobalAccess; 5] = [
    MarkedTaintsBuild,
    MarkedTaintsBuild,
    MarkedTaintsBuild,
    Allowed,
    Allowed,
];
const OPT_IN: [GlobalAccess; 5] = [OptInManifest; 5];
const ACTOR: [GlobalAccess; 5] = [Forbidden, Allowed, Forbidden, Forbidden, Allowed];
const NETWORK: [GlobalAccess; 5] = [Forbidden, GrantChecked, Forbidden, Forbidden, GrantChecked];
const NEVER: [GlobalAccess; 5] = [Forbidden; 5];

const fn rule(
    name: &'static str,
    [stateless, actor, build_bake, driven_verify_stateless, driven_verify_actor]: [GlobalAccess; 5],
) -> GlobalRule {
    GlobalRule {
        name,
        stateless,
        actor,
        build_bake,
        driven_verify_stateless,
        driven_verify_actor,
    }
}

macro_rules! globals {
    ($($name:literal => $policy:ident,)+) => {
        /// Authoritative E14 globals matrix (`LLP 1209.001` D1).
        pub const EXECUTION_MODE_GLOBALS: &[GlobalRule] = &[$(rule($name, $policy)),+];

        /// Looks up the E14 access policy for `global_name`.
        pub fn global_access(global_name: &str, mode: ExecutionMode, actor_context: bool) -> GlobalAccess {
            match global_name {
                $($name => rule($name, $policy),)+
                _ => return Forbidden,
            }.access(mode, actor_context)
        }
    };
}

globals! {
    "URL" => COMMON,
    "URLSearchParams" => COMMON,
    "TextEncoder" => COMMON,
    "TextDecoder" => COMMON,
    "structuredClone" => COMMON,
    "queueMicrotask" => COMMON,
    "AbortSignal" => COMMON,
    "EventTarget" => COMMON,
    "console" => COMMON,
    "Intl" => COMMON,
    "Date" => MARKED,
    "performance" => MARKED,
    "crypto" => MARKED,
    "Buffer" => OPT_IN,
    "fetch" => NETWORK,
    "Headers" => ACTOR,
    "Request" => ACTOR,
    "Response" => ACTOR,
    "ReadableStream" => ACTOR,
    "Blob" => ACTOR,
    "File" => ACTOR,
    "FormData" => ACTOR,
    "WebSocket" => NETWORK,
    "EventSource" => NETWORK,
    "setTimeout" => ACTOR,
    "clearTimeout" => ACTOR,
    "setInterval" => ACTOR,
    "clearInterval" => ACTOR,
    "process" => NEVER,
    "eval" => NEVER,
    "Function" => NEVER,
    "XMLHttpRequest" => NEVER,
    "indexedDB" => NEVER,
    "caches" => NEVER,
    "importScripts" => NEVER,
}

/// Ambient browser Worker globals that MUST be scrubbed before executing app JS
/// (`LLP 1209.001` D2).
pub const SCRUBBED_WEB_WORKER_GLOBALS: &[&str] = &[
    "fetch",
    "WebSocket",
    "EventSource",
    "XMLHttpRequest",
    "indexedDB",
    "caches",
    "importScripts",
    "process",
];

#[cfg(test)]
#[path = "execution_mode_tests.rs"]
mod tests;
