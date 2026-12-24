//! Project committed border boxes into explicitly requested resource fields.
use super::*;
use exact_core::layout_seam::driver::ViewReport;
use exact_core::scene_delta::{ReaderProjection, StringProperty};
use exact_core_data::viewport::project_record;
use exact_plan::{ResourcesRow, TypeKind, TypesId};

mod chain;
pub use chain::{NativeBand, NativeReport, NativeSnapshot, ReservedRegion};

pub(super) type PendingViews = BTreeMap<SlotId, ViewReport>;

pub(crate) type Project = fn(&Plan, &ResourcesRow, Option<&Reading>) -> Option<Value>;

#[derive(Default, Clone, PartialEq)]
pub(crate) struct Reading {
    chain: Option<alloc::rc::Rc<[NativeBand]>>,
    reserved: Option<alloc::rc::Rc<[ReservedRegion]>>,
    auxiliary: Option<alloc::rc::Rc<[[f32; 4]; 2]>>,
    frame: Option<[f64; 4]>,
    owner_size: Option<[i32; 2]>,
    safe: Option<[i32; 4]>,
    safe_corners: Option<[i32; 4]>,
    regions: Option<[[i32; 4]; 4]>,
    minimum: Option<[i32; 4]>,
    keyboard: Option<Keyboard>,
    scroll: Option<ScrollValues>,
    guide: Option<[i32; 4]>,
    vertical_bar_edge: u8,
    sidebar_available: u8,
    bar: Option<[i32; 4]>,
    generation: u64,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Keyboard {
    occupancy: [i32; 4],
    docked: bool,
    bottom: i32,
    guide: Option<[f64; 4]>,
    followed: Option<[i32; 4]>,
    tracking: Option<[u8; 2]>,
}

impl Keyboard {
    fn follow(&mut self, owner: &NativeBand, [x, y, w, h]: [f64; 4]) {
        let rect = owner.keyboard_frame.map(f64::from);
        self.guide = Some(match owner.keyboard_kind {
            1 => [x, y + h, w, 0.],
            2 | 3 => rect,
            _ => return,
        });
        self.docked = owner.keyboard_kind == 2;
        self.tracking =
            (owner.keyboard_tracking != 0).then_some([owner.keyboard_near, owner.keyboard_away]);
        self.followed = Some(match owner.keyboard_kind {
            2 => [0, 0, self.bottom, 0],
            3 => floating_overlap([x, y, w, h], rect),
            _ => [0; 4],
        });
    }
}

// A floating keyboard can enter through two adjacent edges. Covering a
// whole axis enters from neither side of that axis.
fn floating_overlap([x, y, w, h]: [f64; 4], [kx, ky, kw, kh]: [f64; 4]) -> [i32; 4] {
    if w <= 0. || h <= 0. || x >= kx + kw || y >= ky + kh || kx >= x + w || ky >= y + h {
        return [0; 4];
    }
    let axis = |start: f64, end: f64, low: f64, high: f64| {
        let units = |n: f64| (n * 64. + 0.5) as i32;
        match (low <= start, high >= end) {
            (true, false) => [units(high - start), 0],
            (false, true) => [0, units(end - low)],
            _ => [0, 0],
        }
    };
    let [left, right] = axis(x, x + w, kx, kx + kw);
    let [top, bottom] = axis(y, y + h, ky, ky + kh);
    [top, right, bottom, left]
}

fn named_fields(plan: &Plan, ty: TypesId) -> impl Iterator<Item = (&str, TypesId)> {
    plan.type_(ty).fields.iter().map(|id| {
        let field = plan.field(id);
        (plan.str(field.name), field.ty)
    })
}

// The same order indexes a local report and the family bits above the two flags.
fn view_region(name: &str) -> Option<usize> {
    match name {
        "layoutMargins" => Some(0),
        "layoutMarginsCorners" => Some(1),
        "readableContent" => Some(2),
        "readableContentCorners" => Some(3),
        _ => None,
    }
}

// Only a mounted view knows its own margins and readable layout guide.
// Keep these observations separate from controller-based layout inputs.
fn measurement_fields(plan: &Plan, row: &ResourcesRow, family: &str) -> u8 {
    if plan.str(row.source) != "exactGeometry" {
        return 0;
    }
    let Some(ty) = named_fields(plan, row.ty)
        .find(|&(name, _)| name == family)
        .and_then(|(_, ty)| plan.type_(ty).elem)
    else {
        return 0;
    };
    let origin = |guide| {
        named_fields(plan, guide).fold(0u8, |axes, (axis, _)| {
            axes | match axis {
                "x" => 1,
                "y" => 2,
                _ => 0,
            }
        })
    };
    named_fields(plan, ty).fold(0, |mask, (name, ty)| {
        mask | match name {
            "adjustedContentInset" => 1,
            "readableContentGuide" => 2,
            "frameLayoutGuide" => 2 | (origin(ty) << 3),
            "contentLayoutGuide" => 4 | (origin(ty) << 5),
            _ => view_region(name).map_or(0, |index| 1 | (4 << index)),
        }
    })
}

pub fn geometry_hierarchy(plan: &Plan) -> bool {
    plan.resources
        .iter()
        .any(|row| plan.str(row.source) == "exactNativeChain")
}

pub fn geometry_view(plan: &Plan) -> bool {
    plan.resources
        .iter()
        .any(|row| measurement_fields(plan, row, "observations") != 0)
}

fn wants(plan: &Plan, row: &ResourcesRow, group: &str, name: &str) -> bool {
    plan.str(row.source) == "exactGeometry"
        && named_fields(plan, row.ty).any(|(family, ty)| {
            family == group
                && plan
                    .type_(ty)
                    .elem
                    .is_some_and(|t| plan.field_index(t, name).is_some())
        })
}

fn any_wants(plan: &Plan, group: &str, name: &str) -> bool {
    plan.resources
        .iter()
        .any(|row| wants(plan, row, group, name))
}

/// Select edge observation and sidebar availability independently.
pub fn geometry_chrome(plan: &Plan) -> (bool, bool) {
    (
        any_wants(plan, "chrome", "verticalBarEdge"),
        any_wants(plan, "chrome", "sidebarAvailable"),
    )
}

const AREAS: [&str; 2] = ["auxiliaryTopLeftArea", "auxiliaryTopRightArea"];

pub fn geometry_auxiliary(plan: &Plan) -> bool {
    AREAS.iter().any(|name| any_wants(plan, "chrome", name))
}

pub fn geometry_bar(plan: &Plan) -> bool {
    any_wants(plan, "observations", "bar")
}

pub fn geometry_keyboard_tracking(plan: &Plan) -> bool {
    any_wants(plan, "keyboard", "near") || any_wants(plan, "keyboard", "away")
}

fn wants_guide(plan: &Plan, row: &ResourcesRow) -> bool {
    ["guide", "docked", "near", "away"]
        .into_iter()
        .any(|k| wants(plan, row, "keyboard", k))
        || wants(plan, row, "observations", "keyboardUndocked")
}

pub fn geometry_keyboard_guide(plan: &Plan) -> bool {
    plan.resources.iter().any(|row| wants_guide(plan, row))
}

pub fn reads_resource(plan: &Plan, source: &str, names: &[&str]) -> bool {
    plan.resources.iter().any(|row| {
        plan.str(row.source) == source
            && named_fields(plan, row.ty).any(|(name, _)| names.contains(&name))
    })
}

#[derive(Default)]
pub struct GeometryInsets {
    pub reserved: bool,
    pub observations: bool,
    pub regions: bool,
}

/// Corner insets and view regions need more than the controller's four edges.
pub fn geometry_insets(plan: &Plan) -> GeometryInsets {
    let mut reads = GeometryInsets::default();
    for row in plan
        .resources
        .iter()
        .filter(|row| plan.str(row.source) == "exactGeometry")
    {
        for (name, ty) in named_fields(plan, row.ty) {
            match name {
                "regions" => reads.reserved = true,
                "observations" => {
                    reads.observations = true;
                    reads.regions |= plan.type_(ty).elem.is_some_and(|id| {
                        named_fields(plan, id).any(|(name, _)| {
                            name == "safeAreaCorners" || view_region(name).is_some()
                        })
                    });
                }
                _ => {}
            }
        }
    }
    reads
}

/// A keyboard read can be the only reason to sample a mounted controller.
pub fn geometry_keyboard(plan: &Plan) -> bool {
    reads_resource(plan, "exactGeometry", &["keyboard"])
        || any_wants(plan, "observations", "keyboard")
        || any_wants(plan, "observations", "keyboardUndocked")
}

// Admission checks all nested types once. During publication an unavailable
// family needs no temporary record, even for a large requested shape.
#[derive(Clone, Copy)]
struct Projection<'a> {
    plan: &'a Plan,
    checking: bool,
}

impl Projection<'_> {
    fn optional(
        self,
        ty: TypesId,
        available: bool,
        read: impl FnOnce(TypesId) -> Option<Value>,
    ) -> Option<Value> {
        if !available && !self.checking {
            return Some(Value::NONE);
        }
        let row = self.plan.type_(ty);
        let inner = (row.kind == TypeKind::Option)
            .then_some(row.elem)
            .flatten()?;
        self.wrap(inner, available, read(inner)?)
    }

    // All optional fields share one validation and allocation path.
    #[inline(never)]
    fn wrap(self, inner: TypesId, available: bool, value: Value) -> Option<Value> {
        if available {
            Some(Value::some(value))
        } else {
            value.conforms(self.plan, inner).then_some(Value::NONE)
        }
    }
}

#[inline(never)]
fn numbers<const N: usize>(
    plan: &Plan,
    ty: TypesId,
    names: [&str; N],
    values: [f64; N],
) -> Option<Value> {
    project_record::<4>(plan, ty, |name, _| {
        let i = names.iter().position(|&key| key == name)?;
        Some(Value::Number(values[i]))
    })
}

fn points(units: i32) -> f64 {
    f64::from(units) / 64.
}

const AXES: [&str; 4] = ["x", "y", "width", "height"];
const EDGES: [&str; 4] = ["top", "right", "bottom", "left"];

fn keyboard(fields: Projection<'_>, ty: TypesId, keys: Option<Keyboard>) -> Option<Value> {
    let p = fields.plan;
    fields.optional(ty, keys.is_some(), |inner| {
        let (rect, guide, tracking) = (
            keys.map_or([0; 4], |k| k.occupancy),
            keys.and_then(|k| k.guide),
            keys.and_then(|k| k.tracking),
        );
        project_record::<4>(p, inner, |name, field| match name {
            "docked" => fields.optional(field, true, |_| {
                Some(Value::Bool(keys.is_some_and(|k| k.docked)))
            }),
            "guide" => fields.optional(field, guide.is_some(), |t| {
                numbers(p, t, AXES, guide.unwrap_or_default())
            }),
            "occupancy" => fields.optional(field, true, |t| numbers(p, t, AXES, rect.map(points))),
            "near" | "away" => fields.optional(field, tracking.is_some(), |t| {
                let mask = tracking.unwrap_or_default()[usize::from(name == "away")];
                project_record::<4>(p, t, |edge, _| {
                    let i = EDGES.iter().position(|&key| key == edge)?;
                    Some(Value::Bool(mask & (1 << i) != 0))
                })
            }),
            _ => None,
        })
    })
}

pub(crate) fn project(plan: &Plan, row: &ResourcesRow, reading: Option<&Reading>) -> Option<Value> {
    let fields = Projection {
        plan,
        checking: reading.is_none(),
    };
    let empty = Reading::default();
    let reading = reading.unwrap_or(&empty);
    let ty = row.ty;
    if plan.str(row.source) == "exactNativeChain" {
        return chain::project(fields, ty, reading);
    }
    let available = reading.frame.is_some();
    let frame = reading.frame.unwrap_or_default();
    project_record::<4>(plan, ty, |name, ty| match name {
        "available" => Some(Value::Bool(available)),
        "generation" => Some(Value::Number(reading.generation as f64)),
        "frame" => fields.optional(ty, available, |ty| numbers(plan, ty, AXES, frame)),
        "size" => fields.optional(ty, available, |ty| {
            numbers(plan, ty, ["width", "height"], [frame[2], frame[3]])
        }),
        "regions" => chain::reserved(fields, ty, reading),
        "ownerSize" => fields.optional(ty, reading.owner_size.is_some(), |ty| {
            let size = reading.owner_size.unwrap_or_default();
            numbers(plan, ty, ["width", "height"], size.map(points))
        }),
        "observations" => fields.optional(ty, available, |inner| {
            project_record::<4>(plan, inner, |family, edges| {
                let band = match family {
                    "safeArea" => reading.safe,
                    "safeAreaCorners" => reading.safe_corners,
                    "systemMinimumLayoutMargins" => reading.minimum,
                    "keyboard" => reading.keyboard.map(|k| [0, 0, k.bottom, 0]),
                    "readableContentGuide" => reading.guide,
                    "keyboardUndocked" => reading.keyboard.and_then(|k| k.followed),
                    "bar" => reading.bar,
                    _ => {
                        let index = view_region(family)?;
                        reading.regions.map(|r| r[index])
                    }
                };
                fields.optional(edges, band.is_some(), |ty| {
                    numbers(plan, ty, EDGES, band.unwrap_or_default().map(points))
                })
            })
        }),
        "keyboard" => keyboard(fields, ty, reading.keyboard),
        "scroll" => fields.optional(ty, reading.scroll.is_some(), |ty| {
            let [insets, frame, content] = reading.scroll.unwrap_or_default();
            project_record::<4>(plan, ty, |field, ty| {
                let (keys, values) = match field {
                    "adjustedContentInset" => (EDGES, insets),
                    "frameLayoutGuide" => (AXES, frame),
                    "contentLayoutGuide" => (AXES, content),
                    _ => return None,
                };
                numbers(plan, ty, keys, values.map(f64::from))
            })
        }),
        "chrome" => fields.optional(
            ty,
            reading.vertical_bar_edge != 0
                || reading.sidebar_available != 0
                || reading.auxiliary.is_some(),
            |ty| {
                let edges = ["", "unspecified", "leading", "trailing"];
                project_record::<4>(plan, ty, |field, ty| match field {
                    "verticalBarEdge" => {
                        fields.optional(ty, reading.vertical_bar_edge != 0, |_| {
                            Some(Value::str(edges.get(reading.vertical_bar_edge as usize)?))
                        })
                    }
                    name if AREAS.contains(&name) => {
                        fields.optional(ty, reading.auxiliary.is_some(), |ty| {
                            let areas = reading.auxiliary.as_deref().copied().unwrap_or_default();
                            let rect = areas[usize::from(name == AREAS[1])];
                            numbers(plan, ty, AXES, rect.map(f64::from))
                        })
                    }
                    "overscan" => fields.optional(ty, false, |_| Some(Value::str(""))),
                    "sidebarAvailable" => {
                        fields.optional(ty, reading.sidebar_available != 0, |_| {
                            Some(Value::Bool(reading.sidebar_available == 2))
                        })
                    }
                    _ => None,
                })
            },
        ),
        _ => None,
    })
}

pub(crate) fn checked(plan: &Plan, row: &ResourcesRow, project: Option<Project>) -> Option<Value> {
    if !row.each.is_empty()
        || row.keep
        || row.initial.len != 0
        || row.placeholder_value.len != 0
        || exact_core_data::host_facts::literal_target(plan, row)?.is_empty()
    {
        return None;
    }
    project?(plan, row, None)
}

#[derive(Clone, Copy, PartialEq)]
struct ViewMeasurement {
    slot: SlotId,
    generation: u32,
    regions: Option<[[i32; 4]; 4]>,
    guide: Option<[i32; 4]>,
}

// One native measurement per literal id across all readers of a family.
struct Request<T> {
    first: usize,
    fields: u8,
    measured: Option<T>,
}

fn target_name(plan: &Plan, index: usize) -> &str {
    exact_core_data::host_facts::literal_target(plan, &plan.resources[index]).unwrap()
}

fn request<'a, T>(
    plan: &'a Plan,
    row: &ResourcesRow,
    index: usize,
    family: &str,
    targets: &mut BTreeMap<&'a str, usize>,
    requests: &mut Vec<Request<T>>,
) -> Result<Option<usize>, String> {
    let fields = measurement_fields(plan, row, family);
    if fields == 0 {
        return Ok(None);
    }
    let name =
        exact_core_data::host_facts::literal_target(plan, row).ok_or("missing geometry target")?;
    let id = *targets.entry(name).or_insert_with(|| {
        requests.push(Request {
            first: index,
            fields: 0,
            measured: None,
        });
        requests.len() - 1
    });
    requests[id].fields |= fields;
    Ok(Some(id))
}

// The clip adjustment and both guides describe one native layout.
type ScrollValues = [[f32; 4]; 3];

const WANTS_GEN: u8 = 1;
const WANTS_GUIDE: u8 = 2;
const WANTS_EDGE: u8 = 4;
const WANTS_SIDEBAR: u8 = 8;
const WANTS_BAR: u8 = 16;
const WANTS_REGIONS: u8 = 32;
const WANTS_AUXILIARY: u8 = 64;
const WANTS_CHAIN_FIELDS: u8 =
    WANTS_AUXILIARY | WANTS_REGIONS | WANTS_GUIDE | WANTS_EDGE | WANTS_SIDEBAR | WANTS_BAR;

struct Entry {
    view: Option<usize>,
    target: Option<SlotId>,
    scroll: Option<usize>,
    flags: u8,
    reading: Reading,
    answer: Value,
}

pub(super) struct Samples {
    project: Project,
    safe: bool,
    keyboard: bool,
    chain: bool,
    hierarchy: bool,
    entries: Vec<(usize, Entry)>,
    views: Vec<Request<ViewMeasurement>>,
    scrolls: Vec<Request<(SlotId, u32, ScrollValues)>>,
    view_targets: BTreeMap<SlotId, usize>,
    scroll_targets: BTreeMap<SlotId, usize>,
    generation: u64,
}

impl Samples {
    pub(super) fn new(plan: &Plan, project: Option<Project>) -> Result<Option<Box<Self>>, String> {
        let Some(project) = project else {
            return Ok(None);
        };
        let (mut entries, mut views, mut scrolls) = (Vec::new(), Vec::new(), Vec::new());
        let (mut requests, mut ports) = (BTreeMap::new(), BTreeMap::new());
        let (mut safe, mut chain, mut hierarchy) = (false, false, false);
        for (index, row) in plan.resources.iter().enumerate() {
            if !matches!(plan.str(row.source), "exactGeometry" | "exactNativeChain") {
                continue;
            }
            let flags = u8::from(plan.field_index(row.ty, "generation").is_some()) * WANTS_GEN
                | u8::from(wants_guide(plan, row)) * WANTS_GUIDE
                | u8::from(AREAS.iter().any(|name| wants(plan, row, "chrome", name)))
                    * WANTS_AUXILIARY
                | u8::from(wants(plan, row, "chrome", "verticalBarEdge")) * WANTS_EDGE
                | u8::from(wants(plan, row, "chrome", "sidebarAvailable")) * WANTS_SIDEBAR
                | u8::from(wants(plan, row, "observations", "bar")) * WANTS_BAR
                | u8::from(plan.field_index(row.ty, "regions").is_some()) * WANTS_REGIONS;
            hierarchy |= plan.str(row.source) == "exactNativeChain";
            chain |= flags & WANTS_CHAIN_FIELDS != 0;
            safe |= plan.field_index(row.ty, "observations").is_some();
            let answer =
                project(plan, row, Some(&Reading::default())).ok_or("invalid geometry shape")?;
            entries.push((
                index,
                Entry {
                    target: None,
                    view: request(plan, row, index, "observations", &mut requests, &mut views)?,
                    scroll: request(plan, row, index, "scroll", &mut ports, &mut scrolls)?,
                    flags,
                    reading: Reading::default(),
                    answer,
                },
            ));
        }
        Ok((!entries.is_empty()).then(|| {
            Box::new(Self {
                project,
                entries,
                views,
                scrolls,
                view_targets: BTreeMap::new(),
                scroll_targets: BTreeMap::new(),
                safe,
                keyboard: geometry_keyboard(plan),
                chain: hierarchy || chain,
                hierarchy,
                generation: 0,
            })
        }))
    }

    fn entry(&self, index: usize) -> Option<&Entry> {
        let pos = self
            .entries
            .binary_search_by_key(&index, |&(i, _)| i)
            .ok()?;
        Some(&self.entries[pos].1)
    }

    pub(super) fn answer(&self, index: usize) -> Option<Value> {
        self.entry(index).map(|entry| entry.answer.clone())
    }
}

fn slot_matches(reader: &ReaderProjection, slot: SlotId, name: &str) -> bool {
    reader
        .get(slot)
        .and_then(|row| row.properties.string(StringProperty::Id))
        .is_some_and(|text| text.with_str(|value| value == name))
}

// Reuse mounted slots only while their generation and element id still match.
// Resolve all missing targets in one pass, including two shapes reading the same box.
fn targets<'a>(
    plan: &'a Plan,
    reader: &ReaderProjection,
    samples: &Samples,
) -> Option<BTreeMap<&'a str, Option<SlotId>>> {
    if samples.entries.iter().all(|&(index, ref entry)| {
        entry
            .target
            .is_some_and(|id| slot_matches(reader, id, target_name(plan, index)))
    }) {
        return None;
    }
    let (mut ids, mut missing) = (BTreeMap::new(), 0usize);
    for &(index, ref entry) in &samples.entries {
        let name = target_name(plan, index);
        ids.entry(name).or_insert_with(|| {
            let slot = entry.target.filter(|&id| slot_matches(reader, id, name));
            missing += usize::from(slot.is_none());
            slot
        });
    }
    for index in 0..reader.len() {
        if missing == 0 {
            break;
        }
        let Some(row) = reader.node_at(index) else {
            continue;
        };
        if let Some(id) = row.properties.string(StringProperty::Id) {
            id.with_str(|name| {
                if let Some(slot @ None) = ids.get_mut(name) {
                    *slot = Some(row.id);
                    missing -= 1;
                }
            });
        }
    }
    Some(ids)
}

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    fn geometry_samples(&self) -> Option<&Samples> {
        self.state.as_ref()?.geometry.as_deref()
    }

    pub fn reads_geometry(&self) -> bool {
        DATA && self.geometry_samples().is_some()
    }

    pub fn reads_native_chain(&self) -> bool {
        DATA && self.geometry_samples().is_some_and(|g| g.chain)
    }

    pub fn reads_native_hierarchy(&self) -> bool {
        DATA && self.geometry_samples().is_some_and(|g| g.hierarchy)
    }

    pub fn reads_keyboard_geometry(&self) -> bool {
        DATA && self.geometry_samples().is_some_and(|g| g.keyboard)
    }

    pub fn reads_safe_geometry(&self) -> bool {
        DATA && self.geometry_samples().is_some_and(|g| g.safe)
    }

    fn mount_stamp(&self, reader: &ReaderProjection, slot: SlotId) -> Option<u32> {
        let list = if const { SELECT & crate::WINDOWS != 0 } {
            self.style_reader().list_generation(slot)
        } else {
            None
        };
        list.or_else(|| reader.get(slot).map(|node| node.mount_generation))
    }

    fn commit_view_regions(&mut self) -> Result<(), String> {
        let mut pending = self.pending_views.take();
        let Some(views) = self.core.layout_driver().and_then(|d| d.view_regions()) else {
            return Ok(());
        };
        if views.is_empty() || (pending.is_none() && self.window_reader().is_none()) {
            return Ok(());
        }
        let reader = self.reader();
        if let Some(reports) = pending.as_mut() {
            reports.retain(|&slot, report| {
                views.contains_key(&slot)
                    && self.mount_stamp(&reader, slot) == Some(report.generation)
            });
        }
        // A collection can reuse a slot for a different mounted view.
        if self.window_reader().is_some() {
            for (&slot, view) in views {
                if view.measured.is_some()
                    && self.mount_stamp(&reader, slot) != Some(view.generation)
                {
                    pending
                        .get_or_insert_with(Default::default)
                        .entry(slot)
                        .or_default();
                }
            }
        }
        let Some(reports) = pending.filter(|p| !p.is_empty()) else {
            return Ok(());
        };
        self.core
            .turn(|turn| {
                for (slot, report) in *reports {
                    turn.set_view_regions(slot, report)?;
                }
                Ok(())
            })
            .map_err(|e| format!("view region commit refused: {e:?}"))
    }

    /// Combine readers of the same element before sampling its native view.
    pub fn next_view_target(&self, cursor: &mut usize) -> Option<(SlotId, u8)> {
        // Add each family read by styles to the explicit observations on this view.
        fn requested(fields: u8, edges: u16) -> u8 {
            if edges == 0 {
                return fields;
            }
            let mut mask = fields | 1;
            for family in 0..4 {
                if edges & (0xf << (family * 4)) != 0 {
                    mask |= 4 << family;
                }
            }
            mask
        }
        let resources = self.geometry_samples();
        let views = self.core.layout_driver().and_then(|d| d.view_regions());
        let count = resources.map_or(0, |s| s.views.len());
        if let Some(samples) = resources {
            while let Some(req) = samples.views.get(*cursor) {
                *cursor += 1;
                if let Some(slot) = samples.entry(req.first)?.target {
                    let edges = views.and_then(|v| v.get(&slot)).map_or(0, |r| r.edges);
                    return Some((slot, requested(req.fields, edges)));
                }
            }
        }
        let start = SlotId::initial(u32::try_from(*cursor - count).ok()?);
        for (&slot, reader) in views?.range(start..) {
            *cursor = count + slot.slot as usize + 1;
            if reader.edges != 0 && !resources.is_some_and(|s| s.view_targets.contains_key(&slot)) {
                return Some((slot, requested(0, reader.edges)));
            }
        }
        None
    }

    pub fn set_view_geometry(
        &mut self,
        slot: SlotId,
        generation: u32,
        regions: Option<[[i32; 4]; 5]>,
        guide: Option<[i32; 4]>,
    ) -> bool {
        let local = regions.map(|[_, a, b, c, d]| [a, b, c, d]);
        let mut changed = false;
        if let Some(reader) = self
            .core
            .layout_driver()
            .and_then(|d| d.view_regions())
            .and_then(|views| views.get(&slot))
            .filter(|r| r.edges != 0)
        {
            let pending = self.pending_views.as_ref().and_then(|p| p.get(&slot));
            let (stamp, edges, old) = match pending {
                Some(report) => (report.generation, report.edges, report.bands.as_ref()),
                None => (
                    reader.generation,
                    reader.measured_edges,
                    reader.measured.as_deref(),
                ),
            };
            let missing = reader.edges & !edges != 0;
            if (stamp != generation && old.is_some())
                || (missing && local.is_some())
                || reader.changed(old, local.as_ref())
            {
                let report = ViewReport {
                    generation,
                    edges: if local.is_some() { reader.edges } else { 0 },
                    bands: local,
                };
                self.pending_views
                    .get_or_insert_with(Default::default)
                    .insert(slot, report);
                changed = true;
            }
        }
        let Some(samples) = self.state.as_mut().and_then(|s| s.geometry.as_mut()) else {
            return changed;
        };
        let Some(&index) = samples.view_targets.get(&slot) else {
            return changed;
        };
        let view = &mut samples.views[index];
        let regions = local.filter(|_| view.fields & 1 != 0).map(|mut bands| {
            for (index, band) in bands.iter_mut().enumerate() {
                if view.fields & (4 << index) == 0 {
                    *band = [0; 4];
                }
            }
            bands
        });
        let guide = guide.filter(|_| view.fields & 2 != 0);
        let next = (regions.is_some() || guide.is_some()).then_some(ViewMeasurement {
            slot,
            generation,
            regions,
            guide,
        });
        (core::mem::replace(&mut view.measured, next) != next) || changed
    }

    /// One visit per literal scroll id, even when readers request different fields.
    pub fn next_scroll_target(
        &self,
        cursor: &mut usize,
    ) -> Option<(SlotId, u8, Option<(u32, ScrollValues)>)> {
        let samples = self.geometry_samples()?;
        while let Some(request) = samples.scrolls.get(*cursor) {
            *cursor += 1;
            if let Some(slot) = samples.entry(request.first)?.target {
                let prior = request.measured.and_then(|(target, generation, values)| {
                    (target == slot).then_some((generation, values))
                });
                return Some((slot, request.fields, prior));
            }
        }
        None
    }

    pub fn set_scroll_geometry(
        &mut self,
        slot: SlotId,
        generation: u32,
        values: Option<ScrollValues>,
    ) -> bool {
        let Some(samples) = self.state.as_mut().and_then(|s| s.geometry.as_mut()) else {
            return false;
        };
        let Some(&index) = samples.scroll_targets.get(&slot) else {
            return false;
        };
        let req = &mut samples.scrolls[index];
        let next = values.map(|mut rows| {
            for (i, row) in rows.iter_mut().enumerate() {
                if req.fields & (1 << i) == 0 {
                    *row = [0.; 4];
                }
            }
            for (row, shift) in rows[1..].iter_mut().zip([3, 5]) {
                let axes = req.fields >> shift;
                if axes & 1 == 0 {
                    row[0] = 0.;
                }
                if axes & 2 == 0 {
                    row[1] = 0.;
                }
            }
            (slot, generation, rows)
        });
        core::mem::replace(&mut req.measured, next) != next
    }

    fn read_box(&self, slot: SlotId, document: Option<OwnerBlock>) -> Option<Reading> {
        let frame = self.owner_frame(slot, document)?;
        let [x, y, width, height] = frame.rect;
        let clip = |o: OwnerBlock, b| {
            if frame.consumed {
                [0; 4]
            } else {
                o.overlap_with(b, x, y, width, height)
            }
        };
        let regions = frame
            .owner
            .and_then(|o| o.regions.map(|bs| bs.map(|b| clip(o, b))));
        Some(Reading {
            frame: Some(frame.rect.map(|v| v as f64 / 64.)),
            owner_size: frame.owner.map(|o| [o.size.width, o.size.height]),
            safe: frame.safe,
            minimum: frame
                .owner
                .and_then(|o| o.minimum_margins.map(|[l, r]| clip(o, [0, r, 0, l]))),
            keyboard: frame.owner.and_then(|o| {
                let depth = o.keyboard?;
                Some(Keyboard {
                    docked: depth > 0,
                    occupancy: [0, o.size.height - depth, o.size.width, depth],
                    bottom: clip(o, [0, 0, depth, 0])[2],
                    ..Keyboard::default()
                })
            }),
            safe_corners: regions.map(|[corners, ..]| corners),
            regions: regions.map(|[_, a, b, c, d]| [a, b, c, d]),
            ..Reading::default()
        })
    }

    /// Settle geometry after the producing commit, before freezing the next scene.
    /// Changes to the generation alone never demand a new answer.
    pub fn prepare_geometry(
        &mut self,
        host: &mut exact_core::HostPublication,
        environment: impl FnOnce() -> (
            exact_core::layout_seam::LayoutEnv,
            Option<NativeSnapshot>,
            bool,
        ),
    ) -> Result<(), String> {
        if !host.dirty() || host.in_flight() {
            return Ok(());
        }
        // A single native layout can report several views. Commit them together
        // before projecting geometry, even for a plan without data resources.
        self.commit_view_regions()?;
        if !DATA || !self.reads_geometry() {
            return Ok(());
        }
        let (env, bands, measured_keyboard) = environment();
        let mut document =
            OwnerBlock::from_points(env.viewport[0], env.viewport[1], env.safe_area, true);
        if let Some(owner) = &mut document {
            owner.regions = env.regions.units();
            owner.keyboard = measured_keyboard.then(|| {
                ((f64::from(env.keyboard_height - env.keyboard_gap) * 64. + 0.5) as i32)
                    .clamp(0, owner.size.height)
            });
        }
        for turn in 0..=8 {
            let state = self.state.as_ref().unwrap();
            let samples = state.geometry.as_ref().unwrap();
            let reader = self.reader();
            let ids = targets(&self.plan, &reader, samples);
            let generation = reader.epoch().max(samples.generation + 1);
            let mut updates = Vec::new();
            for (pos, &(index, ref entry)) in samples.entries.iter().enumerate() {
                let row = &self.plan.resources[index];
                let target = ids
                    .as_ref()
                    .map_or(entry.target, |ids| ids[target_name(&self.plan, index)]);
                let chain = || target.and_then(|id| self.native_chain(id, bands.as_ref()));
                let mut reading = if self.plan.str(row.source) == "exactNativeChain" {
                    Reading {
                        chain: chain().map(|c| c.bands.clone()),
                        ..Reading::default()
                    }
                } else {
                    target
                        .and_then(|id| self.read_box(id, document))
                        .unwrap_or_default()
                };
                if let Some(frame) = reading
                    .frame
                    .filter(|_| entry.flags & WANTS_CHAIN_FIELDS != 0)
                {
                    let sample = chain();
                    if entry.flags & WANTS_AUXILIARY != 0 {
                        reading.auxiliary = sample.and_then(|c| c.auxiliary.clone());
                    }
                    if entry.flags & WANTS_REGIONS != 0 {
                        reading.reserved = sample.and_then(|c| c.reserved.clone());
                    }
                    if let Some(owner) = sample.and_then(|c| c.bands.first().copied()) {
                        if entry.flags & WANTS_GUIDE != 0 {
                            if let Some(keys) = &mut reading.keyboard {
                                keys.follow(&owner, frame);
                            }
                        }
                        if entry.flags & WANTS_BAR != 0 {
                            reading.bar = owner.bar_widths().map(|[l, r]| [0, r, 0, l]);
                        }
                        if entry.flags & WANTS_EDGE != 0 {
                            reading.vertical_bar_edge = owner.vertical_bar_edge;
                        }
                        if entry.flags & WANTS_SIDEBAR != 0 {
                            reading.sidebar_available = owner.sidebar_available;
                        }
                    }
                }
                // A recycled row can retain its slot while changing mount generation.
                let current = |generation: u32| {
                    target.is_some_and(|slot| {
                        entry.target == target
                            && reading.frame.is_some()
                            && self.mount_stamp(&reader, slot) == Some(generation)
                    })
                };
                if let Some(v) = entry
                    .view
                    .and_then(|i| samples.views[i].measured.as_ref())
                    .filter(|v| target == Some(v.slot) && current(v.generation))
                {
                    reading.guide = v.guide;
                    reading.regions = v.regions.or(reading.regions);
                }
                reading.scroll = entry
                    .scroll
                    .and_then(|i| samples.scrolls[i].measured)
                    .filter(|(slot, generation, _)| Some(*slot) == target && current(*generation))
                    .map(|(_, _, values)| values);
                reading.generation = entry.reading.generation;
                let project = |r: &Reading| {
                    (samples.project)(&self.plan, row, Some(r)).expect("admitted geometry")
                };
                let reused = if entry.target == target {
                    if reading == entry.reading {
                        continue;
                    }
                    let projected = project(&reading);
                    if projected == entry.answer {
                        continue;
                    }
                    (entry.flags & WANTS_GEN == 0).then_some(projected)
                } else {
                    None
                };
                reading.generation = generation;
                let answer = reused.unwrap_or_else(|| project(&reading));
                updates.push((pos, index, target, reading, answer));
            }
            if updates.is_empty() {
                break;
            }
            if turn == 8 {
                #[cfg(debug_assertions)]
                self.journal.push("geometry-feedback".into());
                break;
            }
            let demands = updates
                .iter()
                .map(|&(_, i, ..)| (i, Demand::Refresh))
                .collect();
            let swap = |state: &mut State,
                        updates: &mut Vec<(usize, usize, Option<SlotId>, Reading, Value)>| {
                let entries = &mut state.geometry.as_mut().unwrap().entries;
                for (pos, _, target, reading, answer) in updates {
                    let e = &mut entries[*pos].1;
                    core::mem::swap(&mut e.target, target);
                    core::mem::swap(&mut e.reading, reading);
                    core::mem::swap(&mut e.answer, answer);
                }
            };
            swap(self.state.as_mut().unwrap(), &mut updates);
            let build = |_: &Plan, _: &State| {
                Ok(ActionIntents {
                    demands,
                    ..Default::default()
                })
            };
            if let Err(error) = self.settle(&Default::default(), build, |_, _| Ok(())) {
                swap(self.state.as_mut().unwrap(), &mut updates);
                return Err(format!("geometry commit refused: {error:?}"));
            }
            let samples = self.state.as_mut().unwrap().geometry.as_mut().unwrap();
            for (pos, index, prior_target, _, _) in updates {
                let entry = &samples.entries[pos].1;
                let (target, scroll, view) = (entry.target, entry.scroll, entry.view);
                if prior_target == target {
                    continue;
                }
                // A different reader can already own the old slot after a swap.
                let rebind = |targets: &mut BTreeMap<SlotId, usize>, id| {
                    if let Some(old) = prior_target.filter(|o| targets.get(o) == Some(&id)) {
                        targets.remove(&old);
                    }
                    if let Some(slot) = target {
                        targets.insert(slot, id);
                    }
                };
                if let Some(id) = scroll.filter(|&i| samples.scrolls[i].first == index) {
                    samples.scrolls[id].measured = None;
                    rebind(&mut samples.scroll_targets, id);
                }
                if let Some(id) = view.filter(|&i| samples.views[i].first == index) {
                    samples.views[id].measured = None;
                    rebind(&mut samples.view_targets, id);
                }
            }
            samples.generation = generation;
        }
        Ok(())
    }
}
