use crate::*;

pub const PACKAGE_ID: &str = "@exact/maps";
pub const PROVIDER: &str = "mapkit";
pub const EVENT: &str = "onregionchange";
pub(super) const SWIFT: &[u8] = include_bytes!("../swift/MapProvider.swift");

fn field(name: &str, ty: TypeRef) -> FieldDecl {
    FieldDecl {
        name: name.into(),
        ty,
        optional: false,
        doc: String::new(),
    }
}

fn number(min: f64, max: f64) -> TypeRef {
    TypeRef::Float {
        min: Some(min),
        max: Some(max),
    }
}

fn named(name: &str) -> TypeRef {
    TypeRef::Named { name: name.into() }
}

fn target_support(target: Target) -> TargetSupport {
    let reason = match target {
        Target::Ios | Target::Macos => None,
        Target::Android => Some("MapLibre requires native libraries in Android packages."),
        Target::Web => Some("The MapLibre GL JS provider is unavailable."),
        Target::Tvos => Some("The MapKit camera has no tvOS focus and remote binding."),
        Target::Linux | Target::Windows => {
            Some("This host cannot embed a MapLibre Native surface.")
        }
    };
    TargetSupport {
        target,
        supported: reason.is_none(),
        min_os: None,
        refusal_reason: reason.map(|why| format!("{why} Use the map on iOS or macOS.")),
        binding: reason.is_none().then(|| "MKMapView".into()),
        predicates: vec![],
        receipt_class: ReceiptClass::Unattended,
    }
}

pub fn schema() -> ModuleSchema {
    let apple = [Target::Ios, Target::Macos];
    let latitude = number(-90., 90.);
    let longitude = number(-180., 180.);
    let center = field("center", named("MapCenter"));
    let zoom = field("zoom", number(0., 22.));
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: env!("CARGO_PKG_VERSION").into(),
        doc: "Interactive map with a camera and visible bounds.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![
            ShapeDecl {
                name: "MapCenter".into(),
                fields: vec![
                    field("latitude", latitude.clone()),
                    field("longitude", longitude.clone()),
                ],
                doc: "Geographic coordinates in degrees.".into(),
            },
            ShapeDecl {
                name: "MapBounds".into(),
                fields: vec![
                    field("north", latitude.clone()),
                    field("south", latitude),
                    field("east", longitude.clone()),
                    field("west", longitude),
                ],
                doc:
                    "The east longitude is smaller than the west longitude across the antimeridian."
                        .into(),
            },
            ShapeDecl {
                name: "MapRegion".into(),
                fields: vec![
                    center.clone(),
                    zoom.clone(),
                    field("bounds", named("MapBounds")),
                ],
                doc: "Settled camera and visible bounds.".into(),
            },
        ],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "core".into(),
            link_unit: "exact_pkg_maps_mapkit".into(),
            shared_rust_core: None,
            host_services: vec![],
            grants: vec![],
            contributions: apple
                .into_iter()
                .map(|target| BundleContribution::AdapterSources {
                    target,
                    paths: vec!["swift/MapProvider.swift".into()],
                })
                .collect(),
            required_config_keys: vec![],
            doc: "MapKit view.".into(),
        }],
        providers: vec![ProviderDecl {
            name: PROVIDER.into(),
            default_for_targets: apple.to_vec(),
            targets: Target::ALL.into_iter().map(target_support).collect(),
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![],
        published_values: vec![],
        streams: vec![],
        views: vec![ViewDecl {
            name: "Map".into(),
            slice: "core".into(),
            props: vec![center, zoom],
            commands: vec![],
            events: vec![ViewEventDecl {
                name: EVENT.into(),
                payload: named("MapRegion"),
                doc: "Reports the viewport after a move settles.".into(),
            }],
            grants: vec![],
            doc: "A pan and zoom map.".into(),
        }],
        activation_roots: vec![],
    }
}
