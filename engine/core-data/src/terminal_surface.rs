//! Synchronous host surface sample for `exactSurface("terminal")` (LLP 1211 D6).
//!
//! Linked only via `exact_core_link::terminal()` so mobile and web builds pay zero bytes
//! for terminal surface projection (P9).

use super::{viewport::project_record, Plan, TypesId, Value};
use alloc::string::String;

/// Host-supplied terminal surface snapshot observed synchronously by
/// `resource terminal = exactSurface("terminal") as shape Terminal`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub mode: String,
    pub images: String,
    pub colors: u8,
    pub log: u64,
    pub printed: String,
    pub seq: u64,
}

impl Default for Sample {
    fn default() -> Self {
        Self {
            mode: "fullscreen".into(),
            images: "blocks".into(),
            colors: 24,
            log: 0,
            printed: String::new(),
            seq: 0,
        }
    }
}

pub type Project = fn(&Plan, TypesId, &Sample) -> Option<Value>;

pub fn project(plan: &Plan, ty: TypesId, sample: &Sample) -> Option<Value> {
    project_record::<6>(plan, ty, |name, _| {
        Some(match name {
            "mode" => Value::str(&sample.mode),
            "images" => Value::str(&sample.images),
            "colors" => Value::Number(f64::from(sample.colors)),
            "log" => Value::Number(sample.log as f64),
            "printed" => Value::str(&sample.printed),
            "seq" => Value::Number(sample.seq as f64),
            _ => return None,
        })
    })
}
