use exact_game_core::{data, Data, Inbound, InputEvent, InputKind, Player, Tick};
#[derive(Clone, Data)]
struct Record {
    count: u32,
    #[data(owned)]
    label: String,
}
#[derive(Clone, Copy, Data)]
enum Variant {
    #[data(tag = 2)]
    Count { value: u32 },
}
#[test]
fn canonical_bridge_fixtures() {
    let rows = [
        data::encode(&true),
        data::encode(&255u8),
        data::encode(&65535u16),
        data::encode(&123456u32),
        data::encode(&99u64),
        data::encode(&-128i8),
        data::encode(&-32768i16),
        data::encode(&-123456i32),
        data::encode(&-99i64),
        data::encode(&1.25f32),
        data::encode(&1.5f64),
        data::encode(&"世界".to_owned()),
        data::encode(&Record {
            count: 7,
            label: "score".into(),
        }),
        data::encode(&Variant::Count { value: 8 }),
        data::encode(&Some(9u32)),
        data::encode(&[1u32, 2]),
        data::encode(&vec![3u32, 4, 5]),
        data::encode(&InputEvent {
            at: Tick(83),
            player: Player(1),
            kind: InputKind::Message(Inbound {
                topic: "duo".into(),
                payload: vec![0, 128, 255],
            }),
        }),
        data::encode(&None::<u32>),
    ];
    let encoded = format!("{rows:?}");
    println!("CANONICAL={encoded}");
    assert_eq!(
        encoded,
        include_str!("fixtures/publication-wire.json").trim()
    );
}
