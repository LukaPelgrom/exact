//! Decode one HEIC or AVIF still with the codecs installed in Windows.
use exact_linux_api::Raster;
use windows::{
    core::Result,
    Win32::{Foundation::E_INVALIDARG, Graphics::Imaging::*, System::Com::*},
};

/// The `ftyp` box names the brand at byte eight. A JPEG segment can hold the
/// same bytes, so refuse its marker.
pub(super) fn heif(bytes: &[u8]) -> bool {
    let brand = bytes.get(4..12);
    bytes.len() <= 8 << 20
        && !bytes.starts_with(&[0xff, 0xd8])
        && matches!(
            brand,
            Some(b"ftypheic" | b"ftypheix" | b"ftypmif1" | b"ftypavif")
        )
}

/// The size to scale the first frame to. Refuse a frame outside the limits.
fn target((w, h): (u32, u32), limit: u16) -> Option<(u32, u32)> {
    let side = 1..=8192;
    (side.contains(&w) && side.contains(&h) && w * h <= 1 << 24)
        .then(|| super::scaled((w, h), limit))
}

/// The scaled pixels and the upright size of the frame before scaling.
pub(super) fn decode(bytes: &[u8], limit: u16) -> Result<(Raster, u32, u32)> {
    // SAFETY: `frame` releases every interface before CoUninitialize, and its
    // stream borrows `bytes` only until then. A thread already in another
    // apartment can use the codecs from there.
    unsafe {
        let entered = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let result = frame(bytes, limit);
        if entered {
            CoUninitialize();
        }
        result
    }
}

unsafe fn frame(bytes: &[u8], limit: u16) -> Result<(Raster, u32, u32)> {
    let factory: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let stream = factory.CreateStream()?;
    stream.InitializeFromMemory(bytes)?;
    let decoder = factory.CreateDecoder(&GUID_ContainerFormatHeif, std::ptr::null())?;
    decoder.Initialize(&stream, WICDecodeMetadataCacheOnDemand)?;
    let frame = decoder.GetFrame(0)?;
    let (mut w, mut h) = (0, 0);
    frame.GetSize(&mut w, &mut h)?;
    let (width, height) = target((w, h), limit).ok_or(E_INVALIDARG)?;
    let scaler = factory.CreateBitmapScaler()?;
    scaler.Initialize(&frame, width, height, WICBitmapInterpolationModeFant)?;
    let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, &scaler)?;
    let mut rgba = vec![0; (width * height * 4) as usize];
    source.CopyPixels(std::ptr::null(), width * 4, &mut rgba)?;
    let raster = Raster {
        width,
        height,
        rgba,
    };
    Ok((raster, w, h))
}

#[cfg(test)]
#[path = "../../tests/files/wic.rs"]
mod tests;
