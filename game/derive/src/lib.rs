//! `#[derive(Data)]` and the `components!` list (LLP 1183 D3, D4), and `assets!`
//! (LLP 1183.006 B2).
//!
//! Each expands to paths under `::exact_game_core`, which a game's logic depends
//! on; `assets!` also to `::exact_game_asset`, which re-exports it.

#![forbid(unsafe_code)]

mod assets;
mod data;
mod development;
mod list;

use proc_macro::TokenStream;

/// Declares an enum of commands available to development ticks and authoring tools.
/// Refuses a non-enum declaration; a delivery compiles neither the type nor its codec.
#[proc_macro_attribute]
pub fn development_commands(_: TokenStream, input: TokenStream) -> TokenStream {
    development::commands(input.into())
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}

/// Compiles an item only in a development build, including optimized native tools.
#[proc_macro_attribute]
pub fn development_only(_: TokenStream, input: TokenStream) -> TokenStream {
    development::only(input.into()).into()
}

/// Runs a block only in a development build; its contents cannot enter a delivery.
#[proc_macro]
pub fn development(input: TokenStream) -> TokenStream {
    let input: proc_macro2::TokenStream = input.into();
    let block = development::only(quote::quote! {{ #input }});
    quote::quote! {{ #block }}.into()
}

/// Derives the canonical encoding of a struct or an enum, and checks what it holds.
///
/// - Field tags are small stable integers: declaration order, or `#[data(tag = n)]`.
///   Append new fields and variants to preserve the implicit tags of existing ones.
/// - `#[data(default)]` lets a field be absent from a save written before it existed.
/// - `#[data(name = "…")]` on the type sets the name its id is the hash of.
/// - `#[data(unit = "ticks")]` or `"srgb8"` on a field is its unit in the authoring
///   description (LLP 1183.004 K12), and nowhere in a save or a hash.
/// - A field is inline, `Shared<T>`, or a growing `Vec` or `String` marked
///   `#[data(owned)]`. Anything else is refused, with the field named.
/// - A type whose fields are all inline must be `Copy`: its pages are copied as bytes.
#[proc_macro_derive(Data, attributes(data, hint))]
pub fn derive_data(input: TokenStream) -> TokenStream {
    data::derive(input.into())
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}

/// Declares a crate's components, in one list.
///
/// ```ignore
/// components! {
///     saved: [Body, Drifter],
///     derived: [Reach],
///     engine: [Contact],
///     looks: [Tint],
///     tracks: [Flash(alpha, scale)],
///     resources: [Wind],
///     cues: [CROSSED],
/// }
/// ```
///
/// `tracks:` names every track field and generates the latest finite `Look::until`.
/// Empty track lists and ends beyond the tick range return `None`.
/// Each type gets its `Component` identity (this crate's list, its place in it, its
/// class) and its class's marker trait, and the crate gets `fn list() -> &'static
/// List` for a game's registration. A saved component or a resource derives `Data`;
/// a derived component implements `Rebuild`; a cue is a `CueKind` constant. An
/// `engine:` component is derived and engine-owned: a game reads it, and only the
/// key of the capability that registers the list writes it, through
/// `exact_game_core::engine`. Each type's writer is declared once here
/// (`WrittenBy`), so its crate cannot make an engine-owned type writable.
#[proc_macro]
pub fn components(input: TokenStream) -> TokenStream {
    list::expand(input.into())
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}

/// Declares a game's assets: each a constant handle, the hash of its path, and
/// `ASSETS`, every declaration with its file and line. Used through
/// `exact_game_asset::assets!`, whose documentation shows its form.
#[proc_macro]
pub fn assets(input: TokenStream) -> TokenStream {
    assets::expand(input.into())
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}

/// Includes the checked build's private canonical look rows.
#[doc(hidden)]
#[proc_macro]
pub fn look_bytes(_: TokenStream) -> TokenStream {
    let identity = std::env::var("CARGO_PKG_NAME").expect("Cargo supplies the package name");
    let package = identity.replace('-', "_").to_uppercase();
    let rows = format!("EXACT_LOOK_ROWS_{package}");
    let digest = format!("EXACT_LOOK_DESCRIPTION_{package}");
    let body = match std::env::var(&rows) {
        Ok(path) => {
            let expected = std::env::var(&digest)
                .ok()
                .and_then(|s| s.parse::<u64>().ok());
            match expected {
                Some(expected) => quote::quote! {{
                    const DATA: (&str, u64, &[(u64, u64, &[u8])]) = include!(#path);
                    const _: () = {
                        let actual = DATA.0.as_bytes();
                        let expected = #identity.as_bytes();
                        assert!(actual.len() == expected.len(), "look rows name another package; bake for this package through its build entry");
                        let mut at = 0;
                        while at < actual.len() {
                            assert!(actual[at] == expected[at], "look rows name another package; bake for this package through its build entry");
                            at += 1;
                        }
                    };
                    const _: () = assert!(DATA.1 == #expected, "look rows name another description; build through the page build or the fixture's entry");
                    Some(::exact_game_core::authoring::LookBake::new(DATA.1, DATA.2))
                }},
                None => {
                    quote::quote! { compile_error!(concat!("missing ", #digest, "; build through the page build or the fixture's entry")) }
                }
            }
        }
        Err(_) => quote::quote! {{
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            compile_error!(concat!("missing ", #rows, "; build through the page build or the fixture's entry"));
            None
        }},
    };
    quote::quote! {{
        const _: Option<&str> = option_env!(#rows);
        const _: Option<&str> = option_env!(#digest);
        #body
    }}
    .into()
}
