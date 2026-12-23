//! UI Automation queries the last presentation on the window's STA.
use super::{Message, Port, Sender};
use crate::buttons::{Action, Button, Denied, Id, Items, Watch};
use std::{cell::RefCell, ptr::null_mut};
use windows::Win32::{
    Foundation::{E_OUTOFMEMORY, HWND, LPARAM, WPARAM},
    System::{
        Com::SAFEARRAY,
        Ole::{SafeArrayCreateVector, SafeArrayDestroy, SafeArrayPutElement},
        Variant::{VARIANT, VT_I4},
    },
    UI::Accessibility::*,
};
use windows_core::{
    implement, ComObject, Error, IUnknown, IUnknownImpl, Interface, Result, Weak, BSTR, HRESULT,
};
use windows_sys::Win32::{
    Foundation::POINT,
    Graphics::Gdi::ClientToScreen,
    UI::{
        Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled},
        WindowsAndMessaging::*,
    },
};

const UPDATED: u32 = WM_APP + 11;
#[cfg(feature = "fields")]
const PREPARE: u32 = WM_APP + 12;

pub(crate) fn changed(window: usize) {
    unsafe {
        PostMessageW(window as _, UPDATED, 0, 0);
    }
}

// UI Automation holds the root while a reader is attached. The window must
// not keep the command snapshot alive once the last provider is released.
pub(super) struct Provider(RefCell<Weak<IRawElementProviderSimple>>);

impl Provider {
    fn root(&self) -> Option<ComObject<Root>> {
        let weak = self.0.borrow().clone();
        weak.upgrade()?.cast_object().ok()
    }
}

pub(super) fn provider<C: crate::Sources>() -> Option<Provider> {
    crate::buttons::exposed::<C>().then(|| Provider(RefCell::new(Weak::new())))
}

pub(super) fn handle(port: &Port, message: u32, w: usize, l: isize) -> Option<isize> {
    let provider = port.access.as_ref()?;
    match message {
        WM_GETOBJECT if l as i32 == UiaRootObjectId => {
            let root = if let Some(root) = provider.root() {
                root.to_interface()
            } else {
                let root = Root::new(port);
                let simple = root.to_interface::<IRawElementProviderSimple>();
                provider.0.replace(simple.downgrade().ok()?);
                root.watch.notify(port.hwnd as usize);
                port.tx
                    .try_send(port.targets.capture(crate::Input::Expose))
                    .ok()?;
                simple
            };
            Some(
                unsafe {
                    UiaReturnRawElementProvider(HWND(port.hwnd), WPARAM(w), LPARAM(l), &root)
                }
                .0,
            )
        }
        #[cfg(feature = "fields")]
        PREPARE => {
            // A UI Automation edit can still be waiting for WM_PAINT. Put it
            // ahead of the command so delivery checks the new presentation.
            Some(port.controls().all(|field| {
                field.store().edit_target().is_some() && unsafe { field.finish_input(port) }.is_ok()
            }) as isize)
        }
        #[cfg(feature = "global-shortcuts")]
        WM_HOTKEY => {
            let key = port.hotkey.as_ref()?.pressed(w, l)?;
            // A command refused here leaves nothing to report to the key.
            let _ = Root::new(port).send(|watch| watch.shortcut(key).ok_or(Denied::Retired));
            Some(0)
        }
        UPDATED | WM_SETFOCUS => {
            if let Some(root) = provider.root() {
                Provider::changes(&root, message == WM_SETFOCUS);
            }
            (message == UPDATED).then_some(0)
        }
        _ => None,
    }
}

impl Drop for Provider {
    fn drop(&mut self) {
        if let Some(root) = self.root() {
            root.watch.notify(0);
            root.tx.take();
            let provider = root.to_interface::<IRawElementProviderSimple>();
            unsafe {
                let _ = UiaDisconnectProvider(&provider);
            }
        }
    }
}

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    Agile = false
)]
struct Root {
    hwnd: HWND,
    watch: Watch,
    tx: RefCell<Option<Sender<Message>>>,
    previous: RefCell<Items>,
}

#[cfg_attr(
    feature = "slider",
    implement(IRawElementProviderSimple, IRawElementProviderFragment, Agile = false)
)]
#[cfg_attr(
    not(feature = "slider"),
    implement(
        IRawElementProviderSimple,
        IRawElementProviderFragment,
        IInvokeProvider,
        Agile = false
    )
)]
struct Command {
    root: ComObject<Root>,
    id: Id,
}

#[cfg(feature = "slider")]
#[implement(IInvokeProvider, Agile = false)]
struct Invoke {
    command: ComObject<Command>,
}

#[cfg(feature = "slider")]
#[implement(IRangeValueProvider, Agile = false)]
struct Range {
    command: ComObject<Command>,
}

fn retired() -> Error {
    HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32).into()
}

fn options() -> ProviderOptions {
    ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading
}

impl Root {
    fn new(port: &Port) -> ComObject<Self> {
        let watch = port.targets.watch_buttons();
        ComObject::new(Self {
            hwnd: HWND(port.hwnd),
            // A shortcut may already watch these buttons. The next change is compared with them.
            previous: RefCell::new(watch.items()),
            watch,
            tx: RefCell::new(Some(port.tx.clone())),
        })
    }

    fn live(&self) -> Result<()> {
        self.tx.borrow().is_some().then_some(()).ok_or_else(retired)
    }

    fn active(&self) -> bool {
        unsafe { GetForegroundWindow() == self.hwnd.0 && GetFocus() == self.hwnd.0 }
    }

    fn origin(&self) -> Result<POINT> {
        self.live()?;
        let mut point = POINT::default();
        if unsafe { ClientToScreen(self.hwnd.0, &mut point) } == 0 {
            return Err(retired());
        }
        Ok(point)
    }

    /// Submit one command from another process or the window's reserved key.
    fn send(
        &self,
        request: impl FnOnce(&Watch) -> std::result::Result<Message, Denied>,
    ) -> Result<()> {
        self.live()?;
        #[cfg_attr(not(feature = "copy-text"), allow(unused_mut))]
        let mut event = request(&self.watch).map_err(|e| match e {
            Denied::Retired => retired(),
            Denied::Disabled => HRESULT(UIA_E_ELEMENTNOTENABLED as i32).into(),
            #[cfg(feature = "slider")]
            Denied::Invalid => windows::Win32::Foundation::E_INVALIDARG.into(),
            #[cfg(feature = "slider")]
            Denied::Busy => HRESULT(UIA_E_INVALIDOPERATION as i32).into(),
        })?;
        let hwnd = self.hwnd.0;
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        let thread = unsafe { GetWindowThreadProcessId(hwnd, null_mut()) };
        if thread == 0
            || unsafe { GetGUIThreadInfo(thread, &mut info) } == 0
            || info.flags & GUI_INMENUMODE != 0
            || unsafe { IsWindowEnabled(hwnd) } == 0
        {
            return Err(HRESULT(UIA_E_INVALIDOPERATION as i32).into());
        }
        #[cfg(feature = "fields")]
        if unsafe { SendMessageW(hwnd, PREPARE, 0, 0) } == 0 {
            return Err(HRESULT(UIA_E_INVALIDOPERATION as i32).into());
        }
        #[cfg(feature = "copy-text")]
        if event.button.as_ref().is_some_and(|b| b.invokes())
            && self.active()
            && unsafe { IsWindowVisible(hwnd) } != 0
        {
            event.press = Some(event.window.copies.lock().unwrap().interval());
        }
        let channel = self.tx.borrow();
        let tx = channel.as_ref().ok_or_else(retired)?;
        let busy = HRESULT(UIA_E_INVALIDOPERATION as i32);
        #[cfg(feature = "player")]
        if let Some(gate) = self.watch.targets.buttons.media() {
            return gate
                .submit(event.version, &self.watch.targets.version, || {
                    tx.try_send(event).is_ok()
                })
                .then_some(())
                .ok_or_else(|| busy.into());
        }
        tx.try_send(event).map_err(|_| busy.into())
    }
}

impl Root_Impl {
    fn item(&self, button: Option<&Button>) -> Result<IRawElementProviderFragment> {
        let id = button.ok_or_else(Error::empty)?.id;
        Ok(ComObject::new(Command {
            root: self.to_object(),
            id,
        })
        .to_interface())
    }
}

impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(options())
    }

    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        Err(Error::empty())
    }

    fn GetPropertyValue(&self, _: UIA_PROPERTY_ID) -> Result<VARIANT> {
        self.live()?;
        Ok(VARIANT::default())
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        self.live()?;
        unsafe { UiaHostProviderFromHwnd(self.hwnd) }
    }
}

impl IRawElementProviderFragment_Impl for Root_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        self.live()?;
        let buttons = self.watch.items().controls;
        self.item(if direction == NavigateDirection_FirstChild {
            buttons.first()
        } else if direction == NavigateDirection_LastChild {
            buttons.last()
        } else {
            None
        })
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(null_mut())
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(UiaRect::default())
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        self.live()
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(self.to_interface())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let p = self.origin()?;
        let buttons = self.watch.items().controls;
        self.item(buttons.iter().rev().find(|b| {
            b.bounds.contains(
                (x - p.x as f64).floor() as i32,
                (y - p.y as f64).floor() as i32,
            )
        }))
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        self.live()?;
        if !self.active() {
            return Err(Error::empty());
        }
        self.item(self.watch.items().controls.iter().find(|b| b.focused))
    }
}

impl Command {
    fn read<T>(&self, f: impl FnOnce(&Button, &Items) -> T) -> Result<T> {
        self.root.live()?;
        let items = self.root.watch.items();
        let button = items
            .controls
            .iter()
            .find(|b| b.id == self.id)
            .ok_or_else(retired)?;
        Ok(f(button, &items))
    }

    fn send(&self, action: Action) -> Result<()> {
        self.root.send(|watch| watch.request(self.id, action))
    }
}

impl IRawElementProviderSimple_Impl for Command_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(options())
    }

    fn GetPatternProvider(&self, id: UIA_PATTERN_ID) -> Result<IUnknown> {
        #[cfg(feature = "slider")]
        if self.read(|_, items| items.range(self.id).is_some())? {
            if id != UIA_RangeValuePatternId {
                return Err(Error::empty());
            }
            return ComObject::new(Range {
                command: self.to_object(),
            })
            .to_interface::<IRangeValueProvider>()
            .cast();
        }
        if id != UIA_InvokePatternId {
            return Err(Error::empty());
        }
        #[cfg(feature = "slider")]
        let provider = ComObject::new(Invoke {
            command: self.to_object(),
        });
        #[cfg(not(feature = "slider"))]
        let provider = self;
        provider.to_interface::<IInvokeProvider>().cast()
    }

    #[allow(non_upper_case_globals)]
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        self.read(|b, _items| match id {
            #[cfg(feature = "slider")]
            UIA_ControlTypePropertyId if _items.range(b.id).is_some() => {
                UIA_SliderControlTypeId.0.into()
            }
            #[cfg(feature = "slider")]
            UIA_OrientationPropertyId if _items.range(b.id).is_some() => {
                OrientationType_Horizontal.0.into()
            }
            UIA_ControlTypePropertyId => UIA_ButtonControlTypeId.0.into(),
            UIA_NamePropertyId => BSTR::from(&b.name[..]).into(),
            UIA_AcceleratorKeyPropertyId => BSTR::from(&b.shortcuts[..]).into(),
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => true.into(),
            UIA_IsKeyboardFocusablePropertyId | UIA_IsEnabledPropertyId => b.enabled.into(),
            UIA_HasKeyboardFocusPropertyId => (b.focused && self.root.active()).into(),
            UIA_IsOffscreenPropertyId => unsafe { IsIconic(self.root.hwnd.0) != 0 }.into(),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        Err(Error::empty())
    }
}

#[cfg(not(feature = "slider"))]
impl IInvokeProvider_Impl for Command_Impl {
    fn Invoke(&self) -> Result<()> {
        invoke(&self.to_object())
    }
}

#[cfg(feature = "slider")]
impl IInvokeProvider_Impl for Invoke_Impl {
    fn Invoke(&self) -> Result<()> {
        invoke(&self.command)
    }
}

fn invoke(command: &ComObject<Command>) -> Result<()> {
    command.send(Action::Invoke)?;
    if unsafe { UiaClientsAreListening() }.as_bool() {
        let element = command.to_interface::<IRawElementProviderSimple>();
        unsafe {
            let _ = UiaRaiseAutomationEvent(&element, UIA_Invoke_InvokedEventId);
        }
    }
    Ok(())
}

#[cfg(feature = "slider")]
impl Range {
    fn range(&self) -> Result<display::host::SliderValue> {
        let id = self.command.id;
        self.command
            .read(|_, items| items.range(id))?
            .ok_or_else(retired)
    }
}

#[cfg(feature = "slider")]
impl IRangeValueProvider_Impl for Range_Impl {
    fn SetValue(&self, val: f64) -> Result<()> {
        self.command
            .send(Action::Adjust(val, std::sync::Arc::new(())))
    }
    fn Value(&self) -> Result<f64> {
        Ok(self.range()?.value)
    }
    fn IsReadOnly(&self) -> Result<windows_core::BOOL> {
        self.range()?;
        Ok(false.into())
    }
    fn Maximum(&self) -> Result<f64> {
        Ok(self.range()?.max)
    }
    fn Minimum(&self) -> Result<f64> {
        Ok(self.range()?.min)
    }
    fn LargeChange(&self) -> Result<f64> {
        Ok(self.range()?.large_change)
    }
    fn SmallChange(&self) -> Result<f64> {
        Ok(self.range()?.small_change)
    }
}

impl IRawElementProviderFragment_Impl for Command_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        self.root.live()?;
        let buttons = self.root.watch.items().controls;
        let i = buttons
            .iter()
            .position(|b| b.id == self.id)
            .ok_or_else(retired)?;
        if direction == NavigateDirection_Parent {
            return Ok(self.root.to_interface());
        }
        let next = if direction == NavigateDirection_PreviousSibling {
            i.checked_sub(1)
        } else if direction == NavigateDirection_NextSibling {
            Some(i + 1)
        } else {
            None
        };
        let id = next
            .and_then(|index| buttons.get(index))
            .ok_or_else(Error::empty)?
            .id;
        Ok(ComObject::new(Command {
            root: self.root.clone(),
            id,
        })
        .to_interface())
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let id = self.id;
        let parts = [
            UiaAppendRuntimeId,
            id.node,
            id.generation,
            id.appeared as u32,
            (id.appeared >> 32) as u32,
        ];
        unsafe {
            let ids = SafeArrayCreateVector(VT_I4, 0, parts.len() as u32);
            if ids.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            for (i, part) in parts.iter().enumerate() {
                if let Err(error) =
                    SafeArrayPutElement(ids, &(i as i32), std::ptr::from_ref(part).cast())
                {
                    let _ = SafeArrayDestroy(ids);
                    return Err(error);
                }
            }
            Ok(ids)
        }
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let p = self.root.origin()?;
        self.read(|b, _| UiaRect {
            left: p.x as f64 + b.bounds.x as f64,
            top: p.y as f64 + b.bounds.y as f64,
            width: b.bounds.w as f64,
            height: b.bounds.h as f64,
        })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        self.send(Action::Focus)
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(self.root.to_interface())
    }
}

impl Provider {
    fn changes(root: &ComObject<Root>, active: bool) {
        let current = root.watch.items();
        let previous = root.previous.replace(current.clone());
        if !unsafe { UiaClientsAreListening() }.as_bool() {
            return;
        }
        if current
            .controls
            .iter()
            .map(|b| b.id)
            .ne(previous.controls.iter().map(|b| b.id))
        {
            let window = root.to_interface::<IRawElementProviderSimple>();
            unsafe {
                let _ = UiaRaiseStructureChangedEvent(
                    &window,
                    StructureChangeType_ChildrenInvalidated,
                    null_mut(),
                    0,
                );
            }
        }
        for b in current.controls.iter() {
            let last = previous.controls.iter().find(|p| p.id == b.id);
            #[cfg(feature = "slider")]
            let ranges = (previous.range(b.id), current.range(b.id));
            #[cfg(feature = "slider")]
            let unchanged = ranges.0 == ranges.1;
            #[cfg(not(feature = "slider"))]
            let unchanged = true;
            if !active && unchanged && last == Some(b) {
                continue;
            }
            let element = ComObject::new(Command {
                root: root.clone(),
                id: b.id,
            })
            .to_interface::<IRawElementProviderSimple>();
            unsafe {
                if b.focused && root.active() && (active || !last.is_some_and(|p| p.focused)) {
                    let _ = UiaRaiseAutomationEvent(&element, UIA_AutomationFocusChangedEventId);
                }
                if let Some(old) = last {
                    #[cfg(feature = "slider")]
                    if let (Some(a), Some(z)) = ranges {
                        for (property, from, to) in [
                            (UIA_RangeValueMinimumPropertyId, a.min, z.min),
                            (UIA_RangeValueMaximumPropertyId, a.max, z.max),
                            (
                                UIA_RangeValueSmallChangePropertyId,
                                a.small_change,
                                z.small_change,
                            ),
                            (
                                UIA_RangeValueLargeChangePropertyId,
                                a.large_change,
                                z.large_change,
                            ),
                            (UIA_RangeValueValuePropertyId, a.value, z.value),
                        ] {
                            if from != to {
                                let _ = UiaRaiseAutomationPropertyChangedEvent(
                                    &element,
                                    property,
                                    &from.into(),
                                    &to.into(),
                                );
                            }
                        }
                    }
                    if old.name != b.name {
                        let _ = UiaRaiseAutomationPropertyChangedEvent(
                            &element,
                            UIA_NamePropertyId,
                            &BSTR::from(&old.name[..]).into(),
                            &BSTR::from(&b.name[..]).into(),
                        );
                    }
                    if old.enabled != b.enabled {
                        let _ = UiaRaiseAutomationPropertyChangedEvent(
                            &element,
                            UIA_IsEnabledPropertyId,
                            &old.enabled.into(),
                            &b.enabled.into(),
                        );
                    }
                }
            }
        }
    }
}
