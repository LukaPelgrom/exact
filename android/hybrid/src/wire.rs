//! Checked reads for Android scene delta tails.
use exact_plan::bytes::Reader;

pub(super) fn tagged(bytes: &[u8], magic: u32) -> Option<Reader<'_>> {
    let mut reader = Reader::new(bytes);
    (reader.u32().ok()? == magic).then_some(reader)
}

// Android strings use a u32 byte count without the plan codec's size limit.
#[cfg(all(exact_native, any(exact_native_views, exact_video, exact_dialogs)))]
pub(super) fn string(reader: &mut Reader<'_>) -> Option<String> {
    let len = reader.u32().ok()? as usize;
    std::str::from_utf8(reader.bytes(len).ok()?)
        .ok()
        .map(str::to_owned)
}

/// Check that the fixed part of every row fits before reserving space.
/// The reservation limit never caps the number of decoded rows.
pub(super) fn rows<T>(
    reader: &mut Reader<'_>,
    min_bytes: usize,
    reserve_limit: usize,
    mut read: impl FnMut(&mut Reader<'_>) -> Option<T>,
) -> Option<Vec<T>> {
    let count = reader.u32().ok()? as usize;
    if reader.reserve(count, min_bytes) < count {
        return None;
    }
    let mut rows = Vec::with_capacity(count.min(reserve_limit));
    for _ in 0..count {
        rows.push(read(reader)?);
    }
    Some(rows)
}
