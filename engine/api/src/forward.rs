// Shared by the drawing, lifecycle and collection wrappers.
include!("../../core/src/forward.rs");

macro_rules! forward_engine {
    (history $wrapper:ident) => {
        forward_methods! { $wrapper;
            fn url(&self) -> String;
            fn turns(&self, from: u64) -> Vec<Turn>;
            fn next_turn_index(&self) -> u64;
            fn forget_turns(&mut self, before: u64);
        }
    };
    (shown $wrapper:ident) => {
        forward_methods! { $wrapper;
            fn shown_identity(&mut self) -> ShownIdentity;
            fn post_shown(
                &mut self,
                identity: ShownIdentity,
                revision: u64,
                generation: u32,
                input: impl Into<ShownInput>,
            ) -> Verdict;
        }
    };
}
