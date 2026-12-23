//! Read and invoke the drawn controls from a separate Windows process.
use super::{find_window, isolated, process, until};
use windows::Win32::{
    Foundation::*,
    System::{Com::*, Threading::*},
    UI::{Accessibility::*, WindowsAndMessaging::*},
};
use windows_core::{Result, BSTR};

#[test]
#[ignore = "requires a signed-in Windows session for UI Automation"]
fn seeded_player_invokes_speed_without_starting_audio() -> Result<()> {
    let desktop = isolated::enter()?;
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let result = exercise(desktop.as_ref());
        CoUninitialize();
        result
    }
}

unsafe fn exercise(desktop: &windows_core::HSTRING) -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<_> = (0..32)
        .map(|n| {
            let file = dir.path().join(format!("Part {n}.wav"));
            std::fs::write(&file, [0; 8]).unwrap();
            format!(r#""{}""#, file.display())
        })
        .collect();
    let (process, pid) = process::start(
        desktop,
        env!("CARGO_BIN_EXE_exact-player"),
        &files.join(" "),
    )?;
    let window = HWND(until("Player", || find_window(pid)));
    let client: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
    let root = client.ElementFromHandle(window)?;
    let button = |name: &str| -> Result<IUIAutomationElement> {
        let named = client.CreatePropertyCondition(UIA_NamePropertyId, &BSTR::from(name).into())?;
        let element = until(name, || root.FindFirst(TreeScope_Descendants, &named).ok());
        assert_eq!(element.CurrentProcessId()? as u32, pid);
        assert_eq!(element.CurrentControlType()?, UIA_ButtonControlTypeId);
        Ok(element)
    };
    let speed = button("Change speed. Normal")?;
    let volume = adjust_volume(&client, &root, &speed)?;
    assert!(speed.CurrentIsKeyboardFocusable()?.as_bool());
    let bounds = speed.CurrentBoundingRectangle()?;
    assert!(bounds.left < bounds.right && bounds.top < bounds.bottom);
    let action: IUIAutomationInvokePattern = speed.GetCurrentPatternAs(UIA_InvokePatternId)?;
    action.Invoke()?;
    let faster = button("Change speed. 1.25 times")?;
    assert!(client.CompareElements(&speed, &faster)?.as_bool());
    assert_eq!(speed.CurrentName()?.to_string(), "Change speed. 1.25 times");
    let first = button("Play Part 0 · WAV")?;
    let bounds = first.CurrentBoundingRectangle()?;
    let point = POINT {
        x: (bounds.left + bounds.right) / 2,
        y: (bounds.top + bounds.bottom) / 2,
    };
    assert!(client
        .CompareElements(&first, &client.ElementFromPoint(point)?)?
        .as_bool());
    let wheel = |delta: i16| {
        let coords = point.x as u16 as isize | ((point.y as u16 as isize) << 16);
        PostMessageW(
            Some(window),
            WM_MOUSEWHEEL,
            WPARAM((delta as u16 as usize) << 16),
            LPARAM(coords),
        )
    };
    let retired: IUIAutomationInvokePattern =
        button("Play Part 2 · WAV next")?.GetCurrentPatternAs(UIA_InvokePatternId)?;
    wheel(-4800)?;
    button("Play Part 31 · WAV")?;
    assert!(first.CurrentName().is_err());
    assert!(retired.Invoke().is_err());
    wheel(4800)?;
    button("Play Part 0 · WAV")?;
    assert!(first.CurrentName().is_err());
    assert!(retired.Invoke().is_err());
    let queue: IUIAutomationInvokePattern =
        button("Play Part 2 · WAV next")?.GetCurrentPatternAs(UIA_InvokePatternId)?;
    queue.Invoke()?;
    button("Play Part 1 · WAV next")?;
    button("Play")?;
    PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0))?;
    assert_eq!(WaitForSingleObject(*process.0, 8000), WAIT_OBJECT_0);
    let mut status = 1;
    GetExitCodeProcess(*process.0, &mut status)?;
    assert_eq!(status, 0);
    assert!(action.Invoke().is_err());
    assert!(volume.SetValue(0.).is_err());
    Ok(())
}

#[windows_core::implement(IUIAutomationPropertyChangedEventHandler)]
struct Changes(std::sync::mpsc::Sender<f64>);

impl IUIAutomationPropertyChangedEventHandler_Impl for Changes_Impl {
    fn HandlePropertyChangedEvent(
        &self,
        _: windows_core::Ref<IUIAutomationElement>,
        property: UIA_PROPERTY_ID,
        value: &windows::Win32::System::Variant::VARIANT,
    ) -> Result<()> {
        if property == UIA_RangeValueValuePropertyId {
            let _ = self.0.send(f64::try_from(value)?);
        }
        Ok(())
    }
}

unsafe fn adjust_volume(
    client: &IUIAutomation,
    root: &IUIAutomationElement,
    speed: &IUIAutomationElement,
) -> Result<IUIAutomationRangeValuePattern> {
    let slider = |name: &str| -> Result<IUIAutomationElement> {
        let named = client.CreatePropertyCondition(UIA_NamePropertyId, &BSTR::from(name).into())?;
        let element = root
            .FindFirst(TreeScope_Children, &named)
            .unwrap_or_else(|e| panic!("missing slider {name}: {e:?}"));
        assert_eq!(element.CurrentControlType()?, UIA_SliderControlTypeId);
        assert_eq!(element.CurrentOrientation()?, OrientationType_Horizontal);
        assert!(element.GetCurrentPattern(UIA_InvokePatternId).is_err());
        Ok(element)
    };
    assert!(speed.GetCurrentPattern(UIA_RangeValuePatternId).is_err());
    let volume = slider("Volume percent")?;
    let range: IUIAutomationRangeValuePattern =
        volume.GetCurrentPatternAs(UIA_RangeValuePatternId)?;
    assert_eq!(
        (
            range.CurrentMinimum()?,
            range.CurrentMaximum()?,
            range.CurrentValue()?
        ),
        (0., 100., 100.)
    );
    assert_eq!(
        (range.CurrentSmallChange()?, range.CurrentLargeChange()?),
        (1., 10.)
    );
    assert!(!range.CurrentIsReadOnly()?.as_bool());
    assert!(volume.CurrentIsKeyboardFocusable()?.as_bool());
    let bounds = volume.CurrentBoundingRectangle()?;
    let point = POINT {
        x: (bounds.left + bounds.right) / 2,
        y: (bounds.top + bounds.bottom) / 2,
    };
    assert!(client
        .CompareElements(&volume, &client.ElementFromPoint(point)?)?
        .as_bool());
    let timeline = slider("Playback position in seconds")?;
    assert!(!timeline.CurrentIsEnabled()?.as_bool());
    assert!(!timeline.CurrentIsKeyboardFocusable()?.as_bool());
    let seek: IUIAutomationRangeValuePattern =
        timeline.GetCurrentPatternAs(UIA_RangeValuePatternId)?;
    assert!(seek.SetValue(0.).is_err());
    for value in [-1., 101., f64::NAN] {
        assert!(range.SetValue(value).is_err());
    }
    assert_eq!(range.CurrentValue()?, 100.);
    let (tx, rx) = std::sync::mpsc::channel();
    let changes: IUIAutomationPropertyChangedEventHandler = Changes(tx).into();
    client.AddPropertyChangedEventHandlerNativeArray(
        &volume,
        TreeScope_Element,
        None,
        &changes,
        &[UIA_RangeValueValuePropertyId],
    )?;
    range.SetValue(61.8)?;
    let event = rx.recv_timeout(std::time::Duration::from_secs(8));
    client.RemovePropertyChangedEventHandler(&volume, &changes)?;
    assert_eq!(event.unwrap(), 62.);
    assert_eq!(range.CurrentValue()?, 62.);
    assert!(client
        .CompareElements(&volume, &slider("Volume percent")?)?
        .as_bool());
    Ok(range)
}

#[test]
#[ignore = "requires a signed-in Windows session for a private desktop"]
fn seeded_player_restores_the_window_after_full_screen() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("One.wav");
    std::fs::write(&file, [0; 8]).unwrap();
    super::check_full_screen(env!("CARGO_BIN_EXE_exact-player"), &file)
}
