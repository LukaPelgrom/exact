//! Synchronous viewport resources observe the destination record at the host's sample.
use super::{Plan, TypeKind, TypesId, Value};
use alloc::vec::Vec;
use exact_core::layout_seam::{LayoutEnv, SegmentRect, ViewportFold};
use exact_plan::Items;

/// Complete host viewport sample observed synchronously by `exactViewport()`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub points: [f32; 2],
    pub safe_area: [f32; 4],
    pub keyboard_height: f32,
    pub preferences: u32,
    pub fold: ViewportFold,
    /// Only iOS maps the host body font to a Dynamic Type category.
    pub ios_accessibility_text_size: Option<bool>,
}

impl Default for Sample {
    fn default() -> Self {
        Self::from_points([0.0, 0.0])
    }
}

impl Sample {
    pub fn with_host_body(mut self, ios: bool, points: f32) -> Self {
        // The first accessibility category uses a 28 point preferred body font.
        self.ios_accessibility_text_size = ios.then_some(points >= 28.);
        self
    }

    pub fn resize(&mut self, next: Self, host: f32) -> Option<Self> {
        let next = next.with_host_body(self.ios_accessibility_text_size.is_some(), host);
        (*self != next).then(|| core::mem::replace(self, next))
    }

    pub const fn from_points(points: [f32; 2]) -> Self {
        Self {
            points,
            safe_area: [0.0; 4],
            keyboard_height: 0.0,
            preferences: 0,
            fold: ViewportFold::continuous(),
            ios_accessibility_text_size: None,
        }
    }

    pub const fn from_env(env: &LayoutEnv) -> Self {
        Self {
            points: env.viewport,
            safe_area: env.safe_area,
            keyboard_height: env.keyboard_height,
            preferences: 0,
            fold: env.fold,
            ios_accessibility_text_size: None,
        }
    }
}

pub type Project = fn(&Plan, TypesId, &Sample) -> Option<Value>;

pub(crate) fn collect_record<const N: usize>(
    fields: exact_plan::FieldsRange,
    mut build: impl FnMut(exact_plan::FieldsId) -> Option<Value>,
) -> Option<Value> {
    let count = fields.len as usize;
    // Without a scratch array, small records move straight into shared storage.
    if N == 0 && count <= 4 {
        let mut indices = fields.iter();
        let mut next = || build(indices.next()?);
        return Some(Value::Record(match count {
            0 => Items::default(),
            1 => [next()?].into(),
            2 => [next()?, next()?].into(),
            3 => [next()?, next()?, next()?].into(),
            _ => [next()?, next()?, next()?, next()?].into(),
        }));
    }
    if count <= N {
        let mut stack = [const { Value::Unit }; N];
        for (slot, index) in stack.iter_mut().zip(fields.iter()) {
            *slot = build(index)?;
        }
        return Some(Value::Record(Items::from(&stack[..count])));
    }
    let mut out = Vec::with_capacity(count);
    for index in fields.iter() {
        out.push(build(index)?);
    }
    Some(Value::record(out))
}

/// Read and validate a record in declaration order. `N` bounds stack scratch.
/// With zero scratch, up to four fields move directly into shared storage.
pub fn project_record<const N: usize>(
    plan: &Plan,
    ty: TypesId,
    mut read: impl FnMut(&str, TypesId) -> Option<Value>,
) -> Option<Value> {
    let record = plan.type_(ty);
    let members = (record.kind == TypeKind::Record).then_some(record.fields)?;
    collect_record::<N>(members, |index| {
        let field = plan.field(index);
        read(plan.str(field.name), field.ty).filter(|v| v.conforms(plan, field.ty))
    })
}

fn project_segment(plan: &Plan, ty: TypesId, seg: SegmentRect) -> Option<Value> {
    project_record::<4>(plan, ty, |name, _| {
        Some(match name {
            "x" => Value::Number(f64::from(seg.x)),
            "y" => Value::Number(f64::from(seg.y)),
            "width" => Value::Number(f64::from(seg.width)),
            "height" => Value::Number(f64::from(seg.height)),
            _ => return None,
        })
    })
}

fn project_segments(plan: &Plan, list_ty: TypesId, fold: &ViewportFold) -> Option<Value> {
    let list = plan.type_(list_ty);
    if list.kind != TypeKind::List {
        return None;
    }
    let elem = list.elem?;
    let active = fold.active_segments();
    if plan.list_length_violation(list_ty, active.len()).is_some() {
        return None;
    }
    let mut stack = [const { Value::Unit }; 4];
    for (slot, &seg) in stack.iter_mut().zip(active.iter()) {
        *slot = project_segment(plan, elem, seg)?;
    }
    Some(Value::List(Items::from(&stack[..active.len()])))
}

pub fn project(plan: &Plan, ty: TypesId, sample: &Sample) -> Option<Value> {
    let record = plan.type_(ty);
    if record.kind != TypeKind::Record {
        return None;
    }
    let [width, height] = sample.points;
    let [safe_top, safe_right, safe_bottom, safe_left] = sample.safe_area;
    let prefs = sample.preferences as usize;
    let posture = if sample.fold.posture == 1 {
        "folded"
    } else {
        "continuous"
    };
    let display = if cfg!(target_os = "ios") {
        "standalone"
    } else {
        "browser"
    };
    collect_record::<26>(record.fields, |index| {
        let field = plan.field(index);
        let name = plan.str(field.name);
        if name == "segments" {
            return project_segments(plan, field.ty, &sample.fold);
        }
        let value = match name {
            "width" => Value::Number(width.into()),
            "height" => Value::Number(height.into()),
            "devicePixelRatio" => Value::NONE,
            "keyboardHeight" => Value::Number(f64::from(sample.keyboard_height)),
            "safeAreaTop" => Value::Number(f64::from(safe_top)),
            "safeAreaRight" => Value::Number(f64::from(safe_right)),
            "safeAreaBottom" => Value::Number(f64::from(safe_bottom)),
            "safeAreaLeft" => Value::Number(f64::from(safe_left)),
            // Same wire bits as plan analysis's Preferences, without linking
            // the compiler's viewport analysis into a generated product.
            "screenReader" => Value::str(["unknown", "off", "unknown", "on"][(prefs >> 17) & 3]),
            "prefersReducedMotion" => Value::Bool(prefs & 1 != 0),
            "prefersReducedTransparency" => Value::Bool(prefs & 2 != 0),
            "prefersContrast" => {
                Value::str(["no-preference", "more", "less", "custom"][(prefs >> 2) & 3])
            }
            "prefersColorScheme" => Value::str(if prefs & 16 != 0 { "dark" } else { "light" }),
            "colorGamut" => Value::str("srgb"),
            "dynamicRange" => Value::str("standard"),
            "displayMode" => Value::str(display),
            "arrangementAvailable" => Value::Bool(sample.preferences & (1 << 31) != 0),
            "devicePosture" => Value::str(posture),
            "horizontalViewportSegments" => Value::Number(f64::from(sample.fold.cols.max(1))),
            "verticalViewportSegments" => Value::Number(f64::from(sample.fold.rows.max(1))),
            "pointer" => Value::str("fine"),
            "hover" => Value::str("hover"),
            "update" => Value::str("fast"),
            "accessibilityTextSize" => match plan.type_(field.ty).kind {
                TypeKind::Bool => Value::Bool(sample.ios_accessibility_text_size.unwrap_or(false)),
                TypeKind::Number => Value::Number(1.0),
                _ => Value::str("normal"),
            },
            "gpuTier" => Value::str("unknown"),
            _ => return None,
        };
        value.conforms(plan, field.ty).then_some(value)
    })
}
