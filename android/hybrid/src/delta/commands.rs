use super::push_u32;
use exact_core_engine::{HostCommand as Command, RevealPosition::*};

pub(super) fn encode(buf: &mut Vec<u8>, commands: &mut Vec<Command>) {
    if commands.is_empty() {
        return;
    }
    push_u32(buf, 0x4558_5256); // EXRV
    push_u32(buf, commands.len() as u32);
    for command in commands.drain(..) {
        let words = match command {
            Command::RevealInsets(id, edges) => {
                let [t, r, b, l] = edges.map(|v| v as u32);
                [id, 0, t, r, b, l]
            }
            Command::Reveal(
                id,
                Align {
                    block,
                    inline,
                    smooth,
                },
            ) => [id, 1, block.into(), inline.into(), smooth.into(), 0],
            Command::Reveal(id, Offset(bits)) => [id, 2, bits, 0, 0, 0],
            Command::Focus(id) => [id, 3, 0, 0, 0, 0],
            Command::Blur => [0, 4, 0, 0, 0, 0],
            #[cfg(exact_field_commands)]
            Command::BlurField(id) => [id, 4, 0, 0, 0, 0],
            _ => unreachable!("only list and field commands enter this tail"),
        };
        buf.extend(words.into_iter().flat_map(u32::to_le_bytes));
    }
}
