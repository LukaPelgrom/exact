//! Native text insertion into an explicitly registered field (LLP 1197 D2).
use super::*;
use std::rc::Weak;
use windows::{
    core::{implement, Ref},
    Win32::System::{Com::*, Ole::*, SystemServices::*},
};

/// Keep this registration on the window thread until the field retires.
pub struct TextReceiver(ComObject<Target>, HWND);

impl TextReceiver {
    /// The caller owns the live field on an OLE STA and must drop the
    /// registration before destroying its window.
    pub unsafe fn register(field: &Rc<Control>, host: Weak<dyn FieldHost>) -> Result<Self> {
        if field.private.is_some() || !field.multiline || field.store().is_read_only() {
            return Err(E_INVALIDARG.into());
        }
        let target = ComObject::new(Target {
            field: Rc::downgrade(field),
            host,
            live: Cell::new(true),
            busy: Cell::default(),
            armed: Cell::default(),
            preview: Cell::default(),
        });
        RegisterDragDrop(field.hwnd, &target.to_interface::<IDropTarget>())?;
        Ok(Self(target, field.hwnd))
    }
}

impl Drop for TextReceiver {
    fn drop(&mut self) {
        self.0.clear();
        self.0.live.set(false);
        unsafe {
            let _ = RevokeDragDrop(self.1);
        }
    }
}

#[implement(IDropTarget, Agile = false)]
struct Target {
    field: Weak<Control>,
    host: Weak<dyn FieldHost>,
    live: Cell<bool>,
    busy: Cell<bool>,
    armed: Cell<bool>,
    preview: Cell<Option<Hit>>,
}

#[derive(PartialEq)]
struct Hit {
    target: EditTarget,
    revision: u64,
    focus: HWND,
    at: usize,
    bar: RECT,
    limit: usize,
}

enum Phase<'a> {
    Enter(Ref<'a, IDataObject>),
    Over,
    Release(Ref<'a, IDataObject>),
}

impl Target {
    fn clear(&self) {
        if !self.live.get() {
            return;
        }
        self.preview.take();
        if let Some(field) = self.field.upgrade() {
            if field.marker.take().is_some() {
                unsafe {
                    let _ = InvalidateRect(Some(field.hwnd), None, false);
                }
            }
        }
    }

    unsafe fn hit(&self, host: &dyn FieldHost, field: &Control, point: POINT) -> Option<Hit> {
        if !self.live.get()
            || !self.armed.get()
            || host.closing()
            || WindowFromPoint(point) != field.hwnd
            || !IsWindowEnabled(field.hwnd).as_bool()
            || !IsWindowEnabled(GetAncestor(field.hwnd, GA_ROOT)).as_bool()
            || GetCapture() == field.hwnd
        {
            return None;
        }
        let pending = field.pending.take();
        let queued = pending.is_some();
        field.pending.set(pending);
        let store = field.store();
        if queued || store.has_pending_edits() {
            return None;
        }
        let limit = host.text_drop_limit(field)?;
        let (at, bar) = store.insertion_at(point)?;
        Some(Hit {
            target: store.edit_target()?,
            revision: field.revision.get(),
            focus: GetFocus(),
            at,
            bar,
            limit,
        })
    }

    unsafe fn change(
        &self,
        phase: Phase,
        keys: MODIFIERKEYS_FLAGS,
        point: POINT,
        copy: bool,
    ) -> Option<()> {
        if let Phase::Enter(data) = &phase {
            self.clear();
            self.armed
                .set(copy && keys.0 & !MK_CONTROL.0 == MK_LBUTTON.0);
            if !self.armed.get()
                || data
                    .as_ref()
                    .is_none_or(|offer| offer.QueryGetData(&clipboard::drag_format()) != S_OK)
            {
                self.armed.set(false);
                return None;
            }
        }
        let allowed = if matches!(phase, Phase::Release(_)) {
            0
        } else {
            MK_LBUTTON.0
        };
        if !copy || keys.0 & !MK_CONTROL.0 != allowed {
            return None;
        }
        let host = self.host.upgrade()?;
        let field = self.field.upgrade()?;
        let hit = || self.hit(host.as_ref(), &field, point);
        let here = hit()?;
        if let Phase::Release(data) = phase {
            if self.preview.take().as_ref() != Some(&here) || field.marker.get() != Some(here.bar) {
                return None;
            }
            // Both the provider and the owner of its medium can pump this STA.
            let text = read(data.as_ref()?)?;
            if hit().as_ref() != Some(&here) || field.marker.get() != Some(here.bar) {
                return None;
            }
            self.armed.set(false);
            self.clear();
            let store = field.store();
            match store.replace_at(&here.target, here.at..here.at, &text, None, here.limit) {
                Ok(true) => (),
                // A text service can fail notification after the splice.
                Err(_) if store.has_pending_edits() => (),
                _ => return None,
            }
            field.flush(host.as_ref()).ok()?;
            if self.live.get() && !host.closing() {
                let _ = SetFocus(Some(field.hwnd));
                let _ = field.paint();
            }
        } else {
            if field.marker.get() != Some(here.bar) {
                if field.marker.get().is_some() {
                    field.paint().ok()?;
                    if hit().as_ref() != Some(&here) {
                        return None;
                    }
                }
                field.mark(here.bar)?;
            }
            self.preview.set(Some(here));
        }
        Some(())
    }

    fn respond(
        &self,
        phase: Phase,
        keys: MODIFIERKEYS_FLAGS,
        p: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        if effect.is_null() {
            return Err(E_POINTER.into());
        }
        let copy = unsafe { effect.replace(DROPEFFECT_NONE) }.contains(DROPEFFECT_COPY);
        if !self.live.get() {
            return Ok(());
        }
        if self.busy.replace(true) {
            self.armed.set(false);
            self.clear();
            return Ok(());
        }
        let release = matches!(phase, Phase::Release(_));
        let point = POINT { x: p.x, y: p.y };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            self.change(phase, keys, point, copy)
        }));
        if release || result.is_err() {
            self.armed.set(false);
        }
        if !matches!(result, Ok(Some(()))) || release {
            self.clear();
        }
        self.busy.set(false);
        if matches!(result, Ok(Some(()))) {
            unsafe { effect.write(DROPEFFECT_COPY) };
        }
        Ok(())
    }
}

unsafe fn read(data: &IDataObject) -> Option<String> {
    let mut medium = data.GetData(&clipboard::drag_format()).ok()?;
    let text = if medium.tymed == TYMED_HGLOBAL.0 as u32 && !medium.u.hGlobal.is_invalid() {
        clipboard::dropped(medium.u.hGlobal).ok()
    } else {
        None
    };
    ReleaseStgMedium(&mut medium);
    text
}

impl Control {
    unsafe fn mark(&self, bar: RECT) -> Option<()> {
        let mut origin = POINT::default();
        ClientToScreen(self.hwnd, &mut origin).ok().ok()?;
        let mut local = bar;
        OffsetRect(&mut local, -origin.x, -origin.y).ok().ok()?;
        let dc = GetDC(Some(self.hwnd));
        if dc.is_invalid() {
            return None;
        }
        // The bar can cross the system highlight on a selected row.
        let shown = InvertRect(dc, &local);
        ReleaseDC(Some(self.hwnd), dc);
        if !shown.as_bool() {
            return None;
        }
        self.marker.set(Some(bar));
        Some(())
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.respond(Phase::Enter(data), keys, point, effect)
    }
    fn DragOver(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.respond(Phase::Over, keys, point, effect)
    }
    fn DragLeave(&self) -> Result<()> {
        self.armed.set(false);
        self.clear();
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.respond(Phase::Release(data), keys, point, effect)
    }
}

#[cfg(test)]
#[path = "../../../tests/field/receive.rs"]
mod tests;
