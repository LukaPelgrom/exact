use super::*;
use crate::CoreLayoutDriver;

impl CoreLayoutDriver {
    pub(crate) fn refresh_select(&mut self, id: SlotId, key: NodeKey) {
        self.refresh_leaf(id, key);
        // A column can reuse the previous cross size when the control's height is unchanged.
        if let Some(parent) = self.job.tree().parent(key) {
            self.job.mark_dirty(parent);
        }
    }

    /// Each option can become the title without changing the pop-up's size.
    pub(super) fn option_labels(&self, id: SlotId, kind: LayoutKind) -> Option<Rc<str>> {
        if kind != LayoutKind::Select || !self.native_button_sizing {
            return None;
        }
        let select = self.nodes.find(&crate::slot_key(id))?;
        let current = self.reservations.get(&id).map_or("", |s| s.as_ref());
        let mut matched = false;
        let mut labels = String::new();
        for child in select.captions.iter().flat_map(|ids| ids.iter()) {
            let Some(option) = self.nodes.find(&crate::slot_key(*child)) else {
                continue;
            };
            let value = self
                .reservations
                .get(child)
                .filter(|s| !s.is_empty())
                .map_or(&*option.text, |s| s.as_ref());
            matched |= current == value;
            labels.push_str(match (&*option.text, value) {
                ("", "") => continue,
                ("", value) => value,
                (label, _) => label,
            });
            labels.push('\n');
        }
        if !matched {
            labels.push_str(current);
        }
        Some(Rc::from(labels))
    }
}

impl CoreLeaf {
    pub(super) fn select_size(
        &self,
        default: [i32; 2],
        font: MeasureFont<'_>,
    ) -> Result<[i32; 2], LeafFailure> {
        if self.kind != LayoutKind::Select {
            return Ok(default);
        }
        if let Some((m, _)) = self.intrinsic.get() {
            return Ok([m.width, m.height]);
        }
        let font = self.popup_font(font)?;
        let Some((w, h)) = self.reservation_bounds(&self.measurer.borrow(), font)? else {
            return Ok(default);
        };
        // Measured on a regular, text-only NSPopUpButton. Small and mini add
        // 40 and 32 pt respectively. A leading image needs additional space.
        // UIKit can add title insets for some scripts even with zero configured insets.
        let chrome = if cfg!(exact_host_appkit) { 48 } else { 40 };
        let m = Measurement {
            width: default[0].max(w.saturating_add(chrome * 64)),
            height: default[1].max(h),
            ..Measurement::default()
        };
        self.intrinsic.set(Some((m, None)));
        Ok([m.width, m.height])
    }

    fn popup_font<'a>(&self, font: MeasureFont<'a>) -> Result<MeasureFont<'a>, LeafFailure> {
        // SceneSelectView keeps the system font sampled when the window opens.
        #[cfg(exact_host_appkit)]
        let font = {
            let mut style = ComputedStyle::default();
            style.font_size =
                exact_core::layout_seam::point_units(self.measurer.borrow().popup_font.points())
                    .map_err(|_| LeafFailure::InvalidReply)?;
            MeasureFont {
                size: font_size(LayoutKind::Select, &style),
                typography: None,
                ..font
            }
        };
        Ok(font)
    }
}
