use super::*;

#[test]
fn seeded_lift_requires_a_packaged_text_offer_and_copy_grant() {
    struct App<const COPY: bool, const LIFT: bool>;
    impl<const C: bool, const D: bool> exact_windows::Calls for App<C, D> {
        fn call(&mut self, _: &str, _: &[exact_plan::Value], _: exact_windows::Answer) {
            panic!("no calls")
        }
    }
    impl<const C: bool, const D: bool> exact_windows::Sources for App<C, D> {
        const NAMES: &'static [&'static str] = &[];
        const DRAG_TEXT: bool = D;
        const MANIFEST: Option<&'static str> = if C {
            Some(r#"{"grants":["clipboard.write"]}"#)
        } else {
            None
        };
    }
    let source = r##"component App:
  state title = "Café"
  action copy:
    copyText(title)
  view:
    column:
      button "Copy" press=copy
      link href="#reader" testId="card" draggable=true dataTransfer=DataTransfer(text=title) width=120 height=32:
        text "Read or drag"
      text title id="reader"
"##;
    fn open<const C: bool, const D: bool>(src: &str) -> Result<Display<App<C, D>>, String> {
        let plan = contract::compile(src).unwrap();
        Display::with_calls(plan, App, (640, 480), 96, || {})
    }
    assert!(open::<true, false>(source).is_err());
    assert!(open::<false, true>(source).is_err());
    for bad in [
        source.replace("text=title", r#"text=title, html="extra""#),
        source.replace("text=title", r#"text=title, type="x-exact/n", data="id""#),
        source.replace("text=title", r#"files=["assets/a.png"], names=["a.png"]"#),
        source.replace("draggable=true", "draggable=true dragstart=copy"),
        source.replace("draggable=true", "draggable=true springload=true"),
    ] {
        assert_ne!(bad, source);
        assert!(open::<true, true>(&bad).is_err(), "{bad}");
    }
    let mut app = open::<true, true>(source).unwrap();
    let show = |frame, _| Ok(frame);
    app.dispatch(Expose, show).unwrap();
    let node = app.host.find("card").unwrap();
    let page = app.host.presented().unwrap();
    let rect = page.controls.iter().find(|c| c.node == node).unwrap().rect;
    let (x, y) = (rect.x + 4, rect.y + 4);
    app.dispatch(Down(x, y), show).unwrap();
    let offered = app.host.take_drag_source((x as f32, y as f32)).unwrap();
    assert_eq!(offered.text(), "Café");
    assert!(!app.host.pointer_pressed());
}

#[cfg(windows)]
#[allow(dead_code)]
#[path = "../../src/clipboard.rs"]
mod clipboard;
#[cfg(windows)]
#[path = "../../src/win32/ole.rs"]
mod ole;

#[cfg(windows)]
#[test]
fn seeded_lift_ole_reads_one_unicode_format_repeatedly_and_cancels() {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    use windows::Win32::{
        Foundation::*,
        System::{Com::*, Memory::*, Ole::*, SystemServices::*},
    };
    unsafe {
        for bad in [String::new(), "a\0b".into(), "a".repeat(65537)] {
            assert!(ole::data(bad).is_err());
        }
        OleInitialize(None).unwrap();
        let data = ole::data("朝\r\n☕\n🚊\rend".into()).unwrap();
        let formats = data.EnumFormatEtc(DATADIR_GET.0 as u32).unwrap();
        let mut list = [FORMATETC::default(); 2];
        let mut n = 0;
        assert_eq!(formats.Next(&mut list, Some(&mut n)), S_FALSE);
        assert_eq!(n, 1);
        let f = list[0];
        assert_eq!(f.cfFormat, CF_UNICODETEXT.0);
        assert_eq!(f.tymed, TYMED_HGLOBAL.0 as u32);
        assert_eq!(data.QueryGetData(&f), S_OK);
        for bad in [
            FORMATETC {
                cfFormat: CF_HDROP.0,
                ..f
            },
            FORMATETC { lindex: 0, ..f },
            FORMATETC {
                dwAspect: DVASPECT_ICON.0,
                ..f
            },
            FORMATETC {
                tymed: TYMED_ISTREAM.0 as u32,
                ..f
            },
        ] {
            assert!(data.QueryGetData(&bad).is_err());
            assert!(data.GetData(&bad).is_err());
        }
        let expected: Vec<_> = "朝\r\n☕\r\n🚊\r\nend\0".encode_utf16().collect();
        let mut first = data.GetData(&f).unwrap();
        let mut second = data.GetData(&f).unwrap();
        assert_ne!(first.u.hGlobal, second.u.hGlobal);
        for medium in [&mut first, &mut second] {
            let block = medium.u.hGlobal;
            assert!(GlobalSize(block) >= expected.len() * 2);
            let p = GlobalLock(block);
            assert!(!p.is_null());
            assert_eq!(
                std::slice::from_raw_parts(p.cast::<u16>(), expected.len()),
                expected
            );
            let _ = GlobalUnlock(block);
            ReleaseStgMedium(medium);
        }
        let imported = import_in_rich_edit(&data).unwrap();
        assert_eq!(
            imported.replace("\r\n", "\n").replace('\r', "\n"),
            "朝\n☕\n🚊\nend"
        );
        let stop = Arc::new(AtomicBool::new(false));
        let source = ole::source(stop.clone());
        assert_eq!(source.QueryContinueDrag(false, MK_LBUTTON), S_OK);
        assert_eq!(
            source.QueryContinueDrag(true, MK_LBUTTON),
            DRAGDROP_S_CANCEL
        );
        assert_eq!(
            source.QueryContinueDrag(false, MK_RBUTTON),
            DRAGDROP_S_CANCEL
        );
        assert_eq!(
            source.QueryContinueDrag(false, MODIFIERKEYS_FLAGS(0)),
            DRAGDROP_S_DROP
        );
        stop.store(true, Ordering::Release);
        assert_eq!(
            source.QueryContinueDrag(false, MODIFIERKEYS_FLAGS(0)),
            DRAGDROP_S_CANCEL
        );
        drop((data, formats, source));
        OleUninitialize();
    }
}

#[path = "../../src/win32/lift.rs"]
mod lift;

#[test]
fn seeded_lift_needs_a_real_gesture_and_the_same_frame() {
    let mut hold = lift::Press::new((5, 8));
    assert!(!hold.request((15, 8), (4, 6), false));
    assert!(!hold.request((8, 13), (4, 6), true));
    assert!(hold.request((8, 14), (4, 6), true));
    assert!(!hold.request((15, 8), (4, 6), true));
    let ticket = hold.ticket.clone();
    assert!(!ticket.live(0));
    ticket.arm(7);
    assert!(!ticket.live(8));
    assert!(ticket.live(7));
    ticket.offer("First".into());
    assert!(hold.take(8).is_none());
    let mut next = lift::Press::new((5, 8));
    assert!(next.request((-1, 8), (4, 6), true));
    next.ticket.arm(7);
    assert!(next.take(7).is_none());
    next.ticket.offer("Second".into());
    assert_eq!(next.take(7).as_deref(), Some("Second"));
    assert!(next.take(7).is_none());
}

#[cfg(windows)]
fn import_in_rich_edit(
    data: &windows::Win32::System::Com::IDataObject,
) -> windows::core::Result<String> {
    use windows::{
        core::{w, PCWSTR},
        Win32::{
            Foundation::*,
            System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
            UI::{Controls::RichEdit::*, WindowsAndMessaging::*},
        },
    };
    unsafe {
        let library = LoadLibraryExW(w!("msftedit.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let edit = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            MSFTEDIT_CLASS,
            PCWSTR::null(),
            WS_POPUP | WINDOW_STYLE(ES_MULTILINE as u32),
            0,
            0,
            400,
            160,
            None,
            None,
            None,
            None,
        )?;
        let mut ole = None::<IRichEditOle>;
        SendMessageW(
            edit,
            EM_GETOLEINTERFACE,
            None,
            Some(LPARAM(&mut ole as *mut _ as isize)),
        );
        let rich = ole.ok_or(E_NOINTERFACE)?;
        rich.ImportDataObject(data, 0, HGLOBAL::default())?;
        let mut units = [0u16; 128];
        let len = GetWindowTextW(edit, &mut units);
        drop(rich);
        DestroyWindow(edit)?;
        FreeLibrary(library)?;
        Ok(String::from_utf16_lossy(&units[..len as usize]))
    }
}

#[cfg(all(windows, feature = "field-drop"))]
#[test]
fn seeded_drag_unicode_bounds_the_decoded_text_without_opening_the_clipboard() {
    use windows::Win32::System::Memory::*;
    let block = |s: &str| clipboard::unicode(std::iter::once(s)).unwrap();
    unsafe {
        let mixed = block("A\r\n界\n🚆\rB");
        assert_eq!(clipboard::dropped(*mixed).unwrap(), "A\n界\n🚆\nB");
        let lines = "\n".repeat(65_536);
        assert_eq!(clipboard::dropped(*block(&lines)).unwrap(), lines);
        for bad in ["".into(), "a".repeat(65_537), "界".repeat(21_846)] {
            assert!(clipboard::dropped(*block(&bad)).is_err());
        }
        let bad = block("x");
        for unit in [0xd800, 65] {
            let data = GlobalLock(*bad).cast::<u16>();
            assert!(!data.is_null());
            data.write(unit);
            if unit == 65 {
                data.write_bytes(65, GlobalSize(*bad) / 2);
            }
            let _ = GlobalUnlock(*bad);
            assert!(clipboard::dropped(*bad).is_err());
        }
    }
}
