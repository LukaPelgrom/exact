#![forbid(unsafe_code)]
#![allow(unexpected_cfgs)]
use exact_game_core::{data, Data, PagedDifference, PagedMap, PagedVec};

const DELIVERY: bool = cfg!(any(
    exact_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
));

fn bytes(text: &str) -> Vec<u8> {
    let hex = text.strip_prefix('@').expect("a canonical receipt");
    assert_eq!(hex.len() % 2, 0);
    hex.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn map_receipt(found: &PagedDifference, removed: bool) {
    assert_eq!(found.field, [4]);
    if DELIVERY {
        let read = |text: &str| {
            let bytes = bytes(text);
            let mut reader = data::Reader::new(&bytes);
            let key = <[i32; 2]>::decode(&mut reader).unwrap();
            let value = Option::<[f32; 2]>::decode(&mut reader).unwrap();
            reader.finish().unwrap();
            (key, value)
        };
        let (a, b) = (read(&found.a), read(&found.b));
        assert_eq!(a, ([-7, 3], Some([1.25, -2.5])));
        assert_eq!(b, ([-7, 3], (!removed).then_some([1.25, 9.0])));
    } else {
        assert_eq!(found.a, "key [-7, 3]: [1.25, -2.5]");
        assert_eq!(
            found.b,
            if removed {
                "key [-7, 3]: absent"
            } else {
                "key [-7, 3]: [1.25, 9.0]"
            }
        );
    }
}

type Cells = PagedMap<[i32; 2], [f32; 2]>;
fn maps() -> (Cells, Cells) {
    let mut a = PagedMap::new();
    a.insert([-7, 3], [1.25, -2.5]);
    a.insert([0, 0], [4.0, 5.0]);
    let mut b = a.clone();
    b.insert([-7, 3], [1.25, 9.0]);
    (a, b)
}

#[test]
fn map_differences_keep_keys_cells_and_development_words() {
    let (a, mut b) = maps();
    map_receipt(&a.first_difference(&b, vec![4]).unwrap(), false);
    b.remove(&[-7, 3]);
    map_receipt(&a.first_difference(&b, vec![4]).unwrap(), true);
    assert!(a.first_difference(&a.clone(), vec![4]).is_none());
}

#[test]
fn vector_differences_keep_indices_values_and_development_words() {
    let a: PagedVec<f32> = [1.25, -2.5].into_iter().collect();
    let b: PagedVec<f32> = [1.25].into_iter().collect();
    let found = PagedDifference::vector(&a, &b, vec![8]).unwrap();
    assert_eq!(found.field, [8, 1]);
    if DELIVERY {
        assert_eq!(
            data::decode::<Option<f32>>(&bytes(&found.a)),
            Ok(Some(-2.5))
        );
        assert_eq!(data::decode::<Option<f32>>(&bytes(&found.b)), Ok(None));
    } else {
        assert_eq!(found.a, "-2.5");
        assert_eq!(found.b, "absent");
    }
}

#[derive(Clone, Copy)]
struct NoDeliveryShape(u32);
impl Data for NoDeliveryShape {
    fn encode(&self, writer: &mut data::Writer) {
        self.0.encode(writer);
    }
    fn decode(reader: &mut data::Reader) -> Result<Self, data::DecodeError> {
        u32::decode(reader).map(Self)
    }
    fn shape() -> data::Shape {
        match DELIVERY {
            true => panic!("a delivery difference must not ask for a shape"),
            false => u32::shape(),
        }
    }
}

#[test]
fn delivery_differences_do_not_render_shapes() {
    let a: PagedVec<_> = [NoDeliveryShape(7)].into_iter().collect();
    let b: PagedVec<_> = [NoDeliveryShape(8)].into_iter().collect();
    assert!(PagedDifference::vector(&a, &b, vec![0]).is_some());
    let mut a = PagedMap::new();
    a.insert(-7, NoDeliveryShape(7));
    let mut b = a.clone();
    b.insert(-7, NoDeliveryShape(8));
    assert!(a.first_difference(&b, vec![0]).is_some());
}

#[test]
fn a_host_can_request_the_same_value_text() {
    assert_eq!(
        exact_game_store::paged_text(Some(&[1.25, -2.5])),
        "[1.25, -2.5]"
    );
    assert_eq!(exact_game_store::paged_text::<u32>(None), "absent");
}
