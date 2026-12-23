//! Bounded Unicode text transfer for native Windows controls (LLP 1197 D2).
use windows::core::{Error, Owned, Result};
use windows::Win32::{
    Foundation::*,
    System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT},
};

#[cfg(any(feature = "text-drag", feature = "field-drop"))]
pub(crate) const DRAG_BYTES: usize = 64 * 1024;

#[cfg(any(feature = "text-drag", feature = "field-drop"))]
pub(crate) fn drag_format() -> windows::Win32::System::Com::FORMATETC {
    use windows::Win32::System::Com::*;
    FORMATETC {
        cfFormat: CF_UNICODETEXT.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}

const TEXT: u32 = CF_UNICODETEXT.0 as u32;
const MAX_UNITS: usize = 8 * 1024 * 1024;

struct Clipboard;
impl Clipboard {
    fn open(hwnd: HWND) -> Result<Self> {
        unsafe { OpenClipboard(Some(hwnd))? };
        Ok(Self)
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

unsafe fn locked<T>(block: HGLOBAL, use_data: impl FnOnce(*mut u16) -> Result<T>) -> Result<T> {
    let data = GlobalLock(block);
    if data.is_null() {
        return Err(Error::from_thread());
    }
    let result = use_data(data.cast());
    // Releasing the last lock returns zero with ERROR_SUCCESS.
    SetLastError(ERROR_SUCCESS);
    if GlobalUnlock(block).is_err() && GetLastError() != ERROR_SUCCESS {
        return Err(Error::from_thread());
    }
    result
}

fn lf(units: impl Iterator<Item = u16>) -> impl Iterator<Item = u16> {
    let mut cr = false;
    units.filter_map(move |u| {
        let skip = cr && u == 10;
        cr = u == 13;
        (!skip).then_some(if cr { 10 } else { u })
    })
}

/// Copy Unicode text, including the case where a chunk ends between CR and LF.
/// The caller owns the window and decides whether the input may write.
pub fn write<'a>(hwnd: HWND, chunks: impl Iterator<Item = &'a str> + Clone) -> Result<()> {
    let block = unicode(chunks)?;
    unsafe {
        // Finish allocation and conversion before disturbing the clipboard.
        let _clipboard = Clipboard::open(hwnd)?;
        EmptyClipboard()?;
        SetClipboardData(TEXT, Some(HANDLE(block.0)))?;
        std::mem::forget(block);
        Ok(())
    }
}

pub(crate) fn unicode<'a>(chunks: impl Iterator<Item = &'a str> + Clone) -> Result<Owned<HGLOBAL>> {
    let mut size = 1;
    for unit in lf(chunks.clone().flat_map(str::encode_utf16)) {
        size += 1 + usize::from(unit == 10);
        if unit == 0 || size > MAX_UNITS {
            return Err(E_INVALIDARG.into());
        }
    }
    unsafe {
        let block = Owned::new(GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, size * 2)?);
        locked(*block, |data| {
            // Leave the final zero from GlobalAlloc as the terminator.
            let mut dest = std::slice::from_raw_parts_mut(data, size - 1).iter_mut();
            for unit in lf(chunks.flat_map(str::encode_utf16)) {
                if unit == 0 {
                    return Err(E_INVALIDARG.into());
                }
                if unit == 10 {
                    *dest.next().ok_or(E_INVALIDARG)? = 13;
                }
                *dest.next().ok_or(E_INVALIDARG)? = unit;
            }
            if dest.len() != 0 {
                return Err(E_INVALIDARG.into());
            }
            Ok(())
        })?;
        Ok(block)
    }
}

#[cfg(feature = "clipboard-paste")]
pub fn has_text() -> bool {
    unsafe { IsClipboardFormatAvailable(TEXT).is_ok() }
}

#[cfg(feature = "clipboard-paste")]
pub fn paste(hwnd: HWND, multiline: bool) -> Result<Option<String>> {
    let text = unsafe {
        let _clipboard = Clipboard::open(hwnd)?;
        if !has_text() {
            return Ok(None);
        }
        let block = HGLOBAL(GetClipboardData(TEXT)?.0);
        decode(block, multiline, MAX_UNITS)?
    };
    Ok((!text.is_empty()).then_some(text))
}

#[cfg(feature = "clipboard-paste")]
unsafe fn decode(block: HGLOBAL, multiline: bool, units: usize) -> Result<String> {
    // GlobalSize includes any padding beyond the text terminator.
    let size = (GlobalSize(block) / 2).min(units);
    if size == 0 {
        return Err(E_INVALIDARG.into());
    }
    locked(block, |data| {
        let data = std::slice::from_raw_parts(data, size);
        let end = data.iter().position(|&u| u == 0).ok_or(E_INVALIDARG)?;
        // Each non-ASCII UTF-16 unit can need up to two extra UTF-8 bytes.
        let wide = data[..end].iter().filter(|&&u| u >= 128).count();
        let mut text = String::with_capacity(end + 2 * wide);
        let mut cr = false;
        for ch in char::decode_utf16(data[..end].iter().copied()) {
            let ch = ch.map_err(|_| E_INVALIDARG)?;
            if ch != '\r' && ch != '\n' {
                text.push(ch);
            } else if multiline && !(cr && ch == '\n') {
                text.push('\n');
            }
            cr = ch == '\r';
        }
        Ok(text)
    })
}

#[cfg(feature = "field-drop")]
pub(crate) unsafe fn dropped(block: HGLOBAL) -> Result<String> {
    // Each LF can arrive as a CRLF pair. Include the terminator.
    let text = decode(block, true, 2 * DRAG_BYTES + 1)?;
    if text.is_empty() || text.len() > DRAG_BYTES {
        return Err(E_INVALIDARG.into());
    }
    Ok(text)
}

#[cfg(feature = "fields")]
pub fn replacement(
    hwnd: HWND,
    store: &exact_windows_editor::tsf::Store,
    command: u32,
    multiline: bool,
) -> Result<Option<String>> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    store.stop_group();
    if command == WM_PASTE {
        return paste(hwnd, multiline);
    }
    if store.selection().is_empty() {
        return Ok(None);
    }
    if command == WM_CLEAR {
        return Ok(Some(String::new()));
    }
    write(hwnd, store.selected_rope()?.chunks())?;
    Ok((command == WM_CUT).then(String::new))
}
