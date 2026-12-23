//! The three affine rows of each matrix, in device byte order.
use exact_game_asset::skeleton::Matrix;

pub(super) fn encode_into<'a>(rows: impl Iterator<Item = &'a Matrix>, out: &mut [u8]) {
    for (matrix, bytes) in rows.zip(out.as_chunks_mut::<48>().0) {
        for (value, bytes) in matrix.0.iter().flatten().zip(bytes.as_chunks_mut::<4>().0) {
            *bytes = value.to_le_bytes();
        }
    }
}
