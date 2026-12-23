//! Send the canvas the boxes that blur what is drawn behind them (`progressive-blur`).

use exact_scene::Material;

const BACKDROP_TAIL_MAGIC: u32 = 0x4558_4242;
/// `progressive-blur` is the last row of kernel MATERIALS; a `Material` row stores 1 + its index.
const PROGRESSIVE_BLUR: u32 = 37;

impl crate::Session {
    /// Append the whole `(node, radius in dp)` list when it differs from the last one sent. A box of
    /// radius zero is not in it. A whole delta without the tail tells the canvas that no box blurs
    /// its backdrop.
    pub(crate) fn encode_backdrop_tail(&mut self, buf: &mut Vec<u8>, whole: bool) {
        let current: Vec<(u32, f32)> = self
            .snapshot
            .rows::<Material>()
            .iter()
            .filter(|(_, (row, _))| row.material == PROGRESSIVE_BLUR && row.blur_radius > 0.0)
            .map(|(&id, (row, _))| (id as u32, row.blur_radius))
            .collect();
        let changed = current != self.sent_backdrops;
        if !changed && !(whole && !current.is_empty()) {
            return;
        }
        buf.extend_from_slice(&BACKDROP_TAIL_MAGIC.to_le_bytes());
        buf.extend_from_slice(&(current.len() as u32).to_le_bytes());
        for &(id, radius) in &current {
            buf.extend_from_slice(&id.to_le_bytes());
            buf.extend_from_slice(&radius.to_le_bytes());
        }
        self.sent_backdrops = current;
    }
}
