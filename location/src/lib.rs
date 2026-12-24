//! Pure URL canonicalization, typed location values, static redirects, and cold projection.
//! No navigation history or mutable singleton is part of this crate (LLP 1177.006, LLP 1212 D1).
#![cfg_attr(all(exact_core_no_std, not(test)), no_std)]
#![forbid(unsafe_code)]
extern crate alloc;
mod codec;
mod declared;
mod entity;
mod model;
mod projection;
mod redirect;
mod restore;
pub mod url;

pub use codec::{split_query, web_entry_query, Query, Spelling, Wire};
pub use declared::{
    canonical, canonical_resolved, canonical_typed, canonical_with_fragment, match_route_names,
    undeclared, Declared, DeclaredParam,
};
pub use entity::{canonical_entity_key, canonical_entity_key_for_policy, WindowPolicy};
pub use model::*;
pub use projection::*;
pub use redirect::{Redirect, RedirectTable, ResolvedRedirect};
pub use url::{
    decode_url, encode_fragment, encode_route_segment, encode_uri_component, fragment_id,
    fragment_of, location_of, protocol_location_of, search_param_url,
};

#[cfg(test)]
mod trial;

#[cfg(test)]
mod root_tests;

#[cfg(test)]
mod s1_tests;
