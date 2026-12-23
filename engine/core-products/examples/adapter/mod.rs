//! Each executable selects the engine from its generated links at compile time.
use super::LINKS;

pub(super) fn open(bytes: &[u8]) {
    super::product::open::<
        { LINKS.data.is_some() },
        { exact_core_engine::edits(&LINKS) },
        { exact_core_engine::routes(&LINKS) },
        { LINKS.selection() },
    >(bytes, LINKS);
}

macro_rules! product {
    ($name:literal, $variant:literal $(, $field:ident = $value:expr)* $(,)?) => {
        mod product;
        const BASE: exact_core_plan::Links =
            include!(concat!(env!("OUT_DIR"), "/", $name, ".", $variant, ".rs"));
        const LINKS: exact_core_plan::Links = exact_core_plan::Links {
            $($field: $value,)*
            ..BASE
        };

        fn main() {
            let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".plan"));
            adapter::open(bytes);
        }
    };
}
pub(super) use product;
