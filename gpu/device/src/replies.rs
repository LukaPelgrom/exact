use crate::{wire::*, *};
impl Wire for String {
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn schema() -> String {
        "\"string\"".into()
    }
    #[inline]
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u64).put(out);
        out.extend_from_slice(self.as_bytes());
    }
    #[inline]
    fn get(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let n = r.vector_len()?;
        std::str::from_utf8(r.take(n)?)
            .map(str::to_owned)
            .map_err(|_| DecodeError("reply UTF-8"))
    }
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn examples_for(_browser: bool) -> Vec<Self> {
        vec![String::new(), "repair descriptor".into(), "λ".into()]
    }
}
wire_newtype!(SubmissionId(u64));
const MAGIC: &[u8; 4] = b"EGRP";
const VERSION: u32 = 1;
/// Generates the host reader's descriptor from the wire declarations; no parallel field list.
#[cfg(not(target_arch = "wasm32"))]
pub fn reply_schema() -> String {
    format!(
        "// Generated from the Rust wire declarations; regenerate with the fixture generator.\nexport const replySchema = {{magic:{:?},version:{},record:{}}};\n",
        std::str::from_utf8(MAGIC).expect("ASCII magic"),
        VERSION,
        Reply::schema()
    )
}
/// Generated field mutations cover every reply variant, including nested formats.
#[cfg(not(target_arch = "wasm32"))]
pub fn reply_examples() -> Vec<Reply> {
    Reply::examples_for(true)
}
/// Encodes an ordered reply batch with a version and checksum; identities are preserved.
pub fn encode_replies(replies: &[Reply]) -> Vec<u8> {
    let cap: usize =
        24 + replies.len() * 32
            + replies
                .iter()
                .map(|r| match &r.body {
                    ReplyBody::Readback { bytes, .. } | ReplyBody::BufferReadback { bytes, .. } => {
                        bytes.len() + 24
                    }
                    ReplyBody::Fault { reason, .. }
                    | ReplyBody::Refused(Refusal { reason, .. }) => reason.len() + 12,
                    _ => 0,
                })
                .sum::<usize>();
    let mut out = Vec::with_capacity(cap);
    out.extend_from_slice(MAGIC);
    VERSION.put(&mut out);
    (replies.len() as u64).put(&mut out);
    for reply in replies {
        reply.put(&mut out);
    }
    checksum(&out).put(&mut out);
    out
}
/// Refuses invalid versions, lengths, UTF-8, tags, checksums, truncation and trailing bytes.
pub fn decode_replies(bytes: &[u8]) -> Result<Vec<Reply>, DecodeError> {
    let (body, want) = split_checksum(bytes)?;
    if want != checksum(body) {
        return Err(DecodeError("checksum mismatch"));
    }
    let mut r = Reader(body);
    if r.take(4)? != MAGIC || u32::get(&mut r)? != VERSION {
        return Err(DecodeError("reply magic or version"));
    }
    let replies = Vec::<Reply>::get(&mut r)?;
    if !r.0.is_empty() {
        return Err(DecodeError("trailing bytes"));
    }
    Ok(replies)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_reply_field_roundtrips_and_seeds_are_refused() {
        for reply in Reply::examples() {
            let good = encode_replies(std::slice::from_ref(&reply));
            assert_eq!(decode_replies(&good).unwrap(), [reply]);
            for end in 0..good.len() {
                assert!(decode_replies(&good[..end]).is_err());
            }
            for i in 0..good.len() {
                let mut bad = good.clone();
                bad[i] ^= 1;
                assert!(decode_replies(&bad).is_err());
            }
        }
    }
    #[test]
    fn valid_checksum_cannot_hide_bad_lengths_tags_or_text() {
        let good = encode_replies(&[Reply {
            submission: SubmissionId(1),
            generation: 1,
            body: ReplyBody::Refused(Refusal {
                command_index: 0,
                reason: "x".into(),
            }),
        }]);
        for (offset, replacement) in [
            (4, vec![2]),
            (8, vec![255; 8]),
            (28, vec![255; 4]),
            (36, vec![255; 8]),
            (44, vec![255]),
        ] {
            let mut bad = good[..good.len() - 8].to_vec();
            bad[offset..offset + replacement.len()].copy_from_slice(&replacement);
            checksum(&bad).put(&mut bad);
            assert!(decode_replies(&bad).is_err());
        }
        let mut trailing = good[..good.len() - 8].to_vec();
        trailing.push(0);
        checksum(&trailing).put(&mut trailing);
        assert!(decode_replies(&trailing).is_err());
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn present_skipped_preserves_its_surface() {
    let reply = Reply {
        submission: SubmissionId(42),
        generation: 3,
        body: ReplyBody::PresentSkipped {
            surface: SurfaceId(17),
        },
    };
    let bytes = encode_replies(std::slice::from_ref(&reply));
    assert_eq!(&bytes[28..32], &7u32.to_le_bytes());
    assert_eq!(decode_replies(&bytes).unwrap(), [reply]);
}
