//! Keep the live draft on the window thread. Only the last presented
//! bounds, colours and focus cross back from the engine.
use super::{Display, Input, Message, Port};
use crate::field::{Control, Face, FieldHost};
use exact_windows_editor::{
    tsf::{Contrast, Line},
    Edit, Field,
};
use windows::{
    core::{w, Error, Result},
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

const INSTALL: u32 = WM_APP + 5;

struct Placement {
    face: Face,
    version: u64,
    focused: bool,
    height: i32,
}

#[derive(Default)]
pub(crate) struct Pending {
    last: Option<(u64, bool, Option<(u32, u32)>)>,
    next: Option<Placement>,
}

pub(super) fn publish<C: crate::Sources>(
    handle: usize,
    display: &Display<C>,
) -> std::result::Result<(), String> {
    let Some((mut face, version)) = display.input_face() else {
        return Err("the native input must remain in the display".into());
    };
    let focused = display.host.focus() == Some(face.field.node);
    let size = display.view.shown;
    face.area = display::frame::Grid::new(display.host.size(), size).rect(face.area);
    let notify = {
        let mut pending = display.view.targets.field.lock().unwrap();
        let key = (version, focused, face.colors);
        if pending.last == Some(key) {
            return Ok(());
        }
        pending.last = Some(key);
        pending
            .next
            .replace(Placement {
                face,
                version,
                focused,
                height: size.1 as i32,
            })
            .is_none()
    };
    if notify {
        unsafe { PostMessageW(Some(HWND(handle as _)), INSTALL, WPARAM(0), LPARAM(0)) }
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

unsafe extern "system" fn child(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    LRESULT(super::procedure(hwnd.0, msg, w.0, l.0))
}

impl Port {
    fn post_field(&self, message: Message) -> Result<()> {
        self.tx
            .try_send(message)
            .map_err(|_| Error::new(E_FAIL, "field input queue is full or closed"))
    }

    unsafe fn attach(&self, face: &Face, version: u64) -> Result<()> {
        let class = WNDCLASSW {
            style: CS_DBLCLKS,
            hInstance: GetModuleHandleW(None)?.into(),
            hCursor: LoadCursorW(None, IDC_IBEAM)?,
            lpszClassName: w!("ExactField"),
            lpfnWndProc: Some(child),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(Error::from_thread());
        }
        let field = Control::new(HWND(self.hwnd), face, version, Line::interactive)?;
        let hwnd = field.hwnd;
        field.set_limit(face.max_length);
        self.child
            .set(field)
            .map_err(|_| Error::from(E_UNEXPECTED))?;
        SetLastError(WIN32_ERROR(0));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, self as *const Self as isize);
        if GetLastError().is_err() {
            return Err(Error::from_thread());
        }
        Ok(())
    }

    pub(super) unsafe fn field_message(
        &self,
        hwnd: super::HWND,
        msg: u32,
        w: usize,
        l: isize,
    ) -> Option<Result<isize>> {
        if hwnd == self.hwnd && msg == INSTALL {
            return Some(self.install().map(|_| 0));
        }
        let field = self.child.get()?;
        if hwnd == field.hwnd.0 {
            return Some(field.handle(self, msg, WPARAM(w), LPARAM(l)).map(|v| v.0));
        }
        if matches!(msg, WM_LBUTTONDOWN | WM_CONTEXTMENU) && GetFocus() == field.hwnd {
            let _ = SetFocus(Some(HWND(self.hwnd)));
            if let Err(e) = self.post_field(self.targets.capture(Input::FieldFocus(false))) {
                return Some(Err(e));
            }
        }
        None
    }

    pub(super) unsafe fn field_key(&self, msg: &super::MSG) -> Result<bool> {
        let Some(field) = self.child.get().filter(|c| c.hwnd.0 == msg.hwnd) else {
            return Ok(false);
        };
        field.key(
            self,
            &MSG {
                hwnd: field.hwnd,
                message: msg.message,
                wParam: WPARAM(msg.wParam),
                lParam: LPARAM(msg.lParam),
                ..Default::default()
            },
        )
    }
}

impl FieldHost for Port {
    fn closing(&self) -> bool {
        unsafe { GetWindowLongPtrW(HWND(self.hwnd), GWLP_USERDATA) == 0 }
    }

    fn edit(&self, edit: Edit) -> Result<()> {
        self.post_field(self.targets.edit(edit))
    }

    fn submit(&self, field: Field, displayed: u64, revision: u64) -> Result<()> {
        self.post_field(self.targets.submit(field, displayed, revision))
    }

    unsafe fn focused(&self, _: HWND) -> Result<()> {
        self.post_field(self.targets.capture(Input::FieldFocus(true)))
    }

    unsafe fn traverse(&self, _: HWND, back: bool) -> Result<()> {
        self.post_field(self.targets.capture(Input::FieldTab(back)))
    }

    unsafe fn reveal_area(&self, _: RECT, _: Option<bool>) -> Result<()> {
        // Admission excludes every scrolling ancestor.
        Ok(())
    }

    unsafe fn install(&self) -> Result<()> {
        let pending = self.targets.field.lock().unwrap().next.take();
        let Some(Placement {
            face,
            version,
            focused,
            height,
        }) = pending
        else {
            return Ok(());
        };
        if self.child.get().is_none() {
            self.attach(&face, version)?;
        }
        let control = self.child.get().unwrap();
        if control.id != face.field {
            return Err(E_UNEXPECTED.into());
        }
        control.revision.set(version);
        let rgb = |rgba: u32| {
            let [r, g, b, _] = rgba.to_be_bytes();
            COLORREF(u32::from_le_bytes([r, g, b, 0]))
        };
        let colors = face.colors.map(|(paper, text)| Contrast {
            paper: rgb(paper),
            text: rgb(text),
        });
        let recolor = control.line.contrast() != colors;
        control.line.set_contrast(colors);
        let area = face.area;
        let hwnd = control.hwnd;
        let r = RECT {
            left: area.x,
            top: area.y,
            right: area.x + area.w,
            bottom: area.y + area.h,
        };
        control.fit_text(1., GetDpiForWindow(hwnd), r)?;
        let clipped = control.line.set_vertical_clip(r, height);
        if control.area.replace(r) != r {
            SetWindowPos(
                hwnd,
                None,
                area.x,
                area.y,
                area.w,
                area.h,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
        }
        if clipped || recolor {
            control.invalidate(WM_SIZE)?;
        }
        let parent = HWND(self.hwnd);
        if focused && GetFocus() == parent {
            let _ = SetFocus(Some(hwnd));
        } else if !focused && GetFocus() == hwnd {
            let _ = SetFocus(Some(parent));
        }
        Ok(())
    }
}
