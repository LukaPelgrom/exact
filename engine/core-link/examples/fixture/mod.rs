//! Keep each link-map fixture in its own executable with constant links.
macro_rules! product {
    ($name:literal, keep = $step:path) => {
        static UNUSED: exact_core_eval::Step = exact_core_eval::Step {
            run: $step,
            pc: 0,
            operand: 1,
        };
        fixture::product!($name; std::hint::black_box(&UNUSED));
    };
    ($name:literal $(, $field:ident = $value:expr)* $(, |$session:ident| $body:block)? $(; $keep:expr)?) => {
        #[path = "../tests/fixtures/products/run.rs"]
        mod run;
        const BASE: exact_core_plan::Links = include!(concat!("../tests/fixtures/", $name, ".expr"));

        fn main() {
            $($keep;)?
            const SELECTED: exact_core_plan::Links = exact_core_plan::Links {
                $($field: $value,)*
                ..BASE
            };
            run::product!(SELECTED $(, |$session| $body)?);
        }
    };
}
pub(super) use product;
