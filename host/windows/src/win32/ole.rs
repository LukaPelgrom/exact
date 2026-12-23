//! Copy-only Unicode offers for a native OLE drag. No object borrows a window or engine.
use super::clipboard;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use windows::{
    core::{implement, Ref, Result, BOOL, HRESULT},
    Win32::{
        Foundation::*,
        System::{Com::*, Ole::*, SystemServices::*},
        UI::Shell::SHCreateStdEnumFmtEtc,
    },
};

#[implement(IDataObject)]
struct Text(String);

pub(super) fn data(text: String) -> Result<IDataObject> {
    if text.is_empty() || text.len() > clipboard::DRAG_BYTES || text.contains('\0') {
        return Err(E_INVALIDARG.into());
    }
    Ok(Text(text).into())
}

impl IDataObject_Impl for Text_Impl {
    fn QueryGetData(&self, request: *const FORMATETC) -> HRESULT {
        let Some(f) = (unsafe { request.as_ref() }) else {
            return E_POINTER;
        };
        if f.cfFormat != CF_UNICODETEXT.0 {
            DV_E_FORMATETC
        } else if f.lindex != -1 {
            DV_E_LINDEX
        } else if f.dwAspect != DVASPECT_CONTENT.0 {
            DV_E_DVASPECT
        } else if f.tymed & TYMED_HGLOBAL.0 as u32 == 0 {
            DV_E_TYMED
        } else {
            S_OK
        }
    }

    fn GetData(&self, request: *const FORMATETC) -> Result<STGMEDIUM> {
        self.QueryGetData(request).ok()?;
        let block = clipboard::unicode(std::iter::once(self.0.as_str()))?;
        let medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: *block },
            ..Default::default()
        };
        // Each caller owns its block until ReleaseStgMedium.
        std::mem::forget(block);
        Ok(medium)
    }

    fn EnumFormatEtc(&self, direction: u32) -> Result<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        unsafe { SHCreateStdEnumFmtEtc(&[clipboard::drag_format()]) }
    }

    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, out: *mut FORMATETC) -> HRESULT {
        if out.is_null() {
            return E_POINTER;
        }
        unsafe { out.write(FORMATETC::default()) };
        E_NOTIMPL
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> Result<()> {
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

#[implement(IDropSource)]
struct Source(Arc<AtomicBool>);

pub(super) fn source(stop: Arc<AtomicBool>) -> IDropSource {
    Source(stop).into()
}

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool()
            || self.0.load(Ordering::Acquire)
            || keys.0 & (MK_RBUTTON.0 | MK_MBUTTON.0) != 0
        {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}
