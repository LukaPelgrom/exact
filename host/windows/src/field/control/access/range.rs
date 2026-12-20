use super::*;
use exact_windows_editor::tsf::{Span, SpanUnit};
use std::ops::Range;
use windows::Win32::{
    Foundation::SysAllocStringLen,
    Globalization::{FindStringOrdinal, FIND_FROMEND, FIND_FROMSTART},
    System::{
        Com::SAFEARRAY,
        Ole::{SafeArrayCreateVector, SafeArrayDestroy, SafeArrayPutElement},
        Variant::{VARENUM, VT_BSTR, VT_R8, VT_UNKNOWN},
    },
};
use windows_core::{Error, Ref};

fn range(owner: ComObject<Provider>, at: Option<Range<usize>>) -> Result<ITextRangeProvider> {
    let span = RefCell::new(owner.live()?.track(at)?);
    Ok(Text { owner, span }.into())
}

// SafeArrayPutElement takes interface and string pointers directly.
// Only the VT_R8 caller passes the address of a scalar.
unsafe fn array(
    kind: VARENUM,
    count: usize,
    item: impl Fn(usize) -> *const c_void,
) -> Result<*mut SAFEARRAY> {
    let count = i32::try_from(count)?;
    let list = SafeArrayCreateVector(kind, 0, count as u32);
    if list.is_null() {
        return Err(E_OUTOFMEMORY.into());
    }
    for index in 0..count {
        if let Err(error) = SafeArrayPutElement(list, &index, item(index as usize)) {
            let _ = SafeArrayDestroy(list);
            return Err(error);
        }
    }
    Ok(list)
}

pub(super) fn notify(
    provider: &IRawElementProviderSimple,
    kind: TextEditChangeType,
    text: &str,
) -> Result<()> {
    unsafe {
        // UI Automation needs a string even for a cancelled composition.
        let raw = SysAllocStringLen(Some(&text.encode_utf16().collect::<Vec<_>>())).into_raw();
        if raw.is_null() {
            return Err(E_OUTOFMEMORY.into());
        }
        let _string = BSTR::from_raw(raw);
        let data = array(VT_BSTR, 1, |_| raw.cast())?;
        let result = UiaRaiseTextEditTextChangedEvent(provider, kind, data);
        SafeArrayDestroy(data)?;
        result
    }
}

fn ranges(items: &[ITextRangeProvider]) -> Result<*mut SAFEARRAY> {
    unsafe { array(VT_UNKNOWN, items.len(), |i| items[i].as_raw()) }
}

impl ITextProvider_Impl for Provider_Impl {
    fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
        ranges(&[range(self.to_object(), Some(self.live()?.selection()))?])
    }
    fn GetVisibleRanges(&self) -> Result<*mut SAFEARRAY> {
        let visible = self.live()?.visible_spans()?;
        let items = visible
            .into_iter()
            .map(|at| range(self.to_object(), Some(at)))
            .collect::<Result<Vec<_>>>()?;
        ranges(&items)
    }
    fn RangeFromChild(&self, _: Ref<IRawElementProviderSimple>) -> Result<ITextRangeProvider> {
        Err(E_INVALIDARG.into())
    }
    fn RangeFromPoint(&self, point: &UiaPoint) -> Result<ITextRangeProvider> {
        if !point.x.is_finite() || !point.y.is_finite() {
            return Err(E_INVALIDARG.into());
        }
        let at = self.live()?.span_at(POINT {
            x: point.x.round() as i32,
            y: point.y.round() as i32,
        })?;
        range(self.to_object(), Some(at..at))
    }
    fn DocumentRange(&self) -> Result<ITextRangeProvider> {
        range(self.to_object(), None)
    }
    fn SupportedTextSelection(&self) -> Result<SupportedTextSelection> {
        Ok(SupportedTextSelection_Single)
    }
}

impl ITextProvider2_Impl for Provider_Impl {
    fn RangeFromAnnotation(&self, _: Ref<IRawElementProviderSimple>) -> Result<ITextRangeProvider> {
        Err(E_INVALIDARG.into())
    }
    fn GetCaretRange(&self, active: *mut BOOL) -> Result<ITextRangeProvider> {
        if active.is_null() {
            return Err(E_POINTER.into());
        }
        let at = self.live()?.caret_offset();
        unsafe {
            *active = self.has_keyboard_focus().into();
        }
        range(self.to_object(), Some(at..at))
    }
}

impl ITextEditProvider_Impl for Provider_Impl {
    fn GetActiveComposition(&self) -> Result<ITextRangeProvider> {
        let at = self.live()?.composition().ok_or_else(Error::empty)?;
        range(self.to_object(), Some(at))
    }

    fn GetConversionTarget(&self) -> Result<ITextRangeProvider> {
        let at = self.live()?.conversion_target().ok_or_else(Error::empty)?;
        range(self.to_object(), Some(at))
    }
}

#[implement(ITextRangeProvider, Agile = false)]
struct Text {
    owner: ComObject<Provider>,
    span: RefCell<Span>,
}

fn invalid_operation() -> Error {
    HRESULT(UIA_E_INVALIDOPERATION as i32).into()
}

#[allow(non_upper_case_globals)]
fn endpoint(at: &Range<usize>, which: TextPatternRangeEndpoint) -> Result<usize> {
    match which {
        TextPatternRangeEndpoint_Start => Ok(at.start),
        TextPatternRangeEndpoint_End => Ok(at.end),
        _ => Err(E_INVALIDARG.into()),
    }
}

#[allow(non_upper_case_globals)]
fn unit(kind: TextUnit) -> Result<SpanUnit> {
    Ok(match kind {
        TextUnit_Character => SpanUnit::Character,
        TextUnit_Format | TextUnit_Word => SpanUnit::Word,
        TextUnit_Line => SpanUnit::Line,
        TextUnit_Paragraph => SpanUnit::Paragraph,
        TextUnit_Page | TextUnit_Document => SpanUnit::Document,
        _ => return Err(E_INVALIDARG.into()),
    })
}

fn enclosing(store: &Store, point: usize, kind: SpanUnit) -> Result<Range<usize>> {
    let end = store.span_step(point, kind, true)?;
    Ok(store.span_step(end, kind, false)?..end)
}

type Style = fn(&exact_windows_editor::Decoration) -> bool;

type Attribute = ([VARIANT; 2], Option<Style>);

impl Text {
    #[allow(non_upper_case_globals)]
    fn attribute(&self, id: UIA_TEXTATTRIBUTE_ID) -> Result<Option<Attribute>> {
        let store = self.owner.live()?;
        let flag = |v: bool| ([v.into(), v.into()], None);
        Ok(Some(match id {
            UIA_IsReadOnlyAttributeId => flag(store.is_read_only()),
            UIA_IsHiddenAttributeId => flag(false),
            UIA_IsItalicAttributeId => ([false.into(), true.into()], Some(|d| d.italic)),
            UIA_FontWeightAttributeId => ([400.into(), 700.into()], Some(|d| d.bold)),
            UIA_StrikethroughStyleAttributeId => ([0.into(), 1.into()], Some(|d| d.strike)),
            _ => return Ok(None),
        }))
    }

    fn find(
        &self,
        _style: Option<Style>,
        present: bool,
        _backward: bool,
    ) -> Result<Option<Range<usize>>> {
        let at = self.at();
        #[cfg(feature = "field-markdown")]
        if let Some(style) = _style {
            if let Some(mut md) = self.owner.live()?.markdown()? {
                return Ok(md.find_style(at, present, _backward, style));
            }
        }
        Ok((!present).then_some(at))
    }

    fn at(&self) -> Range<usize> {
        self.span.borrow().range()
    }

    fn set(&self, at: Range<usize>) -> Result<()> {
        self.span.replace(self.owner.live()?.track(Some(at))?);
        Ok(())
    }
    fn peer(&self, other: Ref<ITextRangeProvider>) -> Result<Range<usize>> {
        self.owner.live()?;
        let other = other
            .ok()?
            .cast_object_ref::<Text>()
            .map_err(|_| E_INVALIDARG)?;
        if !std::ptr::eq(self.owner.get(), other.owner.get()) {
            return Err(E_INVALIDARG.into());
        }
        Ok(other.at())
    }
    #[allow(non_upper_case_globals)]
    fn change(&self, which: TextPatternRangeEndpoint, point: usize) -> Result<()> {
        let at = self.at();
        match which {
            TextPatternRangeEndpoint_Start => self.set(point..at.end.max(point)),
            TextPatternRangeEndpoint_End => self.set(at.start.min(point)..point),
            _ => Err(E_INVALIDARG.into()),
        }
    }
}

impl ITextRangeProvider_Impl for Text_Impl {
    fn Clone(&self) -> Result<ITextRangeProvider> {
        let at = (!self.span.borrow().is_document()).then(|| self.at());
        range(self.owner.clone(), at)
    }
    fn Compare(&self, other: Ref<ITextRangeProvider>) -> Result<BOOL> {
        Ok((self.at() == self.peer(other)?).into())
    }
    fn CompareEndpoints(
        &self,
        which: TextPatternRangeEndpoint,
        other: Ref<ITextRangeProvider>,
        target: TextPatternRangeEndpoint,
    ) -> Result<i32> {
        let a = endpoint(&self.at(), which)?;
        let b = endpoint(&self.peer(other)?, target)?;
        Ok(a.cmp(&b) as i32)
    }
    fn ExpandToEnclosingUnit(&self, kind: TextUnit) -> Result<()> {
        let store = self.owner.live()?;
        self.set(enclosing(&store, self.at().start, unit(kind)?)?)
    }
    fn FindAttribute(
        &self,
        id: UIA_TEXTATTRIBUTE_ID,
        value: &VARIANT,
        backward: BOOL,
    ) -> Result<ITextRangeProvider> {
        let (values, style) = self.attribute(id)?.ok_or_else(Error::empty)?;
        // Compare only matching VT_BOOL or VT_I4 values. A weight
        // such as 600 must not turn into a request for bold.
        let matches = |v: &VARIANT| {
            v.vt() == value.vt() && i32::try_from(v).ok() == i32::try_from(value).ok()
        };
        let index = values.iter().position(matches).ok_or_else(Error::empty)?;
        let found = self.find(style, index == 1, backward.as_bool())?;
        range(self.owner.clone(), Some(found.ok_or_else(Error::empty)?))
    }
    fn FindText(&self, text: &BSTR, backward: BOOL, ignore: BOOL) -> Result<ITextRangeProvider> {
        let backward = backward.as_bool();
        let flags = [FIND_FROMSTART, FIND_FROMEND][usize::from(backward)];
        let store = self.owner.live()?;
        let found = store.span_find(self.at(), text.len(), backward, |block| {
            let index = unsafe { FindStringOrdinal(flags, block, text, ignore.as_bool()) };
            usize::try_from(index).ok()
        })?;
        // A successful search without a match returns a null interface.
        range(self.owner.clone(), Some(found.ok_or_else(Error::empty)?))
    }
    fn GetAttributeValue(&self, id: UIA_TEXTATTRIBUTE_ID) -> Result<VARIANT> {
        let Some(([off, on], style)) = self.attribute(id)? else {
            return Ok(unsafe { UiaGetReservedNotSupportedValue()? }.into());
        };
        Ok(match self.find(style, true, false)? {
            None => off,
            Some(found) if found == self.at() => on,
            Some(_) => unsafe { UiaGetReservedMixedAttributeValue()? }.into(),
        })
    }
    fn GetBoundingRectangles(&self) -> Result<*mut SAFEARRAY> {
        let list = self.owner.live()?.span_rects(self.at())?;
        let coords = list
            .into_iter()
            .flat_map(|r| [r.left, r.top, r.right - r.left, r.bottom - r.top].map(f64::from))
            .collect::<Vec<_>>();
        unsafe {
            array(VT_R8, coords.len(), |i| {
                std::ptr::from_ref(&coords[i]).cast()
            })
        }
    }
    fn GetEnclosingElement(&self) -> Result<IRawElementProviderSimple> {
        self.owner.live()?;
        Ok(self.owner.to_interface())
    }
    fn GetText(&self, max: i32) -> Result<BSTR> {
        let units = self.owner.live()?.span_text(self.at(), max)?;
        Ok(BSTR::from_wide(&units))
    }
    fn Move(&self, kind: TextUnit, count: i32) -> Result<i32> {
        let store = self.owner.live()?;
        if count == 0 {
            return Ok(0);
        }
        let mut at = self.at();
        let kind = unit(kind)?;
        let expand = !at.is_empty();
        if expand {
            at = enclosing(&store, at.start, kind)?;
        }
        let (next, moved) = store.span_move(at.start, kind, count, expand)?;
        if moved != 0 {
            let mut target = next..next;
            if expand {
                target.end = store.span_step(next, kind, true)?;
            }
            self.set(target)?;
        }
        Ok(moved)
    }
    fn MoveEndpointByUnit(
        &self,
        which: TextPatternRangeEndpoint,
        kind: TextUnit,
        count: i32,
    ) -> Result<i32> {
        let store = self.owner.live()?;
        let point = endpoint(&self.at(), which)?;
        let (next, moved) = store.span_move(point, unit(kind)?, count, false)?;
        if moved != 0 {
            self.change(which, next)?;
        }
        Ok(moved)
    }
    fn MoveEndpointByRange(
        &self,
        which: TextPatternRangeEndpoint,
        other: Ref<ITextRangeProvider>,
        target: TextPatternRangeEndpoint,
    ) -> Result<()> {
        self.change(which, endpoint(&self.peer(other)?, target)?)
    }
    fn Select(&self) -> Result<()> {
        self.owner.live()?.select_span(self.at())?;
        unsafe { InvalidateRect(Some(self.owner.hwnd), None, false).ok() }
    }
    fn AddToSelection(&self) -> Result<()> {
        Err(invalid_operation())
    }
    fn RemoveFromSelection(&self) -> Result<()> {
        Err(invalid_operation())
    }
    fn ScrollIntoView(&self, top: BOOL) -> Result<()> {
        self.owner.live()?.reveal_span(self.at(), top.as_bool())?;
        let align = WPARAM(usize::from(top.as_bool()));
        if unsafe { SendMessageW(self.owner.hwnd, REVEAL_RANGE, Some(align), None) }.0 == 0 {
            return Err(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32).into());
        }
        Ok(())
    }
    fn GetChildren(&self) -> Result<*mut SAFEARRAY> {
        ranges(&[])
    }
}
