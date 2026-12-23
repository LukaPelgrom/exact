use super::*;

/// Rare leaf metadata (live-time reservations, replaced natural sizes, native button chrome)
/// boxed lazily so plain text leaves pay one null pointer instead of 32 bytes inline.
#[derive(Default)]
pub(super) struct LeafExtras {
    pub(super) reservation: Option<Rc<str>>,
    pub(super) natural: Option<(f32, f32)>,
    pub(super) button_chrome: Option<ButtonChrome>,
    pub(super) authored_ratio: Option<f64>,
}

/// The ratio a replaced box falls back to while it has no natural one.
pub(crate) fn auto_ratio(kind: LayoutKind, style: &ComputedStyle) -> Option<[f32; 2]> {
    use LayoutKind::*;
    let (true, ratio) = style.aspect_ratio() else {
        return None;
    };
    ratio.filter(|&ratio| {
        matches!(kind, Image | Svg | WebView | Video | NativeView)
            && exact_core::style_ir::valid_aspect_ratio(ratio)
    })
}

impl CoreLeaf {
    #[inline(always)]
    pub(super) fn reservation(&self) -> Option<&str> {
        self.extras.as_deref()?.reservation.as_deref()
    }
    #[inline(always)]
    pub(super) fn natural(&self) -> Option<(f32, f32)> {
        self.extras.as_deref()?.natural
    }
    #[inline(always)]
    pub(super) fn button_chrome(&self) -> Option<ButtonChrome> {
        self.extras.as_deref()?.button_chrome
    }

    /// The natural ratio, else the one `aspect-ratio: auto <ratio>` names (CSS Sizing 4
    /// §5.1): it holds an image's place until the image loads.
    pub(super) fn ratio(&self) -> Option<f64> {
        self.natural()
            .filter(|&(w, h)| w > 0. && h > 0.)
            .map(|(w, h)| f64::from(w) / f64::from(h))
            .or(self.extras.as_deref()?.authored_ratio)
    }
    pub(super) fn set_authored_ratio(&mut self, style: &ComputedStyle) {
        if let Some([w, h]) = auto_ratio(self.kind, style) {
            let extras = self.extras.get_or_insert_with(Default::default);
            extras.authored_ratio = Some(f64::from(w) / f64::from(h));
        }
    }

    pub(super) fn reservation_bounds(
        &self,
        measurer: &TextSource,
        font: MeasureFont<'_>,
    ) -> Result<Option<(i32, i32)>, LeafFailure> {
        let Some(res) = self.reservation() else {
            return Ok(None);
        };
        let mut max_w = 0i32;
        let mut max_h = 0i32;
        for line in res.lines() {
            let (mut cand, pts) = measurer
                .unwrapped(line, font, i32::MAX)
                .map_err(|_| LeafFailure::InvalidReply)?;
            round_unwrapped_width(&mut cand.width, pts);
            if cand.width < 0 || cand.height < 0 {
                return Err(LeafFailure::InvalidReply);
            }
            max_w = max_w.max(cand.width);
            max_h = max_h.max(cand.height);
        }
        Ok(Some((max_w, max_h)))
    }
}

impl crate::CoreLayoutDriver {
    pub(crate) fn set_leaf_reservation(
        &mut self,
        id: SlotId,
        reservation: Option<&str>,
    ) -> Result<(), CoreFault> {
        let Some(meta) = self.nodes.find(&crate::slot_key(id)) else {
            return Ok(());
        };
        let kind = meta.kind;
        let popup = cfg!(exact_select_control) && kind == LayoutKind::Select;
        let editor = matches!(kind, LayoutKind::TextArea | LayoutKind::Field)
            && meta.style.content_sized_field();
        if !popup && !editor && !matches!(kind, LayoutKind::Text | LayoutKind::AbsentText) {
            return Ok(());
        }
        if self.reservations.get(&id).map(|s| s.as_ref()) == reservation {
            return Ok(());
        }
        let key = meta.leaf_key()?;
        let old = match reservation {
            Some(text) => self.reservations.insert(id, Rc::from(text)),
            None => self.reservations.remove(&id),
        };
        if self.txn_active {
            self.undo.push(crate::DriverUndo::Reservation(id, old));
        }
        if popup || (cfg!(exact_select_control) && meta.is_caption) {
            self.mark_button_dirty(id);
        } else if let Some(key) = key {
            if !self.is_tier2_text(kind, &meta.style) {
                self.refresh_leaf(id, key);
            }
        }
        Ok(())
    }
}
