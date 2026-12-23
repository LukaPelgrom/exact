use super::product;
use exact_engine_api::{Acknowledgement, Engine, Verdict};
use exact_plan::Plan;

pub(super) fn run(bytes: &[u8]) {
    let plan = Plan::decode(std::hint::black_box(bytes)).unwrap();
    let mut engine = product::open(plan);
    let revision = engine.take_revision().unwrap().unwrap();
    let h = revision.header;
    std::hint::black_box(revision);
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
}

macro_rules! first_frame {
    ($name:literal $(, $driver:path)?) => {
        mod product;
        const LINKS: exact_core_plan::Links = exact_core_plan::Links {
            $(layout: Some($driver),)?
            ..include!(concat!(env!("OUT_DIR"), "/", $name, ".links.rs"))
        };

        fn main() {
            let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".plan"));
            frame::run(bytes);
        }
    };
}
pub(super) use first_frame;
