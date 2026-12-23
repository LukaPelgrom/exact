use super::*;
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows_core::{Owned, HRESULT};
#[path = "../desktop/isolated.rs"]
mod isolated;
#[allow(dead_code)]
#[path = "../../src/win32/ole.rs"]
mod offer;
#[path = "window.rs"]
mod window;

#[derive(Default)]
struct Host {
    limit: Cell<Option<usize>>,
    edits: RefCell<Vec<Edit>>,
}

impl FieldHost for Host {
    fn closing(&self) -> bool {
        false
    }
    fn text_drop_limit(&self, _: &Control) -> Option<usize> {
        self.limit.get()
    }
    fn edit(&self, edit: Edit) -> Result<()> {
        self.edits.borrow_mut().push(edit);
        Ok(())
    }
    fn submit(&self, _: Field, _: u64, _: u64) -> Result<()> {
        unreachable!()
    }
    unsafe fn focused(&self, _: HWND) -> Result<()> {
        Ok(())
    }
    unsafe fn reveal_area(&self, _: RECT, _: Option<bool>) -> Result<()> {
        Ok(())
    }
    unsafe fn traverse(&self, _: HWND, _: bool) -> Result<()> {
        unreachable!()
    }
    unsafe fn install(&self) -> Result<()> {
        Ok(())
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { OleUninitialize() }
    }
}

unsafe extern "system" fn dispatch(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, w, l)
}

unsafe fn editor(parent: HWND, host: &Rc<Host>) -> Result<Rc<Control>> {
    let class = WNDCLASSW {
        hInstance: GetModuleHandleW(None)?.into(),
        lpszClassName: w!("ExactField"),
        lpfnWndProc: Some(dispatch),
        ..Default::default()
    };
    assert_ne!(RegisterClassW(&class), 0);
    let face = Face {
        field: Field {
            session: 1,
            generation: 1,
            node: 2,
        },
        label: "Journal".into(),
        initial: "🚆 café".into(),
        multiline: true,
        secure: false,
        read_only: false,
        submit: false,
        spellcheck: false,
        markdown: false,
        placeholder: None,
        colors: None,
        keyboard: None,
        max_length: None,
        area: display::Rect {
            x: 0,
            y: 0,
            w: 402,
            h: 110,
        },
    };
    for (secure, read_only, multiline) in [
        (true, false, true),
        (false, true, true),
        (false, false, false),
    ] {
        let restricted = Face {
            secure,
            read_only,
            multiline,
            ..face.clone()
        };
        let other = Rc::new(Control::new(parent, &restricted, 1, |_| Line::new())?);
        let weak = Rc::downgrade(host);
        assert!(TextReceiver::register(&other, weak).is_err());
        DestroyWindow(other.hwnd)?;
    }
    let control = Rc::new(Control::new(parent, &face, 1, |_| Line::new())?);
    control.set_width(402)?;
    SetWindowPos(
        control.hwnd,
        None,
        4,
        4,
        402,
        110,
        SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
    )?;
    control.store().select_span(3..7)?;
    control.paint()?;
    Ok(control)
}

#[test]
#[ignore = "requires a signed-in Windows desktop"]
fn seeded_drop_copy_inserts_once_and_restores_the_old_selection_on_undo() -> Result<()> {
    let _desktop = isolated::enter()?;
    unsafe {
        OleInitialize(None)?;
        let _apartment = Apartment;
        let parent = window::window()?;
        window::show(parent.0)?;
        let host = Rc::new(Host::default());
        let field = editor(parent.0, &host)?;
        let store = field.store();
        let register = || TextReceiver::register(&field, Rc::<Host>::downgrade(&host));
        let receiver = register()?;
        let target: IDropTarget = receiver.0.to_interface();
        let rect = store.span_rects(0..2)?[0];
        let p = POINTL {
            x: rect.right - 2,
            y: (rect.top + rect.bottom) / 2,
        };
        let data = offer::data("駅\r\n".into())?;
        let before = GetClipboardSequenceNumber();
        let hover = |keys, mut effect| -> Result<_> {
            target.DragEnter(&data, keys, p, &mut effect)?;
            Ok(effect)
        };
        let release = |pos| -> Result<_> {
            let mut effect = DROPEFFECT_COPY;
            target.Drop(&data, MODIFIERKEYS_FLAGS(0), pos, &mut effect)?;
            Ok(effect)
        };
        let focus = GetFocus();
        assert_ne!(focus, field.hwnd);
        assert_eq!(hover(MK_LBUTTON, DROPEFFECT_COPY)?, DROPEFFECT_NONE);
        host.limit.set(Some(64));
        assert_eq!(hover(MK_LBUTTON, DROPEFFECT_MOVE)?, DROPEFFECT_NONE);
        assert_eq!(hover(MK_RBUTTON, DROPEFFECT_COPY)?, DROPEFFECT_NONE);
        let mut effect = DROPEFFECT_COPY;
        target.DragEnter(None, MK_LBUTTON, p, &mut effect)?;
        assert_eq!(effect, DROPEFFECT_NONE);
        effect = DROPEFFECT_COPY;
        target.DragOver(MK_LBUTTON, p, &mut effect)?;
        assert_eq!(effect, DROPEFFECT_NONE);
        assert_eq!(hover(MK_LBUTTON, DROPEFFECT_COPY)?, DROPEFFECT_COPY);
        assert!(field.marker.get().is_some());
        assert_eq!(store.selection(), 3..7);
        assert_eq!(GetFocus(), focus);
        target.DragLeave()?;
        assert!(field.marker.get().is_none());
        assert_eq!(release(p)?, DROPEFFECT_NONE);
        assert_eq!(hover(MK_LBUTTON, DROPEFFECT_COPY)?, DROPEFFECT_COPY);
        let other = POINTL {
            x: rect.left + 1,
            ..p
        };
        assert_eq!(release(other)?, DROPEFFECT_NONE);
        assert_eq!(hover(MK_LBUTTON, DROPEFFECT_COPY)?, DROPEFFECT_COPY);
        let old = field.marker.get().unwrap();
        effect = DROPEFFECT_COPY;
        target.DragOver(MK_LBUTTON, other, &mut effect)?;
        assert_eq!(effect, DROPEFFECT_COPY);
        assert_ne!(field.marker.get().unwrap(), old);
        field.pending.set(Some(Pending {
            target: store.edit_target().unwrap(),
            inputs: VecDeque::from([Input::Unit(65, 1)]),
        }));
        assert_eq!(release(other)?, DROPEFFECT_NONE);
        assert_eq!(field.pending.take().unwrap().inputs.len(), 1);
        assert_eq!(hover(MK_LBUTTON, DROPEFFECT_COPY)?, DROPEFFECT_COPY);
        store.invalidate_geometry();
        assert_eq!(release(p)?, DROPEFFECT_NONE);
        field.paint()?;
        interrupt(&host, &field, &target, p)?;
        host.limit.set(Some(13));
        assert_eq!(hover(MK_LBUTTON, DROPEFFECT_COPY)?, DROPEFFECT_COPY);
        assert_eq!(release(p)?, DROPEFFECT_NONE);
        assert_eq!(store.value()?, "🚆 café");
        assert_eq!(store.selection(), 3..7);
        assert_eq!(store.history_steps(), (false, false));
        assert!(host.edits.borrow().is_empty());

        host.limit.set(Some(14));
        assert_eq!(hover(MK_LBUTTON, DROPEFFECT_COPY)?, DROPEFFECT_COPY);
        assert_eq!(release(p)?, DROPEFFECT_COPY);
        assert_eq!(release(p)?, DROPEFFECT_NONE);
        assert!(field.marker.get().is_none());
        assert_eq!(store.value()?, "🚆駅\n café");
        assert_eq!(store.selection(), 4..4);
        assert_eq!(host.edits.borrow().len(), 1);
        assert_eq!(host.edits.borrow()[0].inserted, "駅\n");
        assert!(store.undo()?);
        assert_eq!(store.value()?, "🚆 café");
        assert_eq!(store.selection(), 3..7);
        assert!(store.redo()?);
        assert_eq!(store.value()?, "🚆駅\n café");
        assert_eq!(GetClipboardSequenceNumber(), before);
        drop(receiver);
        let _new = register()?;
        assert_eq!(hover(MK_LBUTTON, DROPEFFECT_COPY)?, DROPEFFECT_NONE);
    }
    Ok(())
}

#[implement(IContinue, Agile = false)]
struct Owner {
    _text: Owned<HGLOBAL>,
    release: Rc<dyn Fn()>,
}
impl IContinue_Impl for Owner_Impl {
    fn FContinue(&self) -> Result<()> {
        Ok(())
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        (self.release)();
    }
}

#[implement(IDataObject, Agile = false)]
struct Provider {
    get: Box<dyn Fn()>,
    release: Rc<dyn Fn()>,
}

impl IDataObject_Impl for Provider_Impl {
    fn QueryGetData(&self, request: *const FORMATETC) -> HRESULT {
        if unsafe { (*request).cfFormat } == CF_UNICODETEXT.0 {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }
    fn GetData(&self, request: *const FORMATETC) -> Result<STGMEDIUM> {
        self.QueryGetData(request).ok()?;
        (self.get)();
        let block = clipboard::unicode(std::iter::once("x"))?;
        let handle = *block;
        let owner = ComObject::new(Owner {
            _text: block,
            release: self.release.clone(),
        });
        Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: handle },
            pUnkForRelease: std::mem::ManuallyDrop::new(Some(owner.to_interface())),
        })
    }
    fn EnumFormatEtc(&self, _: u32) -> Result<IEnumFORMATETC> {
        Err(E_NOTIMPL.into())
    }
    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, _: *mut FORMATETC) -> HRESULT {
        E_NOTIMPL
    }
    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn SetData(
        &self,
        _: *const FORMATETC,
        _: *const STGMEDIUM,
        _: windows_core::BOOL,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
    fn DUnadvise(&self, _: u32) -> Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

unsafe fn interrupt(
    host: &Rc<Host>,
    field: &Control,
    target: &IDropTarget,
    p: POINTL,
) -> Result<()> {
    for step in 0..4 {
        let gets = Rc::new(Cell::new(0));
        let releases = Rc::new(Cell::new(0));
        let data: IDataObject = Provider {
            get: {
                let count = gets.clone();
                let target = target.clone();
                let store = field.store();
                Box::new(move || {
                    count.set(count.get() + 1);
                    match step {
                        0 => {
                            let _ = target.DragLeave();
                        }
                        1 => {
                            let _ = store.select_span(0..0);
                            let _ = store.select_span(3..7);
                        }
                        2 => store.invalidate_geometry(),
                        _ => (),
                    }
                })
            },
            release: {
                let count = releases.clone();
                let host = host.clone();
                Rc::new(move || {
                    count.set(count.get() + 1);
                    if step == 3 {
                        host.limit.set(None);
                    }
                })
            },
        }
        .into();
        let mut effect = DROPEFFECT_COPY;
        let old = field.store().service_epoch();
        target.DragEnter(&data, MK_LBUTTON, p, &mut effect)?;
        assert_eq!(effect, DROPEFFECT_COPY);
        target.DragOver(MK_LBUTTON, p, &mut effect)?;
        assert_eq!(effect, DROPEFFECT_COPY);
        assert_eq!(gets.get(), 0);
        target.Drop(&data, MODIFIERKEYS_FLAGS(0), p, &mut effect)?;
        assert_eq!((gets.get(), releases.get()), (1, 1));
        if step == 1 {
            assert_ne!(old, field.store().service_epoch());
        }
        assert_eq!(effect, DROPEFFECT_NONE, "step {step}");
        assert!(field.marker.get().is_none());
        assert_eq!(field.store().value()?, "🚆 café");
        assert_eq!(field.store().selection(), 3..7);
        assert!(host.edits.borrow().is_empty());
        field.paint()?;
    }
    Ok(())
}
