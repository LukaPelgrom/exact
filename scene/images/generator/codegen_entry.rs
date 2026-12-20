//! Flags share the entry order word on all readers.
use super::*;

pub fn order(r: &Value, rust: &mut String, swift: &mut String, c: &mut String) {
    let Some(flags) = r["order_flags"].as_object() else { return };
    let name = s(r);
    let guard = flags["backGuarded"].as_u64().unwrap();
    let live = flags["presenterLive"].as_u64().unwrap();
    w!(rust, "impl {name} {{
    const BACK_GUARDED: u32 = 1 << {guard};
    const PRESENTER_LIVE: u32 = 1 << {live};
    pub fn back_guarded(&self) -> bool {{ self.order & Self::BACK_GUARDED != 0 }}
    pub fn presenter_live(&self) -> bool {{ self.modal_group != 0 && self.order & Self::PRESENTER_LIVE != 0 }}
    pub fn stack_order(&self) -> u32 {{ self.order & !(Self::BACK_GUARDED | Self::PRESENTER_LIVE) }}
    pub fn with_back_guarded(mut self, guarded: bool) -> Self {{
        self.order = self.order & !Self::BACK_GUARDED | (u32::from(guarded) << {guard});
        self
    }}
    pub fn with_presenter_live(mut self, live: bool) -> Self {{
        self.order = self.order & !Self::PRESENTER_LIVE | (u32::from(live) << {live});
        self
    }}
}}
");
    w!(
        swift,
        "extension ExactScene{name} {{
    var backGuarded: Bool {{ order & (1 << {guard}) != 0 }}
    var presenterLive: Bool {{ modal_group != 0 && order & (1 << {live}) != 0 }}
    var stackOrder: UInt32 {{ order & ~((1 << {guard}) | (1 << {live})) }}
}}
"
    );
    w!(
        c,
        "#define EXACT_SCENE_ENTRY_BACK_GUARDED ((uint32_t)1 << {guard})
#define EXACT_SCENE_ENTRY_PRESENTER_LIVE ((uint32_t)1 << {live})
"
    );
}
