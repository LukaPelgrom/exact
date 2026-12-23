use super::*;
use windows::Win32::UI::Accessibility::*;

#[cfg(feature = "format-bar")]
#[test]
fn seeded_format_bar_matches_the_menu() {
    let commands = Control::markdown_commands().collect::<Vec<_>>();
    for (button, menu) in [
        ("Strike", "&Strikethrough"),
        ("Tasks", "Task &list\tCtrl+Shift+T"),
        ("Check", "Chec&k or uncheck task\tCtrl+Shift+Enter"),
        ("Link", "&Add or remove link\tCtrl+K"),
    ] {
        let (id, _) = Control::markdown_buttons()
            .find(|(_, caption)| *caption == button)
            .expect(button);
        let (_, label) = commands.iter().find(|(key, _)| *key == id).unwrap();
        assert_eq!(unsafe { label.to_string() }.unwrap(), menu);
    }
}

const CLIENT: &str = "EXACT_TEST_REVIEW_BUTTON";

#[cfg(feature = "documents")]
#[test]
fn seeded_switch_advances_a_pending_save_but_does_not_retry_a_conflict() {
    use std::{fs, time::Duration};
    let source = include_str!("../../../../../apps/notes/document/app.contract");
    let plan = contract::compile(source).unwrap();
    let mut form = FormPlan::decode(&plan.encode())
        .unwrap()
        .open((640, 480))
        .unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Camp.md");
    let file = crate::files::Document::New(path.clone());
    let mut saves = save::Saves::open(&mut form, Some(file)).unwrap();
    saves.expedite();
    assert!(saves.wait().is_none());
    let page = form.stage().unwrap();
    let field = &page.fields[0];
    let mut input = exact_windows_editor::Document::new(field.field, page.revision, "").unwrap();
    form.present(page.painted).unwrap();
    form.edit(input.replace(0..0, "Camp").unwrap().unwrap())
        .unwrap();
    saves.changed();
    saves.expedite();
    assert_eq!(saves.wait(), Some(Duration::ZERO));
    saves.checkpoint(&mut form);
    assert_eq!(fs::read_to_string(&path).unwrap(), "Camp");
    form.edit(input.replace(4..4, "!").unwrap().unwrap())
        .unwrap();
    saves.changed();
    fs::write(&path, "Outside").unwrap();
    saves.expedite();
    saves.checkpoint(&mut form);
    assert_eq!(fs::read_to_string(&path).unwrap(), "Outside");
    fs::write(&path, "Camp").unwrap();
    saves.expedite();
    assert!(saves.wait().is_none());
    saves.checkpoint(&mut form);
    assert_eq!(fs::read_to_string(&path).unwrap(), "Camp");
    saves.write(&mut form, false);
    assert_eq!(fs::read_to_string(path).unwrap(), "Camp!");
}

#[cfg(feature = "documents")]
#[test]
fn seeded_replace_all_visits_original_text_once_and_refuses_partial_results() {
    let replace = |text: &str, term: &str, insert: &str, ignore| unsafe {
        find::replace_all(
            &text.encode_utf16().collect::<Vec<_>>(),
            &term.encode_utf16().collect::<Vec<_>>(),
            &insert.encode_utf16().collect::<Vec<_>>(),
            ignore,
        )
    };
    assert_eq!(
        replace("aaa", "aa", "aaaa", false),
        Some(("aaaaa".into(), 1))
    );
    assert_eq!(replace("AAxxaa", "aa", "", false), Some(("AAxx".into(), 1)));
    assert_eq!(replace("Aa🙂aA", "aa", "", true), Some(("🙂".into(), 2)));
    let text = " ".repeat(4095) + "🙂!";
    assert_eq!(
        replace(&text, "🙂", "X", true),
        Some((" ".repeat(4095) + "X!", 1))
    );
    let limit = 128 * 1024;
    let full = "a".repeat(limit);
    assert_eq!(
        replace(&full, "a", "b", false),
        Some(("b".repeat(limit), limit))
    );
    assert_eq!(replace(&full, "a", "bb", true), None);
    assert_eq!(replace(&(full + "a"), "a", "", true), None);
    assert_eq!(replace("x", "", "a", true), None);
    assert_eq!(
        replace(&"a".repeat(limit / 2), "a", "bb", false).unwrap().1,
        limit / 2
    );
    assert_eq!(
        replace(&"a".repeat(limit), &("a".repeat(510) + "b"), "", true)
            .unwrap()
            .1,
        0
    );
}

#[cfg(feature = "documents")]
#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_save_retries_a_locked_note_without_closing() -> Result<()> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Walk.md");
    std::fs::write(&path, "").unwrap();
    reflow::run(
        include_str!("../../../../../apps/notes/document/app.contract"),
        Trial::Save(&path),
    )
}

#[cfg(feature = "documents")]
pub(super) unsafe fn check_save(
    window: &Window,
    events: &Receiver<Event>,
    form: &mut Form,
    mut saves: save::Saves,
    path: &std::path::Path,
) -> Result<()> {
    use std::{fs, os::windows::fs::OpenOptionsExt};
    let block_save = || {
        fs::File::options()
            .read(true)
            .share_mode(windows::Win32::Storage::FileSystem::FILE_SHARE_READ.0)
            .open(path)
            .unwrap()
    };
    let reader = block_save();
    window.activate(0);
    let note = &window.children().fields[0];
    let menu = GetMenu(window.hwnd);
    assert!(!menu.is_invalid(), "missing document menu");
    let file = GetSubMenu(menu, 0);
    let command = |menu: HMENU, shortcut: &str| {
        (0..GetMenuItemCount(Some(menu)))
            .find_map(|i| {
                let mut name = [0; 64];
                let n = GetMenuStringW(menu, i as u32, Some(&mut name), MF_BYPOSITION);
                String::from_utf16_lossy(&name[..n as usize])
                    .ends_with(shortcut)
                    .then(|| GetMenuItemID(menu, i))
            })
            .unwrap_or_else(|| panic!("missing {shortcut}"))
    };
    let new = command(file, "\tCtrl+N");
    let open = command(file, "\tCtrl+O");
    let write = command(file, "\tCtrl+S");
    let branch = command(file, "\tCtrl+Shift+S");
    let close = command(file, "\tCtrl+W");
    assert_eq!(new, u32::from(VK_N.0));
    assert!(![open, write, branch, close].contains(&new));
    assert!(![open, write, close].contains(&branch));
    reflow::press_key(window, note, VK_S, true, true, 0x40000002)?;
    assert!(!window.picker.active());
    assert!(open != write && write != close && close != open);
    let mut save = |ch: char| -> Result<()> {
        note.handle(window, WM_CHAR, WPARAM(ch as usize), LPARAM(1))?;
        reflow::press_key(window, note, VK_S, true, false, 1)?;
        reflow::press_key(window, note, VK_S, true, false, 0x40000002)?;
        let mut input = events.try_iter().filter(|e| !matches!(e, Event::Paint(_)));
        let Some(Event::Edit(edit)) = input.next() else {
            panic!("missing edit")
        };
        form.edit(edit).unwrap();
        saves.changed();
        assert!(matches!(input.next(), Some(Event::Save)), "missing save");
        saves.write(form, false);
        assert!(saves.wait().is_none());
        assert!(input.next().is_none(), "held shortcut saved twice");
        Ok(())
    };
    save('A')?;
    assert_eq!(fs::read(path).unwrap(), b"");
    drop(reader);
    save('B')?;
    assert_eq!(fs::read(path).unwrap(), b"AB");
    note.handle(window, WM_CHAR, WPARAM('C' as usize), LPARAM(1))?;
    window.handle(window.hwnd, WM_ACTIVATEAPP, WPARAM(0), LPARAM(0))?;
    window.handle(window.hwnd, WM_ACTIVATEAPP, WPARAM(1), LPARAM(0))?;
    window.handle(window.hwnd, WM_COMMAND, WPARAM(write as usize), LPARAM(0))?;
    let mut input = events.try_iter().filter(|e| !matches!(e, Event::Paint(_)));
    let Some(Event::Edit(edit)) = input.next() else {
        panic!("missing edit before menu save")
    };
    form.edit(edit).unwrap();
    assert!(matches!(input.next(), Some(Event::Deactivate)));
    assert!(matches!(input.next(), Some(Event::Save)));
    saves.write(form, false);
    assert_eq!(fs::read(path).unwrap(), b"ABC");
    let search = GetSubMenu(menu, 2);
    assert!(!search.is_invalid(), "missing Search menu");
    assert_eq!(command(search, "\tCtrl+F"), u32::from(VK_F.0));
    #[cfg(feature = "note-search")]
    assert_ne!(command(search, "\tCtrl+Shift+F"), u32::from(VK_F.0));
    assert_eq!(command(search, "\tCtrl+H"), u32::from(VK_H.0));
    check_replace(window, note)?;
    for value in ["A🐝bC", "ABC"] {
        let Some(Event::Edit(edit)) = input.next() else {
            panic!("missing Replace or Undo")
        };
        form.edit(edit).unwrap();
        saves.write(form, false);
        assert_eq!(fs::read_to_string(path).unwrap(), value);
    }
    assert!(input.next().is_none());
    let format = GetSubMenu(menu, 1);
    assert!(!format.is_invalid(), "missing Format menu");
    let prepare = || {
        window.handle(
            window.hwnd,
            WM_INITMENUPOPUP,
            WPARAM(format.0 as usize),
            LPARAM(1),
        )
    };
    let store = note.store();
    #[cfg(feature = "format-bar")]
    {
        store.select_span(1..3)?;
        let button = |label| FindWindowExW(Some(window.hwnd), None, w!("Button"), label).unwrap();
        let bold = button(w!("Bold"));
        let italic = button(w!("Italic"));
        let code = button(w!("Code"));
        for (target, expected) in [(bold, "A**BC**"), (italic, "A*BC*"), (code, "A`BC`")] {
            assert!(IsWindowVisible(target).as_bool());
            reflow::press_key(window, note, VK_TAB, false, false, 1)?;
            assert_eq!(GetFocus(), bold);
            let _ = SetFocus(Some(target));
            SendMessageW(target, BM_CLICK, None, None);
            assert_eq!(GetFocus(), note.hwnd);
            assert_eq!(store.value()?, expected);
            assert_eq!(store.selected_text()?, "BC");
            reflow::press_key(window, note, VK_Z, true, false, 1)?;
            assert_eq!(store.value()?, "ABC");
            assert_eq!(store.selection(), 1..3);
            for saved in [expected, "ABC"] {
                let Some(Event::Edit(edit)) = input.next() else {
                    panic!("missing toolbar edit or undo")
                };
                form.edit(edit).unwrap();
                saves.write(form, false);
                assert_eq!(fs::read_to_string(path).unwrap(), saved);
            }
        }
        window.tab(Some(note.hwnd), false)?;
        store.select_span(0..1)?;
        SendMessageW(bold, BM_CLICK, None, None);
        assert_eq!(store.value()?, "ABC", "format applied to a new selection");
        assert!(input.next().is_none());
        assert_eq!(GetFocus(), note.hwnd);
        let view = Viewport::read(window.hwnd)?;
        let area = note.area.get();
        let small = RECT {
            right: area.left + 1,
            ..area
        };
        let large = Viewport {
            text_scale: 2.,
            ..view
        };
        window.tab(Some(note.hwnd), false)?;
        assert_eq!(window.fit_toolbar(large, small)?, small);
        assert_eq!(GetFocus(), note.hwnd);
        assert!(!IsWindowVisible(bold).as_bool());
        let restored = window.fit_toolbar(view, area)?;
        assert!(restored.top > area.top);
        assert!(IsWindowVisible(bold).as_bool());
    }
    store.select_span(0..1)?;
    prepare()?;
    let bold = command(format, "\tCtrl+B");
    let apply = || window.handle(window.hwnd, WM_COMMAND, WPARAM(bold as usize), LPARAM(0));
    store.select_span(1..3)?;
    apply()?;
    assert_eq!(
        store.value()?,
        "ABC",
        "selection changed during menu tracking"
    );
    prepare()?;
    apply()?;
    assert_eq!(store.value()?, "A**BC**");
    assert_eq!(store.selected_text()?, "BC");
    let Some(Event::Edit(edit)) = input.next() else {
        panic!("missing format edit")
    };
    form.edit(edit).unwrap();
    assert!(input.next().is_none());
    saves.write(form, false);
    assert_eq!(fs::read(path).unwrap(), b"A**BC**");
    reflow::press_key(window, note, VK_Z, true, false, 1)?;
    assert_eq!(store.value()?, "ABC");
    assert_eq!(store.selection(), 1..3);
    let Some(Event::Edit(undo)) = input.next() else {
        panic!("missing undo before Save As")
    };
    form.edit(undo).unwrap();
    for (label, prefix) in [
        ("Heading &1", "# "),
        ("Heading &2", "## "),
        ("Heading &3", "### "),
        ("B&ulleted list", "- "),
        ("&Numbered list", "1. "),
        ("Block &quote", "> "),
        ("In&crease indent", "  "),
    ] {
        prepare()?;
        let id = command(format, label);
        window.handle(window.hwnd, WM_COMMAND, WPARAM(id as usize), LPARAM(0))?;
        assert_eq!(store.value()?, format!("{prefix}ABC"));
        assert_eq!(store.selected_text()?, "BC");
        reflow::press_key(window, note, VK_Z, true, false, 1)?;
        assert_eq!(store.value()?, "ABC");
        assert_eq!(store.selection(), 1..3);
        for _ in 0..2 {
            let Some(Event::Edit(edit)) = input.next() else {
                panic!("missing paragraph edit or undo for {label}")
            };
            form.edit(edit).unwrap();
        }
        assert!(input.next().is_none());
    }
    assert_ne!(
        command(format, "In&crease indent"),
        command(format, "&Decrease indent")
    );
    let go = command(search, "\tCtrl+G");
    assert_eq!(go, u32::from(VK_G.0));
    let next = command(search, "\tCtrl+Page Down");
    let previous = command(search, "\tCtrl+Page Up");
    store.insert("BC\n## D\n# E")?;
    note.finish_input(window)?;
    window.handle(window.hwnd, WM_COMMAND, WPARAM(next as usize), LPARAM(0))?;
    assert_eq!(store.selection(), 7..7);
    reflow::press_key(window, note, VK_NEXT, true, false, 1)?;
    reflow::press_key(window, note, VK_NEXT, true, false, 0x40000002)?;
    assert_eq!(store.selection(), 11..11);
    window.handle(
        window.hwnd,
        WM_COMMAND,
        WPARAM(previous as usize),
        LPARAM(0),
    )?;
    assert_eq!(store.selection(), 7..7);
    reflow::press_key(window, note, VK_PRIOR, true, false, 1)?;
    assert_eq!(store.selection(), 11..11);
    check_outline(window, note)?;
    reflow::press_key(window, note, VK_Z, true, false, 1)?;
    assert_eq!(store.value()?, "ABC");
    for _ in 0..2 {
        let Some(Event::Edit(edit)) = input.next() else {
            panic!("missing insertion or undo")
        };
        form.edit(edit).unwrap();
    }
    assert!(input.next().is_none(), "navigation edited the note");
    saves.changed();
    assert!(saves.wait().is_some(), "autosave stayed disabled");
    let taken = path.with_file_name("Occupied.md");
    fs::write(&taken, "Keep").unwrap();
    saves.save_as(form, &taken);
    assert_eq!(fs::read(&taken).unwrap(), b"Keep");
    assert!(saves.wait().is_some(), "lost the original save deadline");
    let copy = path.with_file_name("Walk 日本.md");
    let reader = block_save();
    saves.write(form, false);
    saves.save_as(form, &taken);
    assert!(saves.wait().is_none());
    assert_eq!(fs::read(&taken).unwrap(), b"Keep");
    saves.save_as(form, &copy);
    drop(reader);
    assert_eq!(fs::read(&copy).unwrap(), b"ABC");
    assert_eq!(fs::read(path).unwrap(), b"A**BC**");
    assert!(saves.wait().is_none());
    assert_eq!(store.selection(), 1..3);
    assert_eq!(GetFocus(), note.hwnd);
    reflow::press_key(window, note, VK_W, true, false, 0x40000002)?;
    assert!(!window.closing());
    reflow::press_key(window, note, VK_W, true, false, 1)?;
    assert!(window.closing());
    window.finish_close()?;
    assert!(events.try_iter().any(|e| matches!(e, Event::Close)));
    Ok(())
}

#[cfg(feature = "documents")]
unsafe fn check_outline(window: &Window, note: &Control) -> Result<()> {
    use windows::Win32::UI::Controls::{LVM_GETITEMCOUNT, LVM_GETNEXTITEM, LVNI_SELECTED};
    let store = note.store();
    let key = |key: VIRTUAL_KEY| MSG {
        hwnd: GetFocus(),
        message: WM_KEYDOWN,
        wParam: WPARAM(key.0 as usize),
        lParam: LPARAM(1),
        ..Default::default()
    };
    let open = || -> Result<()> {
        reflow::press_key(window, note, VK_G, true, false, 1)?;
        let list = GetFocus();
        assert_ne!(list, note.hwnd);
        let end = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut msg = MSG::default();
        while SendMessageW(list, LVM_GETITEMCOUNT, None, None).0 != 2 {
            assert!(std::time::Instant::now() < end, "outline did not open");
            if PeekMessageW(&mut msg, Some(window.hwnd), WM_TIMER, WM_TIMER, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            } else {
                MsgWaitForMultipleObjectsEx(None, 100, QS_TIMER, MWMO_INPUTAVAILABLE);
            }
        }
        assert_eq!(
            SendMessageW(
                list,
                LVM_GETNEXTITEM,
                Some(WPARAM(usize::MAX)),
                Some(LPARAM(LVNI_SELECTED as isize))
            )
            .0,
            1
        );
        assert!(window.outline_key(&key(VK_HOME))?);
        Ok(())
    };
    open()?;
    assert!(window.outline_key(&key(VK_ESCAPE))?);
    assert_eq!(GetFocus(), note.hwnd);
    assert_eq!(store.selection(), 11..11);
    open()?;
    store.select_span(3..3)?;
    assert!(window.outline_key(&key(VK_RETURN))?);
    assert_eq!(store.selection(), 3..3);
    store.select_span(11..11)?;
    open()?;
    assert!(window.outline_key(&key(VK_RETURN))?);
    assert_eq!(GetFocus(), note.hwnd);
    assert_eq!(store.selection(), 7..7);
    Ok(())
}

#[cfg(feature = "documents")]
unsafe fn check_replace(window: &Window, note: &Control) -> Result<()> {
    use windows::Win32::UI::Controls::{edt1, edt2, psh1};
    let store = note.store();
    store.select_span(0..1)?;
    reflow::press_key(window, note, VK_H, true, false, 1)?;
    let dialog = GetLastActivePopup(window.hwnd);
    assert_ne!(dialog, window.hwnd, "Ctrl+H should open Replace");
    assert_eq!(GetWindow(dialog, GW_OWNER)?, window.hwnd);
    SetDlgItemTextW(dialog, edt1 as i32, w!("b"))?;
    SetDlgItemTextW(dialog, edt2 as i32, w!("🐝b"))?;
    let replace = GetDlgItem(Some(dialog), psh1 as i32)?;
    SendMessageW(replace, BM_CLICK, None, None);
    assert_eq!(store.value()?, "ABC", "wrong selection was edited");
    assert_eq!(store.selection(), 1..2);
    SendMessageW(replace, BM_CLICK, None, None);
    assert_eq!(store.value()?, "A🐝bC");
    assert_eq!(store.selection(), 4..4, "matched newly inserted text");
    SendMessageW(dialog, WM_CLOSE, None, None);
    window.activate(0);
    reflow::press_key(window, note, VK_Z, true, false, 1)?;
    assert_eq!(store.value()?, "ABC");
    assert_eq!(store.selection(), 1..2);
    Ok(())
}

#[cfg(feature = "documents")]
#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_find_wraps_in_both_directions_without_editing() -> Result<()> {
    let source = include_str!("../../letter.contract")
        .replace("textarea value", r#"textarea markup="markdown" value"#)
        .replace("A walk by the river?", "☕ Tea 🍵 tea.");
    reflow::run(&source, Trial::Markdown(check_find))
}

#[cfg(feature = "documents")]
unsafe fn check_find(window: &Window) -> Result<()> {
    use windows::Win32::UI::Controls::{chx2, edt1};
    let note = &window.children().fields[1];
    window.activate(1);
    let store = note.store();
    store.select_span(0..0)?;
    reflow::press_key(window, note, VK_F, true, false, 1)?;
    let dialog = GetLastActivePopup(window.hwnd);
    assert_ne!(dialog, window.hwnd);
    assert_eq!(GetWindow(dialog, GW_OWNER)?, window.hwnd);
    SetDlgItemTextW(dialog, edt1 as i32, w!("tea"))?;
    let button = GetDlgItem(Some(dialog), IDOK.0)?;
    SendMessageW(button, BM_CLICK, None, None);
    assert_eq!(store.selection(), 2..5);
    SendMessageW(dialog, WM_CLOSE, None, None);
    window.activate(1);
    for (shift, at) in [(false, 9..12), (false, 2..5), (true, 9..12)] {
        reflow::press_key(window, note, VK_F3, false, shift, 1)?;
        assert_eq!(store.selection(), at);
    }
    store.select_span(3..3)?;
    reflow::press_key(window, note, VK_F, true, false, 1)?;
    let dialog = GetLastActivePopup(window.hwnd);
    assert_eq!(GetWindow(dialog, GW_OWNER)?, window.hwnd);
    SetDlgItemTextW(dialog, edt1 as i32, w!("Tea"))?;
    let case = GetDlgItem(Some(dialog), chx2 as i32)?;
    SendMessageW(case, BM_CLICK, None, None);
    let button = GetDlgItem(Some(dialog), IDOK.0)?;
    SendMessageW(button, BM_CLICK, None, None);
    assert_eq!(
        store.selection(),
        2..5,
        "wrapped through the starting caret"
    );
    SendMessageW(dialog, WM_CLOSE, None, None);
    assert_eq!(store.value()?, "☕ Tea 🍵 tea.");
    assert_eq!(store.history_steps(), (false, false));
    Ok(())
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_formatting_preserves_selected_text_and_undo() -> Result<()> {
    let source = include_str!("../../letter.contract")
        .replace("textarea value", r#"textarea markup="markdown" value"#)
        .replace("A walk by the river?", r"City 🌳\n\nTea 🍵 now");
    reflow::run(&source, Trial::Markdown(check_formatting))
}

#[cfg(feature = "markdown")]
unsafe fn check_formatting(window: &Window) -> Result<()> {
    window.activate(1);
    let note = &window.children().fields[1];
    let store = note.store();
    let press = |key| reflow::press_key(window, note, key, true, false, 1);
    let original = "City 🌳\n\nTea 🍵 now";
    store.select_span(9..15)?;
    for (key, marker) in [(VK_B, "**"), (VK_I, "*")] {
        let styled = format!("City 🌳\n\n{marker}Tea 🍵{marker} now");
        press(key)?;
        assert_eq!(store.value()?, styled);
        assert_eq!(store.selected_text()?, "Tea 🍵");
        press(VK_Z)?;
        assert_eq!(store.value()?, original);
        assert_eq!(store.selection(), 9..15);
        press(VK_Y)?;
        assert_eq!(store.value()?, styled);
        assert_eq!(store.selected_text()?, "Tea 🍵");
        press(key)?;
        assert_eq!(store.value()?, original);
        assert_eq!(store.selection(), 9..15);
    }
    let chord = |key| reflow::press_key(window, note, key, true, true, 1);
    store.select_span(0..19)?;
    chord(VK_T)?;
    let tasks = "- [ ] City 🌳\n\n- [ ] Tea 🍵 now";
    assert_eq!(store.value()?, tasks);
    assert_eq!(store.selection(), 6..31);
    press(VK_Z)?;
    assert_eq!(store.value()?, original);
    assert_eq!(store.selection(), 0..19);
    press(VK_Y)?;
    store.select_span(21..27)?;
    chord(VK_RETURN)?;
    reflow::press_key(window, note, VK_RETURN, true, true, 0x40000002)?;
    assert_eq!(store.value()?, "- [ ] City 🌳\n\n- [x] Tea 🍵 now");
    assert_eq!(store.selected_text()?, "Tea 🍵");
    press(VK_Z)?;
    assert_eq!(store.value()?, tasks);
    let choose = |shortcut: &str| {
        note.menu_with(window, LPARAM(-1), |menu, _| {
            (0..GetMenuItemCount(Some(menu)))
                .find_map(|i| {
                    let mut name = [0; 96];
                    let n = GetMenuStringW(menu, i as u32, Some(&mut name), MF_BYPOSITION);
                    String::from_utf16_lossy(&name[..n as usize])
                        .ends_with(shortcut)
                        .then(|| GetMenuItemID(menu, i))
                })
                .expect("missing formatting command")
        })
    };
    choose("Ctrl+Shift+Enter")?;
    let checked = "- [ ] City 🌳\n\n- [x] Tea 🍵 now";
    assert_eq!(store.value()?, checked);
    store.select_span(31..31)?;
    let enter = |shift, flags| reflow::press_key(window, note, VK_RETURN, false, shift, flags);
    enter(false, 1)?;
    assert_eq!(store.value()?, format!("{checked}\n- [ ] "));
    assert_eq!(store.selection(), 38..38);
    enter(false, 1)?;
    assert_eq!(store.value()?, format!("{checked}\n"));
    assert_eq!(store.selection(), 32..32);
    press(VK_Z)?;
    assert_eq!(store.value()?, format!("{checked}\n- [ ] "));
    press(VK_Z)?;
    assert_eq!(store.value()?, checked);
    assert_eq!(store.selection(), 31..31);
    store.select_span(28..28)?;
    enter(false, 1)?;
    assert_eq!(store.value()?, "- [ ] City 🌳\n\n- [x] Tea 🍵 \n- [ ] now");
    assert_eq!(store.selection(), 35..35);
    press(VK_Z)?;
    assert_eq!(store.value()?, checked);
    assert_eq!(store.selection(), 28..28);
    store.select_span(31..31)?;
    for (shift, flags) in [(true, 1), (false, 0x40000001)] {
        enter(shift, flags)?;
        assert_eq!(store.value()?, format!("{checked}\n"));
        press(VK_Z)?;
    }
    store.select_span(0..31)?;
    choose("Ctrl+Shift+T")?;
    assert_eq!(store.value()?, original);
    store.select_span(9..15)?;
    press(VK_K)?;
    reflow::press_key(window, note, VK_K, true, false, 0x40000001)?;
    assert_eq!(store.value()?, "City 🌳\n\n[Tea 🍵]() now");
    assert_eq!(store.selection(), 18..18);
    store.insert("menu.md")?;
    store.select_span(10..16)?;
    choose("Ctrl+K")?;
    assert_eq!(store.value()?, original);
    assert_eq!(store.selection(), 9..15);
    store.select_span(19..19)?;
    press(VK_B)?;
    assert_eq!(store.selection(), 21..21);
    store.insert("!")?;
    assert_eq!(store.value()?, format!("{original}**!**"));
    Ok(())
}

#[cfg(all(feature = "gpu-fields", feature = "markdown"))]
#[test]
#[ignore = "run alone in a signed-in Windows session with hardware Direct2D"]
fn seeded_markdown_restores_the_field_device() -> Result<()> {
    let source = include_str!("../../letter.contract")
        .replace("textarea value", r#"textarea markup="markdown" value"#)
        .replace("A walk by the river?", "*Rain* after ~~lunch~~ **today**");
    reflow::run(&source, Trial::Recovery)
}

#[test]
#[ignore = "run alone on Windows with the form window hidden"]
fn seeded_hidden_submit_honors_key_order_and_undo() {
    if let Ok(handle) = std::env::var(CLIENT) {
        unsafe {
            let button = HWND(handle.parse::<usize>().unwrap() as _);
            let mut pid = 0;
            GetWindowThreadProcessId(button, Some(&mut pid));
            assert_ne!(pid, std::process::id());
            assert_ne!(pid, 0);
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let result = inspect(button, pid);
            CoUninitialize();
            result.unwrap();
        }
        return;
    }
    let source = include_str!("../../contact.contract");
    let plan = FormPlan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    unsafe {
        exact_windows::with_window(Some(root), |hwnd| {
            check_form(HWND(hwnd), plan, Trial::Submit).map_err(|e| e.to_string())
        })
        .unwrap();
        UnregisterClassW(
            w!("ExactField"),
            Some(GetModuleHandleW(None).unwrap().into()),
        )
        .unwrap();
    }
}

pub(super) unsafe fn check_submit(
    window: &Window,
    form: &mut Form,
    events: &Receiver<Event>,
) -> Result<()> {
    let field = &window.children().fields[2];
    assert!(!IsWindowVisible(window.hwnd).as_bool());
    window.activate(2);
    assert_eq!(GetFocus(), field.hwnd);
    let type_digit = |ch: char| field.handle(window, WM_CHAR, WPARAM(ch as usize), LPARAM(1));
    let enter = |flags| {
        field.key(
            window,
            &MSG {
                hwnd: field.hwnd,
                message: WM_KEYDOWN,
                wParam: WPARAM(VK_RETURN.0 as usize),
                lParam: LPARAM(flags),
                ..Default::default()
            },
        )
    };
    type_digit('4')?;
    assert!(enter(1)?);
    type_digit('5')?;
    assert!(enter(0x40000002)?);
    let drain = |form: &mut Form| {
        let mut count = 0;
        for event in events.try_iter() {
            match event {
                Event::Edit(edit) => form.edit(edit).unwrap(),
                Event::Submit {
                    field,
                    displayed,
                    revision,
                } => {
                    form.submit(field, displayed, revision).unwrap();
                    count += 1;
                }
                Event::Paint(_) => (),
                Event::Press { button, displayed } => {
                    form.press(button, displayed).unwrap();
                    count += 1;
                }
                _ => panic!("unexpected form action during submit"),
            }
        }
        count
    };
    assert_eq!(drain(form), 1);
    let presented = |text: &str, reviewed: &str, form: &mut Form| {
        for _ in 0..3 {
            let page = form.stage().unwrap();
            if !form.present(page.painted).unwrap() {
                assert!(page
                    .labels
                    .iter()
                    .any(|l| l.text == format!("Reviewing party of {reviewed}")));
                assert!(page.labels.iter().any(|l| l.text == text));
                return;
            }
        }
        panic!("pending form revision");
    };
    presented("45", "4", form);
    assert_eq!(field.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
    assert_eq!(drain(form), 0);
    presented("4", "4", form);
    assert_eq!(GetFocus(), field.hwnd);

    let button = window.children().buttons[0].hwnd;
    let fields = &window.children().fields;
    let key = |key: VIRTUAL_KEY, flags| MSG {
        hwnd: button,
        message: WM_KEYDOWN,
        wParam: WPARAM(key.0 as usize),
        lParam: LPARAM(flags),
        ..Default::default()
    };
    type_digit('2')?;
    window.tab(Some(field.hwnd), false)?;
    assert_eq!(GetFocus(), fields[3].hwnd);
    window.tab(Some(fields[3].hwnd), false)?;
    assert_eq!(GetFocus(), button);
    assert_eq!(window.last.get(), button);
    window.command(WPARAM(0), LPARAM(field.hwnd.0 as isize))?;
    window.command(WPARAM(1), LPARAM(button.0 as isize))?;
    window.command(WPARAM(0), LPARAM(0))?;
    SendMessageW(button, BM_CLICK, None, None);
    assert_eq!(drain(form), 1);
    presented("42", "42", form);

    assert!(window.button_key(&key(VK_TAB, 1))?);
    assert_eq!(GetFocus(), fields[0].hwnd);
    window.tab(Some(fields[0].hwnd), true)?;
    assert_eq!(GetFocus(), button);
    assert!(window.button_key(&key(VK_RETURN, 1))?);
    assert!(window.button_key(&key(VK_RETURN, 0x40000001))?);
    assert_eq!(drain(form), 1);
    assert!(!window.button_key(&key(VK_SPACE, 1))?);
    SendMessageW(
        button,
        WM_KEYDOWN,
        Some(WPARAM(VK_SPACE.0 as usize)),
        Some(LPARAM(1)),
    );
    SendMessageW(
        button,
        WM_KEYUP,
        Some(WPARAM(VK_SPACE.0 as usize)),
        Some(LPARAM(0xc0000001)),
    );
    assert_eq!(drain(form), 1);
    check_access(button);
    Ok(())
}

unsafe fn check_access(button: HWND) {
    use std::os::windows::io::AsRawHandle;
    use std::process::Command;
    use std::time::{Duration, Instant};

    let mut client = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            thread::current().name().unwrap(),
            "--nocapture",
        ])
        .env(CLIENT, (button.0 as usize).to_string())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(40);
    while client.try_wait().unwrap().is_none() {
        let left = deadline
            .saturating_duration_since(Instant::now())
            .as_millis();
        if left == 0 {
            let _ = client.kill();
            let _ = client.wait();
            panic!("timed out reading the button through UI Automation");
        }
        let mut msg = MSG::default();
        if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            assert_ne!(msg.message, WM_QUIT);
            DispatchMessageW(&msg);
        } else {
            MsgWaitForMultipleObjectsEx(
                Some(&[HANDLE(client.as_raw_handle())]),
                left as u32,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
        }
    }
    assert!(client.wait().unwrap().success());
}

unsafe fn inspect(button: HWND, pid: u32) -> Result<()> {
    let start = std::time::Instant::now();
    let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
    let ready = start.elapsed();
    let review = automation.ElementFromHandle(button)?;
    let found = start.elapsed();
    assert_eq!(review.CurrentProcessId()? as u32, pid);
    assert_eq!(review.CurrentControlType()?, UIA_ButtonControlTypeId);
    assert_eq!(review.CurrentName()?.to_string(), "Review");
    review.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?;
    eprintln!(
        "UI Automation client ready at {ready:?}, button at {found:?}, properties at {:?}",
        start.elapsed()
    );
    Ok(())
}

pub(super) unsafe fn text_provider(note: &Control) -> Result<ITextProvider2> {
    note.automation()?
        .GetPatternProvider(UIA_TextPattern2Id)?
        .cast()
}

#[cfg(feature = "markdown")]
pub(super) unsafe fn check_styles(
    text: &ITextProvider2,
    words: &[ITextRangeProvider; 3],
    expected: &str,
) -> Result<()> {
    use windows::Win32::System::Variant::VARIANT;
    let full = text.DocumentRange()?;
    assert_eq!(full.GetText(-1)?.to_string(), expected);
    let prose = expected.starts_with("``\n");
    let cases = [
        (
            UIA_IsItalicAttributeId,
            "future",
            VARIANT::from(false),
            VARIANT::from(true),
        ),
        (
            UIA_StrikethroughStyleAttributeId,
            "past",
            0.into(),
            1.into(),
        ),
        (UIA_FontWeightAttributeId, "now", 400.into(), 700.into()),
    ];
    for (word, (id, label, plain, styled)) in words.iter().zip(cases) {
        let read = |r: &ITextRangeProvider| r.GetAttributeValue(id);
        assert_eq!(word.GetText(-1)?.to_string(), label);
        if !prose {
            assert_eq!(read(word)?, plain);
            assert_eq!(read(&full)?, plain);
            assert!(full.FindAttribute(id, &styled, false).is_err());
            continue;
        }
        assert_eq!(read(word)?, styled);
        let mixed = IUnknown::try_from(&read(&full)?)?;
        assert_eq!(mixed, UiaGetReservedMixedAttributeValue()?);
        let middle = &label[1..label.len() - 1];
        let part = word.FindText(&middle.into(), false, false)?;
        let (left, right) = expected.split_once(label).unwrap();
        for backward in [false, true] {
            let found = full.FindAttribute(id, &styled, backward)?;
            assert!(found.Compare(word)?.as_bool());
            let clipped = part.FindAttribute(id, &styled, backward)?;
            assert!(clipped.Compare(&part)?.as_bool());
            assert!(part.FindAttribute(id, &plain, backward).is_err());
            let edge = full.FindAttribute(id, &plain, backward)?;
            assert_eq!(
                edge.GetText(-1)?.to_string(),
                if backward { right } else { left }
            );
        }
        for (to, from, value) in [
            (
                TextPatternRangeEndpoint_End,
                TextPatternRangeEndpoint_Start,
                styled,
            ),
            (
                TextPatternRangeEndpoint_Start,
                TextPatternRangeEndpoint_End,
                plain,
            ),
        ] {
            let caret = word.Clone()?;
            caret.MoveEndpointByRange(to, word, from)?;
            assert_eq!(read(&caret)?, value);
        }
    }
    Ok(())
}

#[test]
#[ignore = "run alone on Windows with the form window hidden"]
fn seeded_search_finds_the_first_and_last_windows_text_ranges() -> Result<()> {
    reflow::run(include_str!("../../letter.contract"), Trial::Search)
}

pub(super) unsafe fn check_search(window: &Window) -> Result<()> {
    assert!(!IsWindowVisible(window.hwnd).as_bool());
    window.activate(1);
    let note = &window.children().fields[1];
    let store = note.store();
    let text = text_provider(note)?;
    // The first block ends inside the first fox going forward and
    // starts inside the last fox going backward.
    let left = "a".repeat(4099);
    let right = "b".repeat(4096);
    let middle = "é🦊".repeat(4096);
    let draft = format!("{left}🦊Oak{middle}🦊OAK{right}");
    store.navigate(exact_windows_editor::tsf::Motion::SelectAll, false)?;
    store.insert(&draft)?;
    let full = text.DocumentRange()?;
    let needle = "🦊oak".into();
    assert!(full.FindText(&needle, false, false).is_err());
    let first = full.FindText(&needle, false, true)?;
    let last = full.FindText(&needle, true, true)?;
    assert_eq!(first.GetText(-1)?.to_string(), "🦊Oak");
    assert_eq!(last.GetText(-1)?.to_string(), "🦊OAK");
    let inside = full.Clone()?;
    inside.MoveEndpointByRange(
        TextPatternRangeEndpoint_Start,
        &first,
        TextPatternRangeEndpoint_End,
    )?;
    inside.MoveEndpointByRange(
        TextPatternRangeEndpoint_End,
        &last,
        TextPatternRangeEndpoint_Start,
    )?;
    assert!(inside.FindText(&needle, true, true).is_err());
    let long = inside.FindText(&middle.as_str().into(), false, false)?;
    assert_eq!(long.GetText(-1)?.to_string(), middle);
    first.Select()?;
    store.insert("elm")?;
    assert_eq!(last.GetText(-1)?.to_string(), "🦊OAK");
    assert!(full
        .FindText(&needle, false, true)?
        .Compare(&last)?
        .as_bool());
    assert!(store.undo()?);
    assert!(full
        .FindText(&needle, false, true)?
        .Compare(&first)?
        .as_bool());
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_drag_ends_where_the_button_lifts() -> Result<()> {
    let source = include_str!("../../letter.contract")
        .replace("Weekend plans", "red green blue")
        .replace("A walk by the river?", "red green blue");
    reflow::run(&source, Trial::Drag)
}

pub(super) unsafe fn check_drag(window: &Window, index: usize) -> Result<()> {
    use exact_windows_editor::tsf::Motion;
    let field = &window.children().fields[index];
    let hwnd = field.hwnd;
    let mut area = RECT::default();
    GetClientRect(hwnd, &mut area)?;
    let horizontal = index == 0;
    let edge = if horizontal { area.right } else { area.bottom };
    let pointer = |msg, along: i32| {
        let (x, y) = if horizontal {
            (along, area.bottom / 2)
        } else {
            (0, along)
        };
        let point = LPARAM((y as isize) << 16 | x as u16 as isize);
        field.handle(window, msg, WPARAM(usize::from(msg != WM_LBUTTONUP)), point)
    };
    let selection = || field.store().selection();
    let timer = || {
        let start = std::time::Instant::now();
        let mut msg = MSG::default();
        while !PeekMessageW(&mut msg, Some(hwnd), WM_TIMER, WM_TIMER, PM_REMOVE).as_bool() {
            assert!(start.elapsed().as_secs() < 2, "drag stopped at the edge");
            MsgWaitForMultipleObjectsEx(None, 100, QS_TIMER, MWMO_INPUTAVAILABLE);
        }
        msg
    };
    let tick = |msg: MSG| {
        DispatchMessageW(&msg);
    };
    let outside = edge + 30;
    if !horizontal {
        let store = field.store();
        store.navigate(Motion::Home, false)?;
        for _ in 0..50 {
            store.navigate(Motion::ParagraphDown, false)?;
        }
    }
    pointer(WM_LBUTTONDOWN, edge - 16)?;
    assert_eq!(GetCapture(), hwnd);
    pointer(WM_MOUSEMOVE, -30)?;
    let first = selection();
    let stale = timer();
    tick(stale);
    let second = selection();
    assert_eq!(first.end, second.end);
    assert!(second.start < first.start);
    pointer(WM_LBUTTONUP, -30)?;
    assert_ne!(GetCapture(), hwnd);
    tick(stale);
    assert_eq!(selection(), second);

    if horizontal {
        field.store().navigate(Motion::Home, false)?;
    }
    pointer(WM_LBUTTONDOWN, 20)?;
    pointer(WM_MOUSEMOVE, outside)?;
    let first = selection();
    for _ in 0..50 {
        pointer(WM_MOUSEMOVE, outside)?;
    }
    assert_eq!(selection(), first, "pointer rate changed the scroll speed");
    tick(stale);
    assert_eq!(selection(), first, "old tick advanced the new drag");
    tick(timer());
    let second = selection();
    assert_eq!(first.start, second.start);
    assert!(second.end > first.end);
    let queued = timer();
    pointer(WM_LBUTTONUP, 20)?;
    assert_ne!(GetCapture(), hwnd);
    let released = selection();
    assert_ne!(released, second);
    tick(queued);
    assert_eq!(selection(), released, "scroll continued after release");

    pointer(WM_LBUTTONDOWN, 20)?;
    pointer(WM_MOUSEMOVE, outside)?;
    let queued = timer();
    pointer(WM_MOUSEMOVE, 20)?;
    let inside = selection();
    tick(queued);
    assert_eq!(selection(), inside, "scroll continued inside");

    pointer(WM_MOUSEMOVE, outside)?;
    let queued = timer();
    SetCapture(window.hwnd);
    assert_eq!(GetCapture(), window.hwnd);
    let before = selection();
    tick(queued);
    assert_eq!(selection(), before);
    ReleaseCapture()?;
    pointer(WM_LBUTTONDOWN, 20)?;
    pointer(WM_MOUSEMOVE, outside)?;
    let queued = timer();
    pointer(WM_CANCELMODE, 0)?;
    assert_ne!(GetCapture(), hwnd);
    let before = selection();
    tick(queued);
    assert_eq!(selection(), before);
    pointer(WM_LBUTTONDOWN, 20)?;
    pointer(WM_MOUSEMOVE, outside)?;
    window.activate(if index == 1 { 0 } else { 1 });
    assert_ne!(GetCapture(), hwnd, "drag survived a focus switch");
    window.activate(index);
    Ok(())
}

// Use two completed UI Automation requests. Neither changes the text.
unsafe fn reselect_caret(field: &Control) -> Result<()> {
    let text = text_provider(field)?;
    let caret = text.GetCaretRange(&mut Default::default())?;
    let at = field.store().selection();
    assert!(at.is_empty());
    text.DocumentRange()?.Select()?;
    assert!(!field.store().selection().is_empty());
    caret.Select()?;
    assert_eq!(field.store().selection(), at);
    Ok(())
}

pub(super) unsafe fn check_release(window: &Window, events: &Receiver<Event>) -> Result<()> {
    for (index, field) in window.children().fields.iter().enumerate() {
        window.activate(index);
        let hwnd = field.hwnd;
        let store = field.store();
        let position = |offset| -> Result<LPARAM> {
            store.select_span(offset..offset)?;
            field.handle(window, WM_PAINT, WPARAM(0), LPARAM(0))?;
            let r = caret(hwnd)?;
            Ok(LPARAM(
                ((r.top + r.bottom) as isize / 2) << 16 | r.left as isize,
            ))
        };
        let (red, green, blue) = (position(1)?, position(6)?, position(12)?);
        let pointer = |msg, at| -> Result<_> {
            field.handle(window, msg, WPARAM(usize::from(msg != WM_LBUTTONUP)), at)?;
            Ok(store.selection())
        };
        assert_eq!(pointer(WM_LBUTTONDOWN, red)?, 1..1);
        assert_eq!(pointer(WM_MOUSEMOVE, green)?, 1..6);
        assert_eq!(pointer(WM_LBUTTONUP, blue)?, 1..12);
        assert_ne!(GetCapture(), hwnd);
        let shifted = |msg, at| -> Result<_> {
            const SHIFT_LEFT: WPARAM = WPARAM(0x0005);
            field.handle(window, msg, SHIFT_LEFT, at)?;
            Ok(store.selection())
        };
        assert_eq!(pointer(WM_LBUTTONDOWN, green)?, 6..6);
        assert_eq!(pointer(WM_LBUTTONUP, green)?, 6..6);
        assert_eq!(shifted(WM_LBUTTONDOWN, red)?, 1..6);
        assert_eq!(pointer(WM_LBUTTONUP, red)?, 1..6);

        assert_eq!(pointer(WM_LBUTTONDOWN, green)?, 6..6);
        reselect_caret(field)?;
        assert_eq!(pointer(WM_LBUTTONUP, red)?, 6..6, "resumed an old drag");
        assert_ne!(GetCapture(), hwnd);
        field.transfer_with(window, WM_PASTE, |_| {
            reselect_caret(field)?;
            Ok(Some("stale".into()))
        })?;
        assert_eq!(store.value()?, "red green blue", "accepted an old paste");
        assert_eq!(store.selection(), 6..6);

        assert_eq!(shifted(WM_LBUTTONDOWN, blue)?, 6..12);
        assert_eq!(pointer(WM_MOUSEMOVE, red)?, 1..6);
        assert_eq!(pointer(WM_LBUTTONUP, blue)?, 6..12);
        assert_eq!(shifted(WM_LBUTTONDBLCLK, blue)?, 6..14);
        assert_eq!(pointer(WM_MOUSEMOVE, red)?, 0..10);
        assert_eq!(pointer(WM_LBUTTONUP, green)?, 4..10);
        assert_ne!(GetCapture(), hwnd);
        assert_eq!(pointer(WM_LBUTTONDOWN, blue)?, 12..12);
        pointer(WM_LBUTTONUP, blue)?;
        assert_eq!(shifted(WM_LBUTTONDOWN, green)?, 6..12);
        pointer(WM_LBUTTONUP, green)?;
        assert_eq!(shifted(WM_LBUTTONDBLCLK, green)?, 4..12);
        assert_eq!(pointer(WM_LBUTTONUP, green)?, 4..12);
        assert_eq!(pointer(WM_LBUTTONDBLCLK, green)?, 4..10);
        assert_eq!(pointer(WM_LBUTTONUP, red)?, 0..10);
        assert_ne!(GetCapture(), hwnd);
        field.handle(window, WM_CHAR, WPARAM('X' as usize), LPARAM(1))?;
        assert_eq!(store.value()?, "Xblue");
        assert_eq!(field.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
        assert_eq!(store.value()?, "red green blue");
        assert_eq!(store.selection(), 0..10);
        assert_eq!(pointer(WM_LBUTTONDOWN, blue)?, 12..12);
        store.select_span(0..3)?;
        assert_eq!(pointer(WM_LBUTTONUP, green)?, 0..3);
        assert_ne!(GetCapture(), hwnd);
        assert_eq!(pointer(WM_LBUTTONDOWN, green)?, 6..6);
        field.handle(window, WM_CHAR, WPARAM('Y' as usize), LPARAM(1))?;
        assert_eq!(pointer(WM_MOUSEMOVE, red)?, 7..7);
        assert_ne!(GetCapture(), hwnd);
        assert_eq!(pointer(WM_LBUTTONUP, blue)?, 7..7);
        let edits: Vec<_> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::Edit(edit) => Some(edit.replaced),
                _ => None,
            })
            .collect();
        assert_eq!(edits, [0..10, 0..1, 6..6]);

        // Release and timer messages can arrive without a final mouse move.
        field.set_limit(None);
        store.select_span(0..15)?;
        let text = if index == 0 {
            "W".repeat(512)
        } else {
            "abc\n".repeat(100)
        };
        field.transfer_with(window, WM_PASTE, |_| Ok(Some(text)))?;
        settle(hwnd)?;
        check_drag(window, index)?;
        assert_eq!(
            events
                .try_iter()
                .filter(|e| matches!(e, Event::Edit(_)))
                .count(),
            1
        );
    }
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_split_character_stays_at_its_original_selection() -> Result<()> {
    reflow::run_plan(FormPlan::profile().unwrap(), Trial::Split)
}

pub(super) unsafe fn check_split(window: &Window, events: &Receiver<Event>) -> Result<()> {
    let next_edit = || {
        events.try_iter().find_map(|event| match event {
            Event::Edit(edit) => Some(edit),
            _ => None,
        })
    };
    let [high, low] = [0xd83e, 0xdd8a];
    for (index, field) in window.children().fields.iter().enumerate() {
        window.activate(index);
        let hwnd = field.hwnd;
        assert_eq!(GetFocus(), hwnd);
        let send = |unit: u16| field.handle(window, WM_CHAR, WPARAM(unit.into()), LPARAM(1));
        let select = || reflow::press_key(window, field, VK_A, true, false, 1);
        let paste = |value: &str| field.transfer_with(window, WM_PASTE, |_| Ok(Some(value.into())));
        paste("ab")?;
        let first = next_edit().unwrap();

        send(high)?;
        select()?;
        assert_eq!(field.store().selection(), 0..2);
        send(low)?;
        assert!(
            next_edit().is_none(),
            "character replaced a new selection in field {index}"
        );
        assert_eq!(field.store().selection(), 0..2);

        // Replace both letters and return to the same selection.
        send(high)?;
        paste("cd")?;
        let next = next_edit().unwrap();
        assert_eq!(next.revision, first.revision + 1);
        select()?;
        send(low)?;
        assert!(
            next_edit().is_none(),
            "character crossed a revision in field {index}"
        );

        send(high)?;
        assert_eq!(
            field
                .handle(
                    window,
                    WM_UNICHAR,
                    WPARAM(UNICODE_NOCHAR as usize),
                    LPARAM(0)
                )?
                .0,
            1
        );
        send(low)?;
        let last = next_edit().unwrap();
        assert_eq!(last.replaced, 0..2);
        assert!(last.inserted == "🦊");
        assert_eq!(last.revision, next.revision + 1);
        assert!(next_edit().is_none());
    }

    // Home needs the wrapped rows. A service takes over before the next paint.
    let note = &window.children().fields[2];
    let end = 16_384;
    reflow::press_key(window, note, VK_A, true, false, 1)?;
    note.transfer_with(window, WM_PASTE, |_| Ok(Some("W".repeat(end))))?;
    assert_eq!(next_edit().unwrap().replaced, 0..2);
    assert!(note.store().preparing());
    reflow::press_key(window, note, VK_HOME, false, false, 1)?;
    let type_letter = |ch: char| note.handle(window, WM_CHAR, WPARAM(ch as usize), LPARAM(1));
    type_letter('X')?;
    assert!(next_edit().is_none());
    reselect_caret(note)?;
    settle(note.hwnd)?;
    assert!(
        next_edit().is_none(),
        "typed after the client moved the caret"
    );
    assert_eq!(note.store().selection(), end..end);
    type_letter('Y')?;
    let fresh = next_edit().unwrap();
    assert_eq!(fresh.replaced, end..end);
    assert_eq!(fresh.inserted, "Y");
    assert!(next_edit().is_none());
    Ok(())
}

#[cfg(feature = "apps")]
const FILE_BUTTON: &str = r#"
      button "Finish" -exact-menu="file" aria-keyshortcuts="Mod+S" press=finish
"#;

#[cfg(feature = "apps")]
#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_menu_command_follows_text_typed_behind_a_queued_key() -> Result<()> {
    let finish = "  state done = false\n  action finish:\n    done = true\n  view:";
    let source = include_str!("../../letter.contract").replace("  view:", finish);
    run_app(&source)
}

#[cfg(feature = "apps")]
fn run_app(source: &str) -> Result<()> {
    let plan = contract::compile(&format!("{source}{FILE_BUTTON}")).unwrap();
    let app = exact_windows_form::AppPlan::decode(&plan.encode(), "/").unwrap();
    let exact_windows_form::AppPlan::Form(plan) = app else {
        panic!("expected a form")
    };
    reflow::run_plan(*plan, Trial::Menu)
}

#[cfg(feature = "apps")]
#[test]
#[ignore = "run alone in a signed-in Windows session"]
fn seeded_menu_without_fields_has_no_edit_commands() -> Result<()> {
    let source = r#"component App:
  state done = false
  action finish:
    done = true
  view:
    column:
      text (done ? "Finished" : "Open")"#;
    run_app(source)
}

#[cfg(feature = "apps")]
pub(super) unsafe fn check_menu(
    window: &Window,
    form: &mut Form,
    events: &Receiver<Event>,
    show: impl Fn(&mut Form, Page, Option<Viewport>, bool) -> bool,
) -> Result<()> {
    let bar = GetMenu(window.hwnd);
    let edits = !form.stage().unwrap().fields.is_empty();
    assert_eq!(GetMenuItemCount(Some(bar)), 1 + i32::from(edits));
    let command = GetMenuItemID(GetSubMenu(bar, 0), 0);
    let choose = |id: usize| window.handle(window.hwnd, WM_COMMAND, WPARAM(id), LPARAM(0));
    let mut input = events.try_iter().filter(|e| !matches!(e, Event::Paint(_)));

    // The first frame brought only the bar, and its page is not installed yet.
    let shown = form.stage().unwrap().revision;
    choose(command as usize)?;
    let Some(Event::Press { button, displayed }) = input.next() else {
        panic!("expected the command")
    };
    assert_eq!(displayed, shown);
    form.press(button, displayed).unwrap();
    let view = Viewport::read(window.hwnd)?;
    // A press that changed the page needs a frame at the old size first.
    while !form.resize_scaled(view.size(), 1.).unwrap() {
        let page = form.stage().unwrap();
        show(form, page, None, false);
    }
    let page = form.stage().unwrap();
    show(form, page, Some(view), true);
    let fields = &window.children().fields;
    let Some(note) = fields.get(1).filter(|_| edits) else {
        assert!(fields.is_empty());
        return Ok(());
    };

    window.activate(1);
    let draft = "one two ".repeat(4096);
    note.transfer_with(window, WM_PASTE, |_| Ok(Some(draft)))?;
    // Home waits for the pasted text's layout, and X waits for Home.
    reflow::press_key(window, note, VK_HOME, false, false, 1)?;
    note.handle(window, WM_CHAR, WPARAM('X' as usize), LPARAM(1))?;
    assert!(!note.store().value()?.contains('X'), "nothing was queued");
    // The high word marks an accelerator, not this menu item.
    choose(command as usize | 1 << 16)?;
    assert!(matches!(input.next(), Some(Event::Edit(edit)) if edit.inserted.len() > 1));
    assert!(input.next().is_none());
    choose(command as usize)?;
    assert!(matches!(input.next(), Some(Event::Edit(edit)) if edit.inserted == "X"));
    assert!(matches!(input.next(), Some(Event::Press { .. })));
    assert!(input.next().is_none());

    // An accelerator leaves the open Edit menu its field and selection.
    let selected = note.store().selection();
    let edit = GetSubMenu(bar, 1);
    let opened = WPARAM(edit.0 as usize);
    window.handle(window.hwnd, WM_INITMENUPOPUP, opened, LPARAM(1))?;
    choose(command as usize | 1 << 16)?;
    assert_eq!(note.store().selection(), selected);
    // Undo, Redo, Cut, Copy, Paste, Select All.
    choose(GetMenuItemID(edit, 5) as usize)?;
    let units = note.store().value()?.encode_utf16().count();
    assert_eq!(note.store().selection(), 0..units);
    assert!(input.next().is_none());

    // Windows owns every chord that holds one of its keys.
    let mut saved = [0; 256];
    GetKeyboardState(&mut saved)?;
    for (held, runs) in [(VK_LWIN, false), (VK_RWIN, false), (VK_CONTROL, true)] {
        let mut keys = [0; 256];
        for key in [VK_CONTROL, held] {
            keys[key.0 as usize] = 0x80;
        }
        SetKeyboardState(&keys)?;
        let taken = window.menu_key(&MSG {
            hwnd: note.hwnd,
            message: WM_KEYDOWN,
            wParam: WPARAM('S' as usize),
            lParam: LPARAM(1),
            ..Default::default()
        });
        SetKeyboardState(&saved)?;
        assert_eq!(taken?, runs);
        assert_eq!(matches!(input.next(), Some(Event::Press { .. })), runs);
    }
    Ok(())
}
