//! A text, field or native button as the solvers' measured leaf: the host is asked
//! through the session's text source, and each answer is kept until the leaf is replaced.
use super::{flush::ButtonChrome, DriverText};
use alloc::rc::Rc;
use alloc::{boxed::Box, format, string::String};
use core::cell::{Cell, RefCell};
use exact_core::{
    layout_seam::{
        font_size, form_control_size, native_button_size, FontSize, LayoutDriver, LayoutKind,
        MeasureFont, Measurement, OwnedTextRun, TextSource,
    },
    style_ir::{ComputedStyle, TypographyRows},
    CoreFault, SlotId,
};
use exact_layout::*;

#[cfg(exact_button_metrics)]
pub(super) mod button;
mod reservation;
pub(crate) use reservation::auto_ratio;
#[cfg(exact_select_control)]
mod select;
mod width_cache;
use width_cache::TypographicLeaf;

pub(crate) struct CoreLeaf {
    kind: LayoutKind,
    text: DriverText,
    extras: Option<Box<reservation::LeafExtras>>,
    font: FontSize,
    measurer: Rc<RefCell<TextSource>>,
    asked: Rc<Cell<u64>>,
    at_width: Cell<Option<(i32, Measurement)>>,
    multiple_widths: Cell<bool>,
    // A natural size can be known before the first minimum-width question.
    intrinsic: Cell<Option<(Measurement, Option<i32>)>>,
    /// The first line's baseline from the content top as the host last measured it,
    /// which a control's own baseline (held inside its height) does not state.
    pub(crate) first_line: Cell<i32>,
}

// Round up to the 1/64 px grid so a fit-content width never forces an extra wrap.
#[inline]
fn round_unwrapped_width(width: &mut i32, points: Option<[f32; 3]>) {
    if let Some(p) = points.filter(|p| p[0] >= 0.) {
        if let Ok(unit) = LayoutUnit::from_f64(f64::from(p[0]), Rounding::Ceil) {
            *width = (*width).max(unit.raw());
        }
    }
}

impl CoreLeaf {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn with_natural(
        kind: LayoutKind,
        text: DriverText,
        reservation: Option<Rc<str>>,
        font: FontSize,
        natural: Option<(f32, f32)>,
        button_chrome: Option<ButtonChrome>,
        measurer: Rc<RefCell<TextSource>>,
        asked: Rc<Cell<u64>>,
    ) -> Self {
        let extras =
            (reservation.is_some() || natural.is_some() || button_chrome.is_some()).then(|| {
                Box::new(reservation::LeafExtras {
                    reservation,
                    natural,
                    button_chrome,
                    authored_ratio: None,
                })
            });
        Self {
            kind,
            text,
            extras,
            font,
            measurer,
            asked,
            at_width: Cell::new(None),
            multiple_widths: Cell::new(false),
            intrinsic: Cell::new(None),
            first_line: Cell::default(),
        }
    }

    fn unwrapped(
        &self,
        measurer: &TextSource,
        font: MeasureFont<'_>,
    ) -> Result<Measurement, LeafFailure> {
        if let Some((nat, _)) = self.intrinsic.get() {
            return Ok(nat);
        }
        self.asked.set(self.asked.get() + 1);
        let (mut nat, pts) = font
            .runs
            .is_none()
            .then(|| self.text.measure(measurer, font, i32::MAX))
            .flatten()
            .map(|r| r.map(|m| (m, None)))
            .unwrap_or_else(|| measurer.unwrapped(&self.text, font, i32::MAX))
            .map_err(|_| LeafFailure::InvalidReply)?;
        round_unwrapped_width(&mut nat.width, pts);
        Ok(nat)
    }

    fn measure_with(
        &self,
        known: [Option<LayoutUnit>; 2],
        typography: Option<&TypographyRows>,
        runs: Option<&[OwnedTextRun]>,
    ) -> Result<LeafMetrics, LeafFailure> {
        let font = MeasureFont {
            size: self.font,
            typography,
            runs,
        };
        let u = LayoutUnit::from_raw;
        // Offers constrain the returned size. Contributions still describe the natural box.
        let constrained = |w, h| {
            let mut m = LeafMetrics::fixed([w, h]);
            m.size = [known[0].unwrap_or(w), known[1].unwrap_or(h)];
            m
        };
        let with_baseline = |w, h, baseline: LayoutUnit| {
            let mut m = constrained(w, h);
            m.baseline = Some(if self.baseline_stays_in_box() {
                baseline.min(m.size[1])
            } else {
                baseline
            });
            m
        };
        let control = |w, h| with_baseline(u(w), u(h), u(h));
        let units = |p: f32| {
            LayoutUnit::saturating_from_f64(f64::from(p), Rounding::NearestAway)
                .map_err(|_| LeafFailure::InvalidReply)
        };
        match self.kind {
            LayoutKind::Button => {
                let [def_w, def_h] = native_button_size();
                // A symbol caption has no independent box. The platform measures
                // the whole face, including spacing between the symbol and title.
                let points = |p: f32| {
                    LayoutUnit::from_f64(f64::from(p), Rounding::Ceil).map_or(0, |u| u.raw())
                };
                let (face_w, face_h) = self
                    .natural()
                    .map(|(w, h)| (points(w), points(h)))
                    .unwrap_or_default();
                let (mut w, mut h) = if face_w > 0 || face_h > 0 {
                    (face_w, face_h)
                } else {
                    (def_w, def_h)
                };
                if let Some(chrome) = self.button_chrome() {
                    let label = self.text.trim();
                    if !label.is_empty() {
                        let measurer = self.measurer.borrow();
                        if let Ok((measured, pts)) = measurer.unwrapped(label, font, i32::MAX) {
                            let mut text_w = measured.width.max(0);
                            let mut text_h = measured.height.max(0);
                            if let Some(p) = pts {
                                if p[0] >= 0.0 {
                                    text_w = text_w.max(points(p[0]));
                                }
                                if p[1] >= 0.0 {
                                    text_h = text_h.max(points(p[1]));
                                }
                            }
                            // Native titles round outward. A fractional button can round
                            // inward on the pixel grid and wrap even a single short word.
                            let [chrome_x, chrome_y, floor] = chrome.dimensions(def_h);
                            if chrome.standard && pts.is_some() {
                                text_w = text_w.saturating_add(63) / 64 * 64;
                            }
                            let (content_w, content_h) =
                                if face_w == 0 && face_h == 0 && chrome.symbol_extent > 0 {
                                    let sym = chrome.symbol_extent;
                                    if chrome.column {
                                        (
                                            text_w.max(sym),
                                            text_h.saturating_add(sym).saturating_add(chrome.gap),
                                        )
                                    } else {
                                        (
                                            text_w.saturating_add(sym).saturating_add(chrome.gap),
                                            text_h.max(sym),
                                        )
                                    }
                                } else {
                                    (text_w, text_h)
                                };
                            let min_h = if face_h > 0 { face_h } else { floor };
                            w = content_w.saturating_add(chrome_x).max(face_w);
                            h = content_h.saturating_add(chrome_y).max(min_h);
                        }
                    } else if face_w == 0 && face_h == 0 && chrome.symbol_extent > 0 {
                        let [chrome_x, chrome_y, floor] = chrome.dimensions(def_h);
                        let sym = chrome.symbol_extent;
                        w = sym.saturating_add(chrome_x);
                        h = sym.saturating_add(chrome_y).max(floor);
                    }
                }
                let mut m = control(w, h);
                m.contributions[0].min_content = u(w.min(def_w));
                return Ok(m);
            }
            k if k.is_form_control() => {
                let [w, h] = form_control_size(k).unwrap_or([0, 0]);
                #[cfg(exact_switch_control)]
                let [w, h] = if k == LayoutKind::Switch {
                    self.measurer.borrow().switch_size.unwrap_or([w, h])
                } else {
                    [w, h]
                };
                #[cfg(exact_select_control)]
                let [w, h] = self.select_size([w, h], font)?;
                return Ok(control(w, h));
            }
            // The indicator is 20 points square. The bar is 10em wide and 1em tall.
            LayoutKind::Progress => return Ok(control(20 * 64, 20 * 64)),
            LayoutKind::ProgressBar => {
                let h = self.font.units.max(0);
                return Ok(control(h.saturating_mul(10), h));
            }
            LayoutKind::Svg | LayoutKind::Video => {
                let mut m = constrained(u(300 * 64), u(150 * 64));
                m.has_natural_size = false;
                m.contributions[0].min_content = LayoutUnit::ZERO;
                m.ratio = self.ratio();
                return Ok(m);
            }
            LayoutKind::NativeView | LayoutKind::WebView => {
                let native = self.kind == LayoutKind::NativeView;
                let natural = self.natural();
                let (iw, ih) = if let Some((w, h)) = natural {
                    (units(w)?, units(h)?)
                } else if native {
                    (LayoutUnit::ZERO, LayoutUnit::ZERO)
                } else {
                    (u(300 * 64), u(150 * 64))
                };
                let mut m = constrained(iw, ih);
                m.has_natural_size = natural.is_some();
                m.contributions[0].min_content = LayoutUnit::ZERO;
                m.ratio = self.ratio();
                return Ok(m);
            }
            LayoutKind::Image => {
                let (natural, ratio) = (self.natural(), self.ratio());
                if natural.is_none() && ratio.is_none() {
                    let mut m = constrained(LayoutUnit::ZERO, LayoutUnit::ZERO);
                    m.has_natural_size = false;
                    return Ok(m);
                }
                let (w, h) = natural.unwrap_or_default();
                let mut m = LeafMetrics::fixed([units(w)?, units(h)?]);
                m.ratio = ratio;
                return m.measure(known);
            }
            LayoutKind::AbsentText if runs.is_none() => {
                let measurer = self.measurer.borrow();
                if measurer.point_geometry() {
                    let mut m = constrained(LayoutUnit::ZERO, LayoutUnit::ZERO);
                    m.baseline = Some(LayoutUnit::ZERO);
                    return Ok(m);
                }
            }
            LayoutKind::Field | LayoutKind::TextArea => {
                // The sample is measured at the width offered, and its answer kept
                // under that width: unoffered in the intrinsic slot, offered in the other.
                let multiline = self.kind == LayoutKind::TextArea;
                let w = known[0].map_or(i32::MAX, LayoutUnit::raw);
                let kept = match known[0] {
                    None => self.intrinsic.get().map(|(m, _)| m),
                    Some(_) => self
                        .at_width
                        .get()
                        .filter(|(at, _)| *at == w)
                        .map(|(_, m)| m),
                };
                let nat = if let Some(m) = kept {
                    m
                } else {
                    self.asked.set(self.asked.get() + 1);
                    let measurer = self.measurer.borrow();
                    let m = measurer
                        .field_receipt(multiline, font, w)
                        .map_err(|_| LeafFailure::InvalidReply)?
                        .0;
                    if m.width < 0 || m.height < 0 || m.baseline < 0 || m.baseline > m.height {
                        return Err(LeafFailure::InvalidReply);
                    }
                    match known[0] {
                        None => self.intrinsic.set(Some((m, None))),
                        Some(_) => self.at_width.set(Some((w, m))),
                    }
                    m
                };
                let nat_h = self
                    .natural()
                    .filter(|&(r, _)| {
                        multiline && r.is_finite() && r >= 1.0 && (r - 2.0).abs() > f32::EPSILON
                    })
                    .map_or(nat.height, |(r, _)| {
                        ((f64::from(nat.height) * f64::from(r) / 2.0) + 0.5) as i32
                    });
                self.first_line.set(nat.baseline);
                return Ok(with_baseline(u(nat.width), u(nat_h), u(nat.baseline)));
            }
            _ => {}
        }

        let text_line = |width| u(if self.text_can_overflow() { width } else { 0 });

        // Plain Text (or hostless AbsentText): fast path when inline width is already known.
        if let Some(w) = known[0] {
            let m = if let Some(cached) = self.cached_at_width(w, typography, runs.is_none()) {
                cached
            } else {
                self.asked.set(self.asked.get() + 1);
                let measurer = self.measurer.borrow();
                let m = text_at_width(&self.text, &measurer, font, w.raw(), || {
                    self.reservation_bounds(&measurer, font)
                })?;
                if self.at_width.replace(Some((w.raw(), m))).is_some() {
                    self.multiple_widths.set(true);
                }
                m
            };
            self.first_line.set(m.baseline);
            let mut out = with_baseline(w, u(m.height), u(m.baseline));
            out.widest_line = text_line(m.width);
            return Ok(out);
        }

        let (nat, min_w) = if let Some((nat, Some(min))) = self.intrinsic.get() {
            (nat, min)
        } else {
            let measurer = self.measurer.borrow();
            let mut nat = self.unwrapped(&measurer, font)?;
            self.asked.set(self.asked.get() + 1);
            let mut min = runs
                .is_none()
                .then(|| self.text.measure(&measurer, font, 0))
                .flatten()
                .unwrap_or_else(|| measurer.min_content(&self.text, font))
                .map_err(|_| LeafFailure::InvalidReply)?;
            if let Some((res_w, res_h)) = self.reservation_bounds(&measurer, font)? {
                nat.width = nat.width.max(res_w);
                nat.height = nat.height.max(res_h);
                min.width = min.width.max(res_w);
                min.height = min.height.max(res_h);
            }
            if nat.width < 0
                || nat.height < 0
                || nat.baseline < 0
                || nat.baseline > nat.height
                || min.width < 0
                || min.height < 0
            {
                return Err(LeafFailure::InvalidReply);
            }
            let min_w = min.width.min(nat.width);
            self.intrinsic.set(Some((nat, Some(min_w))));
            (nat, min_w)
        };
        self.first_line.set(nat.baseline);
        let mut out = with_baseline(u(nat.width), u(nat.height), u(nat.baseline));
        out.contributions[0].min_content = u(min_w);
        out.widest_line = text_line(nat.width);
        Ok(out)
    }
}

/// Ask the host for the lines that fit while keeping the offered width for the box.
pub(super) fn text_at_width(
    text: &DriverText,
    measurer: &TextSource,
    font: MeasureFont<'_>,
    width: i32,
    reservation: impl FnOnce() -> Result<Option<(i32, i32)>, LeafFailure>,
) -> Result<Measurement, LeafFailure> {
    let offer = exact_scene::text::line_offer(width);
    let mut m = if font.runs.is_none() {
        text.measure(measurer, font, offer)
            .unwrap_or_else(|| measurer.receipt(text, font, offer).map(|r| r.0))
    } else {
        measurer.receipt(text, font, offer).map(|r| r.0)
    }
    .map_err(|_| LeafFailure::InvalidReply)?;
    if let Some((_, height)) = reservation()? {
        m.height = m.height.max(height);
    }
    if m.width < 0 || m.height < 0 || m.baseline < 0 || m.baseline > m.height {
        return Err(LeafFailure::InvalidReply);
    }
    Ok(m)
}

impl MeasureLeaf for CoreLeaf {
    fn unwrapped_text(&self) -> Result<Option<[LayoutUnit; 3]>, LeafFailure> {
        let measurer = self.measurer.borrow();
        if self.kind != LayoutKind::Text
            || self.extras.is_some()
            || measurer.uses_custom_measurer()
            || !measurer.point_geometry()
        {
            return Ok(None);
        }
        let font = MeasureFont {
            size: self.font,
            typography: None,
            runs: None,
        };
        let m = self.unwrapped(&measurer, font)?;
        if m.width < 0 || m.baseline < 0 || m.baseline > m.height {
            return Err(LeafFailure::InvalidReply);
        }
        if self.intrinsic.get().is_none() {
            self.intrinsic.set(Some((m, None)));
        }
        self.first_line.set(m.baseline);
        Ok(Some(
            [m.width, m.height, m.baseline].map(LayoutUnit::from_raw),
        ))
    }

    fn text_offer(
        &self,
        width: Option<LayoutUnit>,
    ) -> Result<Option<[LayoutUnit; 3]>, LeafFailure> {
        if self.kind != LayoutKind::Text
            || self.multiple_widths.get()
            || self.intrinsic.get().is_some()
            || self.extras.is_some()
            || !self.natural_block_is_final()
        {
            return Ok(None);
        }
        // At a known width only the natural height and unclamped baseline can
        // vary with the label. They determine the answer at every block cap.
        if let Some(w) = width {
            self.measure([Some(w), None])?;
        }
        Ok(self
            .at_width
            .get()
            // The box does not tell how far a wider line reaches.
            .filter(|(w, m)| m.width <= w.saturating_add(1))
            .map(|(w, m)| [w, m.height, m.baseline].map(LayoutUnit::from_raw)))
    }

    fn text_can_overflow(&self) -> bool {
        matches!(self.kind, LayoutKind::Text | LayoutKind::AbsentText)
    }

    fn first_line(&self) -> i32 {
        self.first_line.get()
    }

    fn natural_block_is_final(&self) -> bool {
        use LayoutKind::{Image, NativeView, Svg, Video, WebView};
        !matches!(self.kind, Image | Svg | WebView | Video | NativeView)
            && !self.measurer.borrow().uses_custom_measurer()
    }

    fn baseline_stays_in_box(&self) -> bool {
        !matches!(self.kind, LayoutKind::Text | LayoutKind::AbsentText)
    }

    fn width_invariant_from(&self) -> Option<LayoutUnit> {
        self.width_invariant_floor(None)
    }

    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        self.measure_with(known, None, None)
    }
}

impl super::NodeMeta {
    pub(crate) fn owns_caption(&self) -> bool {
        self.kind == LayoutKind::Button
            || (cfg!(exact_select_control) && self.kind == LayoutKind::Select)
    }

    fn leaf_key(&self) -> Result<Option<NodeKey>, CoreFault> {
        if self.is_caption {
            return Ok(None);
        }
        self.key.map(Some).ok_or(CoreFault::StaleSlot)
    }
}

impl super::CoreLayoutDriver {
    pub(crate) fn keeps_line_lengths(&self, kind: LayoutKind, style: &ComputedStyle) -> bool {
        !self.is_tier2_text(kind, style)
            && matches!(kind, LayoutKind::Text | LayoutKind::AbsentText)
            && self.measurer.borrow().uses_default_grid()
    }

    pub(crate) fn is_measured_leaf(kind: LayoutKind) -> bool {
        use LayoutKind::{Button, Image, NativeView, Progress, ProgressBar, Svg, Video, WebView};
        kind.is_text()
            || kind.is_form_control()
            || matches!(
                kind,
                Button | Progress | ProgressBar | Image | Svg | WebView | Video | NativeView
            )
    }

    pub(crate) fn make_leaf(
        &self,
        id: SlotId,
        kind: LayoutKind,
        style: &ComputedStyle,
        text: &DriverText,
        markdown: bool,
    ) -> Rc<dyn MeasureLeaf> {
        // Keep the source measurement for a later auto axis, but give a fully
        // sized image the same flex minimum it had before the decode.
        let natural = self.intrinsic.get(&id).copied().filter(|_| {
            !exact_core::style_ir::ANDROID_IMAGE_SIZES
                || kind != LayoutKind::Image
                || style.needs_image_size()
        });
        let reservation = self.reservations.get(&id).cloned();
        #[cfg(exact_select_control)]
        let reservation = self.option_labels(id, kind).or(reservation);
        let label = matches!(kind, LayoutKind::Text | LayoutKind::AbsentText);
        let transform = style.text_transform();
        let text = if label && transform != 0 {
            DriverText::from_owned(
                exact_core::style_ir::apply_text_transform(text, transform).into_owned(),
            )
        } else {
            text.clone()
        };
        let font = font_size(kind, style).with_markdown(markdown);
        let (measured_kind, text, reservation) =
            if kind == LayoutKind::TextArea && style.content_sized_field() {
                let value = if text.is_empty() {
                    reservation.as_deref().unwrap_or("")
                } else {
                    &text
                };
                // Keep a caret line in an empty editor and after a final hard break.
                let measured = if value.is_empty() || value.ends_with('\n') {
                    DriverText::from_owned(format!("{value}\u{200b}"))
                } else if text.is_empty() {
                    DriverText::from_owned(value.into())
                } else {
                    text
                };
                (LayoutKind::Text, measured, None)
            } else {
                (kind, text, reservation)
            };
        let mut leaf = CoreLeaf::with_natural(
            measured_kind,
            text,
            reservation,
            font,
            natural,
            None,
            self.measurer.clone(),
            self.asked.clone(),
        );
        leaf.set_authored_ratio(style);
        if let Some(runs) = self.text_runs.get(&id).filter(|_| label) {
            let typography = self.typography.and_then(|_| style.measurement_typography());
            Rc::new(TypographicLeaf {
                base: leaf,
                typography,
                runs: Some(runs.clone()),
            })
        } else {
            match self.typography {
                Some(attach) => attach(leaf, style),
                None => Rc::new(leaf),
            }
        }
    }

    #[cfg(any(exact_host_appkit, exact_button_metrics))]
    pub(crate) fn refresh_text_leaves(&mut self) {
        let leaves: alloc::vec::Vec<_> = self
            .nodes
            .iter()
            .filter_map(|(_, meta)| {
                let key = meta.key?;
                let kind = meta.kind;
                #[cfg(not(exact_host_appkit))]
                if kind != LayoutKind::Button {
                    return None;
                }
                if meta.is_caption
                    || !self.uses_measured_leaf(kind, &meta.style)
                    || !(kind.is_text() || kind.is_form_control() || kind == LayoutKind::Button)
                {
                    return None;
                }
                Some((*self.key_to_slot.find(&key)?, key, kind))
            })
            .collect();
        for (id, key, kind) in leaves {
            if kind == LayoutKind::Button && self.native_button_sizing {
                self.mark_button_dirty(id);
            } else {
                self.refresh_leaf(id, key);
            }
        }
    }

    pub(crate) fn refresh_leaf(&mut self, id: SlotId, key: NodeKey) {
        self.save_meta(id);
        let meta = self.nodes.find(&super::slot_key(id)).unwrap();
        let leaf = self.make_leaf(id, meta.kind, &meta.style, &meta.text, meta.markdown);
        self.job.txn_set_leaf(key, Some(leaf));
        let meta = self.nodes.find_mut(&super::slot_key(id)).unwrap();
        meta.leaf_stale = false;
        self.releafed.push(id);
    }

    pub(crate) fn clear_text_runs(&mut self, id: SlotId) {
        if let Some(old) = self.text_runs.remove(&id) {
            if self.txn_active {
                self.undo.push(super::DriverUndo::TextRuns(id, Some(old)));
            }
        }
    }

    pub(crate) fn set_slot_text_runs(
        &mut self,
        id: SlotId,
        runs: Option<alloc::boxed::Box<[OwnedTextRun]>>,
    ) -> Result<(), CoreFault> {
        let Some(meta) = self.nodes.find(&super::slot_key(id)) else {
            return Ok(());
        };
        let kind = meta.kind;
        if !matches!(kind, LayoutKind::Text | LayoutKind::AbsentText) {
            return Err(CoreFault::TypeMismatch);
        }
        let next: Option<Rc<[OwnedTextRun]>> = runs
            .filter(|b| !b.is_empty())
            .map(|boxed| {
                let valid = |r: &OwnedTextRun| {
                    r.size.is_finite()
                        && r.size > 0.
                        && r.leading.is_none_or(|l| l.is_finite() && l >= 0.)
                        && r.letter_spacing.is_finite()
                };
                boxed
                    .iter()
                    .all(valid)
                    .then(|| Rc::from(boxed))
                    .ok_or(CoreFault::MalformedStyle)
            })
            .transpose()?;
        if self.text_runs.get(&id).map(|r| r.as_ref()) == next.as_deref() {
            return Ok(());
        }
        let key = meta.leaf_key()?;
        let old = match next {
            Some(runs) => self.text_runs.insert(id, runs),
            None => self.text_runs.remove(&id),
        };
        if self.txn_active {
            self.undo.push(super::DriverUndo::TextRuns(id, old));
        }
        if let Some(key) = key {
            if self.is_tier2_text(kind, &meta.style) {
                self.sync_inline_text_runs(id, key, kind, &meta.style.clone(), &meta.text.clone());
            } else {
                self.refresh_leaf(id, key);
            }
        }
        Ok(())
    }

    pub(crate) fn set_image_intrinsic(
        &mut self,
        id: SlotId,
        size: Option<(f32, f32)>,
    ) -> Result<(), CoreFault> {
        use LayoutKind::{Field, Image, NativeView, Svg, TextArea, WebView};
        let Some(meta) = self.nodes.find(&super::slot_key(id)) else {
            return Ok(());
        };
        let kind = meta.kind;
        if !matches!(kind, Image | Svg | WebView | Field | TextArea | NativeView) {
            return Err(CoreFault::TypeMismatch);
        }
        let missing = cfg!(all(
            exact_host_appkit,
            any(not(exact_core_product), exact_canvas_images)
        )) && self.native_button_sizing
            && kind == Image
            && meta.is_caption
            && size == Some((0., 0.))
            && meta.text.starts_with("symbol:");
        if !missing
            && size.is_some_and(|(w, h)| !(w.is_finite() && h.is_finite() && w > 0. && h > 0.))
        {
            return Err(CoreFault::MalformedStyle);
        }
        if self.intrinsic.get(&id).copied() == size {
            return Ok(());
        }
        let key = meta.leaf_key()?;
        let old = match size {
            Some(pair) => self.intrinsic.insert(id, pair),
            None => self.intrinsic.remove(&id),
        };
        if self.txn_active {
            self.undo.push(super::DriverUndo::Intrinsic(id, old));
        }
        if let Some(key) = key {
            self.refresh_leaf(id, key);
        } else if kind == Image {
            self.mark_button_dirty(id);
        }
        Ok(())
    }
}

pub(crate) type Typography = fn(CoreLeaf, &ComputedStyle) -> Rc<dyn MeasureLeaf>;

pub(crate) fn enable_typography(driver: &mut super::CoreLayoutDriver) {
    driver.typography = Some(|base, style| match style.measurement_typography() {
        Some(t) => Rc::new(TypographicLeaf {
            base,
            typography: Some(t),
            runs: None,
        }),
        None => Rc::new(base),
    });
}

impl super::CoreLayoutDriver {
    fn is_fixed_text(&self, meta: &super::NodeMeta, changed: &DriverText, had_runs: bool) -> bool {
        let definite = |v: exact_core::style_ir::StyleValue| {
            matches!(
                v,
                exact_core::style_ir::StyleValue::Length(_)
                    | exact_core::style_ir::StyleValue::Points(_)
            )
        };
        !had_runs
            && meta.kind == LayoutKind::Text
            && meta.key.is_some()
            && definite(meta.style.width)
            && definite(meta.style.height)
            && meta.style.shrink() == 0.0
            && meta.style.flex_basis == exact_core::style_ir::StyleValue::Auto
            && meta.style.align_self == 0
            // Text that shows past its box extends the scroller around it.
            && !meta.style.overflow.contains(&0)
            // A baseline-aligned parent can read a different baseline at the same size.
            && !meta.parent.and_then(|p| self.nodes.find(&super::slot_key(p)))
                .is_some_and(|pm| pm.style.align == exact_core::style_ir::Align::Baseline)
            && !meta.text.is_empty()
            && !changed.is_empty()
            && !meta.text.contains('\n')
            && !changed.contains('\n')
    }

    pub(crate) fn apply_text_leaf(
        &mut self,
        id: SlotId,
        changed: DriverText,
        had_runs: bool,
    ) -> Result<(), CoreFault> {
        let meta = self.nodes.find(&super::slot_key(id)).unwrap();
        let measured = !meta.is_caption && self.uses_measured_leaf(meta.kind, &meta.style);
        let fixed_text = measured && self.is_fixed_text(meta, &changed, had_runs);
        let leaf = if measured && !fixed_text {
            let key = meta.key.ok_or(CoreFault::StaleSlot)?;
            Some((
                key,
                self.make_leaf(id, meta.kind, &meta.style, &changed, meta.markdown),
            ))
        } else {
            None
        };
        if meta.is_caption {
            self.mark_button_dirty(id);
        }
        let slot = super::slot_key(id);
        let meta = self.nodes.find_mut(&slot).unwrap();
        // A later box edit gets its own record. Rollback restores that box
        // before restoring its original label.
        if self.txn_active && !self.meta_saved.contains(&slot) && self.text_saved.insert(slot) {
            self.undo.push(super::DriverUndo::Text {
                slot: id,
                text: core::mem::take(&mut meta.text),
                stale: meta.leaf_stale,
            });
        }
        meta.text = changed;
        if let Some((key, leaf)) = leaf {
            self.job.txn_set_leaf(key, Some(leaf));
            meta.leaf_stale = false;
            self.releafed.push(id);
        } else if fixed_text {
            meta.leaf_stale = true;
        } else {
            self.sync_slot_inline_text(id)?;
        }
        Ok(())
    }

    pub(crate) fn releaf_stale_children(&mut self, parent_key: NodeKey) {
        let count = self.job.tree().children(parent_key).len();
        for idx in 0..count {
            let child = self.job.tree().children(parent_key)[idx];
            let Some(&slot) = self.key_to_slot.find(&child) else {
                continue;
            };
            let Some(meta) = self.nodes.find(&super::slot_key(slot)) else {
                continue;
            };
            if !meta.leaf_stale
                || meta.is_caption
                || !self.uses_measured_leaf(meta.kind, &meta.style)
            {
                continue;
            }
            self.refresh_leaf(slot, child);
        }
    }
}

/// Select the extended measurement payload for a product with typography declarations.
pub fn with_typography(driver: Box<dyn LayoutDriver>) -> Result<Box<dyn LayoutDriver>, String> {
    let mut driver = (driver as Box<dyn core::any::Any>)
        .downcast::<super::CoreLayoutDriver>()
        .map_err(|_| "typography requires the core layout driver")?;
    enable_typography(&mut driver);
    Ok(driver)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::styled;
