//! A document has one permanent editor. Its commands run on the same
//! thread as the Format menu and never cross the form action queue.
use super::*;
use exact_windows_editor::tsf::EditTarget;
use std::rc::Weak;

pub(super) type Tool = PushButton<(u32, &'static str)>;

pub(super) struct Bar {
    buttons: Vec<Tool>,
    target: Cell<Option<(Weak<Control>, EditTarget)>>,
}

impl Bar {
    pub(super) unsafe fn new(parent: HWND) -> Result<Self> {
        let buttons = Control::markdown_buttons()
            .map(|command| Tool::labeled(parent, command.1, command))
            .collect::<Result<_>>()?;
        Ok(Self {
            buttons,
            target: Cell::default(),
        })
    }
}

impl Window {
    pub(super) fn tools(&self) -> &[Tool] {
        self.toolbar.get().map_or(&[], |bar| &bar.buttons)
    }

    pub(super) fn tool(&self, hwnd: HWND) -> Option<&Tool> {
        self.tools().iter().find(|tool| tool.hwnd == hwnd)
    }

    pub(super) fn clear_tool_target(&self) {
        if let Some(bar) = self.toolbar.get() {
            bar.target.set(None);
        }
    }

    // Capture before releasing TSF focus. Ending composition during
    // the handoff must never turn a refused command into an edit.
    pub(super) fn capture_tool_target(&self, field: &Rc<Control>, next: HWND) {
        if let Some(bar) = self.toolbar.get() {
            let target = self.tool(next).and_then(|_| field.store().edit_target());
            bar.target.set(target.map(|t| (Rc::downgrade(field), t)));
        }
    }

    pub(super) unsafe fn return_to_field(&self) {
        if let Some(field) = self.children().fields.first() {
            let _ = SetFocus(Some(field.hwnd));
        }
    }

    pub(super) unsafe fn format_command(&self, tool: &Tool, w: WPARAM) -> Result<()> {
        if w.0 == (BN_SETFOCUS as usize) << 16 {
            self.last.set(tool.hwnd);
            return self.reveal();
        }
        if w.0 != BN_CLICKED as usize
            || self.closing()
            || self.picker.active()
            || tool.area.get() == RECT::default()
        {
            return Ok(());
        }
        let children = self.children();
        let Some(field) = children.fields.first() else {
            return Ok(());
        };
        let focus = GetFocus();
        let target = if focus == field.hwnd {
            // An accessibility client can invoke without moving focus.
            field.store().edit_target()
        } else if self.tool(focus).is_some() {
            let saved = self.toolbar.get().and_then(|bar| bar.target.take());
            self.return_to_field();
            saved.and_then(|(owner, target)| Rc::ptr_eq(&owner.upgrade()?, field).then_some(target))
        } else {
            None
        };
        if let Some(target) = target {
            field.finish_input(self)?;
            field.format_selection(self, tool.id.0, target)?;
        }
        Ok(())
    }

    pub(super) unsafe fn fit_toolbar(&self, view: Viewport, mut field: RECT) -> Result<RECT> {
        let pixels = |n: f32| (n * view.scale() * view.text_scale).round() as i32;
        let gap = pixels(6.);
        let mut r = RECT {
            left: field.left,
            right: field.left + pixels(72.),
            top: field.top,
            bottom: field.top + pixels(30.),
        };
        for tool in self.tools() {
            // The full Format menu remains available when space runs out.
            if r.right > field.right || r.bottom + gap + pixels(64.) > field.bottom {
                if tool.area.take() != RECT::default() {
                    if self.last.get() == tool.hwnd {
                        self.last.set(self.children().fields[0].hwnd);
                    }
                    if GetFocus() == tool.hwnd {
                        self.return_to_field();
                    }
                    let _ = ShowWindow(tool.hwnd, SW_HIDE);
                }
                continue;
            }
            tool.fit(view, tool.id.1, r)?;
            field.top = r.bottom + gap;
            r.left = r.right + gap;
            r.right = r.left + pixels(72.);
        }
        Ok(field)
    }
}
