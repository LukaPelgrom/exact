use super::sites::{selected_layout_kind, BindingKey};
use super::support::{Field, Lower};
use crate::vocab::{NodeType, StyleId as S};
use crate::{Admission, AdmissionHost, AdmissionSite};
use alloc::{boxed::Box, string::String, vec::Vec};
use core::{any::Any, cell};
use exact_core::keyed::{
    instances::Instances,
    schedule::Interval,
    tree::{Node, StyleOf},
};
use exact_core::{CoreFault, SlotId, Turn};
use exact_core_regions::template::{component_scopes, Template};
use exact_plan::{BindingCache, NodesId, Plan, Value};

pub(crate) type RegionStyles<'a> = (&'a crate::StyleUnit, StyleOf<Value>);

pub(crate) type RegionTemplate = fn(
    &Plan,
    Option<RegionStyles<'static>>,
    Option<&'static crate::ColumnLink>,
) -> Result<Template, &'static str>;

/// The admission and mount operations are selected together for regional descriptions.
pub struct DescriptionMargins {
    pub(crate) accepts: fn(&Plan, &exact_plan::NodesRow, &str) -> bool,
    pub(crate) mount: fn(&Plan, &mut Turn<'_>, SlotId, Option<&Value>) -> Result<(), CoreFault>,
}

/// The renderer shares these operations so each region needs only one pointer to them.
pub struct RegionTree {
    pub(super) paragraphs: Option<fn(&Plan, &mut Admission, &mut dyn FnMut(AdmissionSite, &str))>,
    pub attach: fn(&mut Turn<'_>, SlotId) -> Result<(), CoreFault>,
    pub reconcile: fn(
        &mut Turn<'_>,
        SlotId,
        Vec<Node<Value>>,
        &Instances<Value>,
        &mut Instances<Value>,
        Option<&exact_core::keyed::tree::Siblings<Value>>,
        &crate::Repeated<'_>,
        Option<StyleOf<Value>>,
    ) -> Result<(), CoreFault>,
}

/// Keyed renderer operations selected by products with regions.
#[derive(Clone, Copy)]
pub struct RegionLinks {
    /// An authored test has no presenter to place the list or retain its initial rows.
    #[cfg(not(exact_core_product))]
    pub hostless_lists: bool,
    pub shape: crate::RegionShape,
    /// The child interval the plan's outer regions share, which places the marker.
    pub interval: fn(&Plan) -> Option<Interval<NodesId>>,
    pub lower: fn(
        &Plan,
        crate::BodyLink,
        Option<RegionStyles<'static>>,
        Option<&'static crate::ColumnLink>,
        Option<RegionTemplate>,
    ) -> Result<Box<dyn Any>, String>,
    pub tree: &'static RegionTree,
    pub render: crate::RegionRender,
    /// Implied margins for fixed description tags mounted by this region renderer.
    pub descriptions: Option<&'static DescriptionMargins>,
    /// A plan whose regions are all conditional links no kept rows.
    pub kept: Option<crate::KeptLinks>,
}

/// The keyed forest also mounts static siblings between outer regions and their descendants.
pub(crate) fn in_forest(
    p: &Plan,
    span: Option<Interval<NodesId>>,
    mut node: exact_plan::NodesRow,
) -> bool {
    let Some(span) = span else {
        return node.arm.is_some();
    };
    loop {
        if node.arm.is_some() || span.contains(node.parent, node.order) {
            return true;
        }
        let Some(parent) = node.parent else {
            return false;
        };
        node = p.node(parent);
    }
}

/// A computed border also needs the authored edge ordinal to select its reader.
pub(crate) fn computed_field(ordinal: u16, field: Field) -> Field {
    match field {
        Field::Style(p, written) => Field::border(ordinal, p, written).unwrap_or(field),
        _ => field,
    }
}

fn unread<const ROWS: u32>(b: &exact_plan::BindingsRow) -> bool {
    ROWS & crate::UNREAD_ROWS != 0
        && b.kind == exact_plan::BindingKind::Style
        && super::support::unread_style::<ROWS>(b.id)
}

#[inline(always)]
fn classify_binding<const LISTS: bool, const ROWS: u32>(
    p: &Plan,
    b: &exact_plan::BindingsRow,
    styles: Option<RegionStyles<'_>>,
    columns: Option<&'static crate::ColumnLink>,
) -> Result<Option<Field>, &'static str> {
    if const { ROWS & crate::HIDDEN_TEXT != 0 } && crate::visibility::declaration(b) {
        return Ok(None);
    }
    let scalar = crate::code::Scan::scalar(&p.code_at(b.expr)).is_some();
    if unread::<ROWS>(b) {
        return scalar
            .then_some(None)
            .ok_or("regions.style-binding.computed");
    }
    let unit = styles.map(|(unit, _)| unit);
    match crate::rule_of(b, columns) {
        Some(Lower::Metadata) => Ok(None),
        Some(Lower::ControlType) => {
            Ok(columns.and_then(|_| crate::theme::dynamic_control_field(p, b)))
        }
        Some(rule @ (Lower::PlaceholderColour | Lower::Paint(_))) => {
            if scalar {
                return Ok(None);
            }
            unit.and_then(|unit| unit.prepare(p, b, true, None))
                .map(|_| rule.field(b.written))
                .ok_or("regions.style-binding.computed")
        }
        Some(rule) => {
            let Some(mut f) = rule.field(b.written) else {
                return (ROWS & crate::CONTROLS != 0)
                    .then_some(None)
                    .ok_or("regions.arm-bindings");
            };
            if let Field::Style(property, _) = f {
                if !scalar {
                    let closed = super::code::guarded_values::<ROWS>(p, b, |v| {
                        crate::baked::region_value(p, b, property, &v, styles)
                    });
                    if closed.is_none()
                        && (super::code::guarded_values::<ROWS>(p, b, |_| Some(())).is_some()
                            // Regional line heights read live values through the mounted table.
                            || (property == exact_core::style_ir::StylePropId::LINE_HEIGHT
                                && unit.and_then(|u| u.baked).is_none())
                            || unit.and_then(|u| u.prepare(p, b, false, None)).is_none())
                    {
                        return Err("regions.style-binding.computed");
                    }
                    f = computed_field(b.id, f);
                }
            }
            Ok(Some(f))
        }
        None if (p.surface == "terminal" || crate::IMAGE_NODES || ROWS & crate::IMAGES != 0)
            && b.is_prop(crate::vocab::PropId::ImageSource) =>
        {
            Ok(Some(Field::String(
                exact_core::scene_delta::StringProperty::ImageSource,
            )))
        }
        None if ROWS & crate::IMAGES != 0
            && matches!(b.style_id(), Some(S::Mode | S::Widows | S::Orphans)) =>
        {
            Ok(None)
        }
        None if LISTS && crate::lists::owned_option(b) => Ok(None),
        None if const { ROWS & crate::CONTROLS != 0 }
            && !crate::visibility::declaration(b)
            && !crate::style_selection::outline_binding(b) =>
        {
            Ok(None)
        }
        None => Err("regions.arm-bindings"),
    }
}

// Standalone iOS sessions use the dynamic engine even when their menus are fixed.
pub(super) const LIVE_OPTIONS: bool =
    cfg!(exact_live_options) || !cfg!(any(exact_core_product, target_os = "ios"));

/// Selects whose options can change without replacing the control.
pub fn select_mounts(p: &Plan) -> impl Iterator<Item = NodesId> + '_ {
    crate::mount_parents(p).filter(|&id| {
        crate::sites::form_control(p, &p.node(id))
            == Some(exact_core::layout_seam::LayoutKind::Select)
    })
}

pub(super) fn check_options(
    p: &Plan,
    host: AdmissionHost,
    admission: &mut crate::Admission,
    site: &mut dyn FnMut(crate::AdmissionSite, &str),
) {
    use crate::vocab::{NodeType, PropId};
    let selects: alloc::collections::BTreeSet<_> = select_mounts(p).collect();
    if selects.is_empty() {
        return;
    }
    let mut refuse = |id, key| {
        site(crate::AdmissionSite::Node(id), key);
        admission.count_str(key, 1, false);
    };
    if !matches!(
        host.presenter(),
        AdmissionHost::Portable | AdmissionHost::UIKit
    ) {
        for id in selects {
            refuse(id, "select.options");
        }
        return;
    }
    // The outer interval can sit above the select. Check every attachment,
    // including inactive arms and fills shared between component calls.
    let mut index = crate::ComponentCache::default();
    crate::Mounts::<{ u32::MAX }>::new(p, &mut index).visit_child_sites(|child, parent, _| {
        if selects.contains(&parent) {
            let n = p.node(child);
            if n.node_type != NodeType::Text as u8
                || crate::sites::literal_text(p, &n, PropId::SemanticTag) != Some("option")
            {
                refuse(child, "select.child");
            }
        }
    });
}

fn scopes<const ROWS: u32>(p: &Plan) -> Vec<exact_core_regions::template::ComponentScope> {
    (ROWS & crate::COMPONENTS != 0)
        .then(|| component_scopes(p))
        .unwrap_or_default()
}

/// The template of a plan's regions. `ROWS` selects the bindings, layout kinds
/// and component calls an arm can declare.
pub(crate) fn shape<const LISTS: bool, const ROWS: u32>(
    p: &Plan,
    styles: Option<RegionStyles<'static>>,
    columns: Option<&'static crate::ColumnLink>,
) -> Result<Template, &'static str> {
    let slots = p.bindings.cacheable_len().min(64);
    let checked = cell::LazyCell::new(move || cell::RefCell::new(BindingCache::new(slots)));
    Template::declared(
        p,
        scopes::<ROWS>(p),
        (ROWS & crate::UNREAD_ROWS != 0).then_some(unread::<ROWS>),
        selected_layout_kind::<LISTS, ROWS>,
        move |p, b| {
            checked.borrow_mut().get_or_insert_with(*b, || {
                classify_binding::<LISTS, ROWS>(p, b, styles, columns)
            })
        },
    )
}

/// A region, component or slot can supply runs to a paragraph.
pub fn paragraph_regions(p: &Plan) -> bool {
    crate::mount_parents(p).any(|id| p.node(id).node_type == NodeType::Text as u8)
}

pub(super) fn reject(
    id: NodesId,
    admission: &mut Admission,
    site: &mut dyn FnMut(AdmissionSite, &str),
) {
    site(AdmissionSite::Node(id), "regions.container");
    admission.count_str("regions.container", 1, true);
}

pub(super) fn paragraphs<const ROWS: u32>(
    p: &Plan,
    admission: &mut Admission,
    site: &mut dyn FnMut(AdmissionSite, &str),
) {
    let text = NodeType::Text as u8;
    let paragraph = |id| p.node(id).node_type == text;
    // An arm root can attach at multiple calls or slot outlets, even
    // when the initial state selects a different arm.
    let cache = (ROWS & crate::COMPONENTS != 0).then(Default::default);
    let mounts = crate::Mounts::<ROWS> {
        plan: p,
        components: cache.as_ref(),
    };
    for (i, n) in p.nodes.iter().enumerate() {
        if n.parent.is_none()
            && n.arm.is_some()
            && n.node_type != text
            && !mounts
                .ancestors_until(None, n.arm, Some(&paragraph), |_, _, _| true)
                .is_empty()
        {
            reject(NodesId(i as u32), admission, site);
        }
    }
}

pub(super) fn check<const LISTS: bool, const ROWS: u32>(
    p: &Plan,
    styles: Option<&(AdmissionHost, crate::StyleUnit, StyleOf<Value>)>,
    columns: Option<&'static crate::ColumnLink>,
) -> Result<(), &'static str> {
    // An update can introduce a select mount below the outer region's root.
    if !LIVE_OPTIONS && select_mounts(p).next().is_some() {
        return Err("select.options");
    }
    let uikit = matches!(styles, Some((AdmissionHost::UIKit, ..)));
    let styles = styles.map(|(_, unit, read)| (unit, *read));
    let checked = cell::RefCell::new(BindingCache::new(p.bindings.cacheable_len()));
    Template::check(
        p,
        scopes::<ROWS>(p),
        |n| selected_layout_kind::<LISTS, ROWS>(p, n),
        |b| {
            // UIKit checks every filter at its declaration, where a refusal
            // can name the binding even when several arms share it.
            if uikit && b.is_style(S::Filter) {
                return Ok(None);
            }
            checked.borrow_mut().get_or_insert_with(*b, || {
                classify_binding::<LISTS, ROWS>(p, b, styles, columns)
            })
        },
    )
}

pub(super) fn lower<const ROWS: u32>(
    p: &Plan,
    body: crate::BodyLink,
    styles: Option<RegionStyles<'static>>,
    columns: Option<&'static crate::ColumnLink>,
    template: Option<RegionTemplate>,
) -> Result<Box<dyn Any>, String> {
    let template = template.unwrap_or(shape::<false, ROWS>)(p, styles, columns)?;
    Ok(Box::new(template.lower_forest(p, body)?))
}

impl crate::RegionLinks {
    pub(crate) fn hostless_lists(&self) -> bool {
        #[cfg(not(exact_core_product))]
        return self.hostless_lists;
        #[cfg(exact_core_product)]
        false
    }

    /// Link the paragraph child check only for plans with inline regions.
    pub const fn with_paragraphs<const ROWS: u32>(mut self) -> Self {
        self.tree = crate::links::tree::<true, ROWS>();
        self
    }

    /// Install the implied margins of fixed description tags on each region mount.
    pub const fn with_descriptions(mut self) -> Self {
        self.descriptions = Some(&DescriptionMargins {
            accepts: crate::tags::conditional_scope,
            mount: crate::tags::mount,
        });
        self
    }

    /// Select the same regional features for admission and lowering.
    /// [`crate::tab_regions_with`] wraps the lowering to place panels.
    pub(crate) const fn with_rows<const ROWS: u32>(self) -> Self {
        Self {
            tree: crate::links::tree::<false, ROWS>(),
            shape: check::<false, ROWS>,
            lower: lower::<ROWS>,
            ..self
        }
    }
}

impl crate::Links {
    pub fn region_styles<const SELECT: u32>(&self) -> Option<RegionStyles<'static>> {
        self.styles.zip(crate::baked::row_literals::<SELECT>())
    }

    pub(super) fn selects_list_shape<const SELECT: u32>(&self, p: &Plan) -> bool {
        SELECT & self.property_mask & crate::LISTS != 0
            && p.nodes
                .iter()
                .any(|n| n.node_type == crate::vocab::NodeType::List as u8)
    }

    pub(super) fn region_shape<const SELECT: u32>(&self, p: &Plan) -> Option<crate::RegionShape> {
        let region = self.regions.as_ref()?;
        Some(if self.selects_list_shape::<SELECT>(p) {
            check::<true, SELECT>
        } else if SELECT & self.property_mask & crate::IMAGES != 0 {
            check::<false, SELECT>
        } else {
            region.shape
        })
    }
}
