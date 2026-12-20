// Each scene catalogue supplies its own NaturalImageSize record type.
use core::slice;

/// Decode host-reported natural image sizes from a C record array and UTF-8 arena (`P11`).
///
/// # Safety
/// `records` is readable for `n` items and `arena` is readable for `len` bytes when non-empty.
#[doc(hidden)]
pub unsafe fn decode_image_sizes(
    records: *const exact_scene::NaturalImageSize,
    n: usize,
    arena: *const u8,
    len: usize,
) -> Result<Vec<exact_image_api::ImageSize>, &'static str> {
    if records.is_null() || (arena.is_null() && len != 0) {
        return Err("image size records and source arena must be present; report the shown source");
    }
    let recs = slice::from_raw_parts(records, n);
    let bytes = if len == 0 {
        &[]
    } else {
        slice::from_raw_parts(arena, len)
    };
    let mut decoded = Vec::with_capacity(n);
    for r in recs {
        let Some(source) = bytes
            .get(r.source_offset as usize..)
            .and_then(|b| b.get(..r.source_count as usize))
            .and_then(|b| core::str::from_utf8(b).ok())
        else {
            return Err("image size source is outside its UTF-8 arena; report the shown source");
        };
        decoded.push(exact_image_api::ImageSize {
            session: r.session,
            revision: r.revision,
            node: r.node,
            generation: r.generation,
            source: source.into(),
            width: r.width,
            height: r.height,
        });
    }
    Ok(decoded)
}
