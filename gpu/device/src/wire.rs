use crate::*;
pub(crate) const FRAME_MAGIC: &[u8; 4] = b"EGPU";
pub(crate) const FRAME_VERSION: u32 = 5;
const LIVE: u32 = 1 << 31;

/// A malformed wire record; the context names the field type to repair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeError(pub &'static str);
pub(crate) struct Reader<'a>(pub &'a [u8]);
impl<'a> Reader<'a> {
    #[inline]
    pub(crate) fn vector_len(&mut self) -> Result<usize, DecodeError> {
        let n = usize::try_from(u64::get(self)?).map_err(|_| DecodeError("length overflow"))?;
        if n > self.0.len() {
            return Err(DecodeError("length exceeds input"));
        }
        Ok(n)
    }
    fn vector_capacity<T>(&self, count: usize) -> usize {
        // Beyond 1024 items, limit speculative allocation to the remaining input bytes.
        count.min((self.0.len() / size_of::<T>().max(1)).max(1024))
    }
    #[inline]
    pub(crate) fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        let part = self.0.get(..n).ok_or(DecodeError("truncated field"))?;
        self.0 = &self.0[n..];
        Ok(part)
    }
}
pub(crate) trait Wire: Sized {
    fn put(&self, out: &mut Vec<u8>);
    #[inline]
    fn put_slice(slice: &[Self], out: &mut Vec<u8>) {
        for value in slice {
            value.put(out);
        }
    }
    fn get(input: &mut Reader<'_>) -> Result<Self, DecodeError>;
    #[inline]
    fn get_vec(r: &mut Reader<'_>, n: usize) -> Result<Vec<Self>, DecodeError> {
        let mut out = Vec::with_capacity(r.vector_capacity::<Self>(n));
        for _ in 0..n {
            out.push(Self::get(r)?);
        }
        Ok(out)
    }
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn examples_for(browser: bool) -> Vec<Self>;
    #[cfg(test)]
    fn examples() -> Vec<Self> {
        Self::examples_for(false)
    }
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn schema() -> String;
}
macro_rules! number {
    ($($t:ty $({ $($extra:item)* })?),*) => {$(
        impl Wire for $t {
            // Sharing the append across fields keeps the WebGPU command ring smaller.
            #[cfg_attr(target_arch = "wasm32", inline(never))]
            #[cfg_attr(not(target_arch = "wasm32"), inline)]
            fn put(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
            #[inline] fn get(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
                let (head, rest) = r.0.split_first_chunk::<{ size_of::<Self>() }>().ok_or(DecodeError("truncated field"))?;
                r.0 = rest;
                Ok(Self::from_le_bytes(*head))
            }
            $($($extra)*)?
            #[cfg(any(test, not(target_arch = "wasm32")))]
            fn examples_for(_browser: bool) -> Vec<Self> { vec![0, 1, Self::MAX] }
            #[cfg(any(test, not(target_arch = "wasm32")))]
            fn schema() -> String { format!("{:?}", stringify!($t)) }
        }
    )*};
}
number!(u8 {
    #[inline] fn put_slice(slice: &[Self], out: &mut Vec<u8>) { out.extend_from_slice(slice); }
    #[inline] fn get_vec(r: &mut Reader<'_>, n: usize) -> Result<Vec<Self>, DecodeError> { Ok(r.take(n)?.to_vec()) }
}, u32, i32, u64);
impl Wire for bool {
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn schema() -> String {
        "\"bool\"".into()
    }
    fn put(&self, out: &mut Vec<u8>) {
        u8::from(*self).put(out);
    }
    fn get(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match u8::get(r)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(DecodeError("bool")),
        }
    }
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn examples_for(_browser: bool) -> Vec<Self> {
        vec![false, true]
    }
}
impl<T: Wire> Wire for Vec<T> {
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn schema() -> String {
        format!("{{\"vec\":{}}}", T::schema())
    }
    #[inline]
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u64).put(out);
        T::put_slice(self, out);
    }
    #[inline]
    fn get(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let n = r.vector_len()?;
        T::get_vec(r, n)
    }
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn examples_for(_browser: bool) -> Vec<Self> {
        vec![vec![], T::examples_for(_browser)]
    }
}
impl<T: Wire> Wire for Option<T> {
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn schema() -> String {
        format!("{{\"option\":{}}}", T::schema())
    }
    fn put(&self, out: &mut Vec<u8>) {
        self.is_some().put(out);
        if let Some(v) = self {
            v.put(out);
        }
    }
    fn get(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        if bool::get(r)? {
            Ok(Some(T::get(r)?))
        } else {
            Ok(None)
        }
    }
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn examples_for(_browser: bool) -> Vec<Self> {
        std::iter::once(None)
            .chain(T::examples_for(_browser).into_iter().map(Some))
            .collect()
    }
}
impl<T: Wire, const N: usize> Wire for [T; N] {
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn schema() -> String {
        format!("{{\"array\":[{},{}]}}", N, T::schema())
    }
    fn put(&self, out: &mut Vec<u8>) {
        for v in self {
            v.put(out);
        }
    }
    fn get(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let mut items: [Option<T>; N] = [const { None }; N];
        for slot in &mut items {
            *slot = Some(T::get(r)?);
        }
        Ok(std::array::from_fn(|i| items[i].take().unwrap()))
    }
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn examples_for(_browser: bool) -> Vec<Self> {
        let mut out = vec![std::array::from_fn(|_| T::examples_for(_browser).remove(0))];
        for field in 0..N {
            for value in 0..T::examples_for(_browser).len() {
                out.push(std::array::from_fn(|i| {
                    T::examples_for(_browser).swap_remove(if i == field { value } else { 0 })
                }));
            }
        }
        out
    }
}
macro_rules! record {
    ($name:ident { $($field:ident : $ty:ty),* $(,)? }) => {
        #[doc = concat!(stringify!($name), " is a wire record; invalid uses are refused by validate.")]
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct $name { $(pub $field: $ty),* }
        impl crate::wire::Wire for $name {
            #[cfg(any(test, not(target_arch = "wasm32")))]
            fn schema() -> String {
                format!("{{\"record\":[{}]}}", [$(format!("[{:?},{}]", stringify!($field), <$ty as crate::wire::Wire>::schema())),*].join(","))
            }
            fn put(&self, out: &mut Vec<u8>) { let Self { $($field),* } = self; $($field.put(out);)* }
            fn get(r: &mut crate::wire::Reader<'_>) -> Result<Self, DecodeError> { Ok(Self { $($field: <$ty as crate::wire::Wire>::get(r)?),* }) }
            #[cfg(any(test, not(target_arch = "wasm32")))]
            fn examples_for(_browser: bool) -> Vec<Self> {
                let base = Self { $($field: <$ty as crate::wire::Wire>::examples_for(_browser).remove(0)),* };
                let mut all = vec![base.clone()];
                $(for value in <$ty as crate::wire::Wire>::examples_for(_browser) { let mut next = base.clone(); next.$field = value; all.push(next); })*
                all
            }
        }
    };
}
#[cfg(any(test, not(target_arch = "wasm32")))]
macro_rules! variant_cases {
    ($out:ident, $name:ident, $variant:ident, $browser:ident, [$($field:ident:$ty:ty),*];) => {};
    ($out:ident, $name:ident, $variant:ident, $browser:ident, [$($field:ident:$ty:ty),*]; $next:ident:$next_ty:ty $(,$rest:ident:$rest_ty:ty)*) => {
        for value in <$next_ty as crate::wire::Wire>::examples_for($browser) {
            $(let $field=<$ty as crate::wire::Wire>::examples_for($browser).remove(0); let _=&$field;)*
            let $next=value;
            $out.push($name::$variant($($field),*));
        }
        crate::wire::variant_cases!($out,$name,$variant,$browser,[$($field:$ty),*];$($rest:$rest_ty),*);
    };
}
#[cfg(any(test, not(target_arch = "wasm32")))]
macro_rules! named_cases {
    ($out:ident, $name:ident, $variant:ident, $browser:ident, [$($field:ident:$ty:ty),*];) => {};
    ($out:ident, $name:ident, $variant:ident, $browser:ident, [$($field:ident:$ty:ty),*]; $next:ident:$next_ty:ty $(,$rest:ident:$rest_ty:ty)*) => {
        for value in <$next_ty as crate::wire::Wire>::examples_for($browser) {
            $(let $field=<$ty as crate::wire::Wire>::examples_for($browser).remove(0); let _=&$field;)*
            let $next=value;
            $out.push($name::$variant {$($field),*});
        }
        crate::wire::named_cases!($out,$name,$variant,$browser,[$($field:$ty),*];$($rest:$rest_ty),*);
    };
}
macro_rules! variants {
    (@web [] $entry:expr) => { Some($entry) };
    (@web [$target:literal] $entry:expr) => { None };
    (@include [] $browser:ident) => { true };
    (@include [$target:literal] $browser:ident) => { !$browser };
    ($(#[doc = $doc:literal])* $name:ident { $($(#[native_only = $target:literal])? $variant:ident $(($($field:ident : $ty:ty),*))? $({$($key:ident : $kind:ty),*})? = $tag:literal),* $(,)? }) => {
        $(#[doc = $doc])*
        #[doc = concat!(stringify!($name), " is a closed wire choice; unknown tags are refused by decode.")]
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub enum $name { $($(#[cfg(not(target_arch = $target))])? $variant $(($($ty),*))? $({$($key:$kind),*})?),* }
        impl crate::wire::Wire for $name {
            #[cfg(any(test, not(target_arch = "wasm32")))]
            fn schema() -> String {
                format!("{{\"variants\":[{}]}}", [$(crate::wire::variants!(@web [$($target)?] {
                    let fields: Vec<String> = vec![$($(format!("[{:?},{}]", stringify!($field), <$ty as crate::wire::Wire>::schema())),*)? $($(format!("[{:?},{}]", stringify!($key), <$kind as crate::wire::Wire>::schema())),*)?];
                    format!("[{}, {:?}, [{}]]", $tag, stringify!($variant), fields.join(","))
                })),*].into_iter().flatten().collect::<Vec<_>>().join(","))
            }
            #[inline]
            fn put(&self, out: &mut Vec<u8>) {
                match self { $($(#[cfg(not(target_arch = $target))])? Self::$variant $(($($field),*))? $({$($key),*})? => { ($tag as u32).put(out); $($($field.put(out);)*)? $($($key.put(out);)*)? }),* }
            }
            #[inline]
            fn get(r: &mut crate::wire::Reader<'_>) -> Result<Self, DecodeError> {
                match <u32 as crate::wire::Wire>::get(r)? { $($(#[cfg(not(target_arch = $target))])? $tag => Ok(Self::$variant $(( $(<$ty as crate::wire::Wire>::get(r)?),* ))? $({$($key:<$kind as crate::wire::Wire>::get(r)?),*})?)),*, _ => Err(DecodeError(stringify!($name))) }
            }
            #[cfg(any(test, not(target_arch = "wasm32")))]
            fn examples_for(_browser: bool) -> Vec<Self> {
                let mut all = Vec::new();
                $(
                    $(#[cfg(not(target_arch = $target))])?
                    if crate::wire::variants!(@include [$($target)?] _browser) {
                        all.push(Self::$variant $(($(<$ty as crate::wire::Wire>::examples_for(_browser).remove(0)),*))? $({$($key:<$kind as crate::wire::Wire>::examples_for(_browser).remove(0)),*})?);
                    }
                )*
                $(
                    $(#[cfg(not(target_arch = $target))])?
                    if crate::wire::variants!(@include [$($target)?] _browser) {
                        $(crate::wire::variant_cases!(all,Self,$variant,_browser,[$($field:$ty),*];$($field:$ty),*);)?
                        $(crate::wire::named_cases!(all,Self,$variant,_browser,[$($key:$kind),*];$($key:$kind),*);)?
                    }
                )*
                all
            }
        }
    };
}
macro_rules! wire_newtype {
    ($name:ident($inner:ty) $(, examples: $ex:expr)?) => {
        impl crate::wire::Wire for $name {
            #[inline] fn put(&self, out: &mut Vec<u8>) { self.0.put(out); }
            #[inline] fn get(r: &mut crate::wire::Reader<'_>) -> Result<Self, DecodeError> { Ok(Self(<$inner as crate::wire::Wire>::get(r)?)) }
            #[cfg(any(test, not(target_arch = "wasm32")))] fn schema() -> String { <$inner as crate::wire::Wire>::schema() }
            #[cfg(any(test, not(target_arch = "wasm32")))]
            fn examples_for(_b: bool) -> Vec<Self> { wire_newtype!(@ex $inner, _b $(, $ex)?) }
        }
    };
    (@ex $inner:ty, $b:ident) => { <$inner as crate::wire::Wire>::examples_for($b).into_iter().map(Self).collect() };
    (@ex $inner:ty, $b:ident, $ex:expr) => { $ex };
}
#[cfg(any(test, not(target_arch = "wasm32")))]
pub(crate) use {named_cases, variant_cases};
pub(crate) use {record, variants, wire_newtype};

/// Encodes every bit, including floating point payloads; schema version is five.
pub fn encode(frame: &Frame) -> Vec<u8> {
    encode_inner(
        frame,
        #[cfg(test)]
        0,
    )
}
pub(crate) fn encode_inner(frame: &Frame, #[cfg(test)] fault: u8) -> Vec<u8> {
    #[cfg(test)]
    let mutated;
    #[cfg(test)]
    let frame = if fault != 0 {
        mutated = Frame {
            commands: if fault == 1 {
                vec![]
            } else {
                frame.commands.clone()
            },
            bytes: if fault == 2 {
                vec![]
            } else {
                frame.bytes.clone()
            },
        };
        &mutated
    } else {
        frame
    };
    let mut out = Vec::new();
    encode_into(
        frame,
        &mut out,
        false,
        #[cfg(all(test, debug_assertions))]
        false,
    );
    out
}

fn encode_into(
    frame: &Frame,
    out: &mut Vec<u8>,
    live: bool,
    #[cfg(all(test, debug_assertions))] excess: bool,
) -> usize {
    out.clear();
    // Allow for both lengths, magic, version and checksum, plus a typical command.
    out.reserve(32 + 32 * frame.commands.len() + frame.bytes.len());
    out.extend_from_slice(FRAME_MAGIC);
    (FRAME_VERSION | if live { LIVE } else { 0 }).put(out);
    frame.commands.put(out);
    (frame.bytes.len() as u64).put(out);
    let headers = out.len();
    // A larger descriptor can exceed the estimate. Keep the arena from doubling.
    out.reserve_exact(frame.bytes.len() + size_of::<u64>());
    out.extend_from_slice(&frame.bytes);
    let checked = if live { headers } else { out.len() };
    #[cfg(all(test, debug_assertions))]
    let scanned = if live && excess { out.len() } else { checked };
    #[cfg(not(all(test, debug_assertions)))]
    let scanned = checked;
    #[cfg(debug_assertions)]
    let mut visited = 0;
    checksum_evaluated(
        &out[..scanned],
        #[cfg(debug_assertions)]
        &mut visited,
    )
    .put(out);
    #[cfg(debug_assertions)]
    return visited;
    #[cfg(not(debug_assertions))]
    return checked;
}
pub(crate) fn split_checksum(bytes: &[u8]) -> Result<(&[u8], u64), DecodeError> {
    let end = bytes
        .len()
        .checked_sub(8)
        .ok_or(DecodeError("truncated checksum"))?;
    Ok((&bytes[..end], u64::get(&mut Reader(&bytes[end..]))?))
}
/// Refuses unknown versions, tags, overflow, truncation and trailing bytes.
pub fn decode(bytes: &[u8]) -> Result<Frame, DecodeError> {
    let (body, want) = split_checksum(bytes)?;
    if want != checksum(body) {
        return Err(DecodeError("checksum mismatch"));
    }
    let mut r = Reader(body);
    if r.take(4)? != FRAME_MAGIC || u32::get(&mut r)? != FRAME_VERSION {
        return Err(DecodeError("magic or version"));
    }
    let commands = Vec::<Command>::get(&mut r)?;
    let n = r.vector_len()?;
    let arena = r.take(n)?.to_vec();
    if !r.0.is_empty() {
        return Err(DecodeError("trailing bytes"));
    }
    Ok(Frame {
        commands,
        bytes: arena,
    })
}
pub(crate) fn checksum(bytes: &[u8]) -> u64 {
    checksum_evaluated(
        bytes,
        #[cfg(debug_assertions)]
        &mut 0,
    )
}
fn checksum_evaluated(bytes: &[u8], #[cfg(debug_assertions)] visited: &mut usize) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |sum, byte| {
        #[cfg(debug_assertions)]
        {
            *visited += 1;
        }
        (sum ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

impl Frame {
    /// Encodes an immediate handoff within one worker's memory, reusing `out`.
    /// The high version bit marks a checksum of commands and lengths only.
    /// The arena is copied once as a slice. Use `encode` for a recording or transfer.
    pub fn encode_live(&self, out: &mut Vec<u8>) {
        encode_into(
            self,
            out,
            true,
            #[cfg(all(test, debug_assertions))]
            false,
        );
    }

    /// Reads a local handoff, refusing malformed commands, lengths and headers.
    /// Payload corruption is outside this checksum; transported data uses `decode`.
    pub fn decode_live(bytes: &[u8]) -> Result<Self, DecodeError> {
        let (body, want) = split_checksum(bytes)?;
        let mut r = Reader(body);
        if r.take(4)? != FRAME_MAGIC || u32::get(&mut r)? != FRAME_VERSION | LIVE {
            return Err(DecodeError("magic or version"));
        }
        let commands = Vec::<Command>::get(&mut r)?;
        let n = usize::try_from(u64::get(&mut r)?).map_err(|_| DecodeError("length overflow"))?;
        let headers = body.len() - r.0.len();
        let arena = r.take(n)?;
        if !r.0.is_empty() {
            return Err(DecodeError("trailing bytes"));
        }
        if want != checksum(&body[..headers]) {
            return Err(DecodeError("checksum mismatch"));
        }
        let check = |range| {
            crate::validate::arena_slice(arena, range)
                .map(|_| ())
                .map_err(|_| {
                    DecodeError("byte range outside arena; append bytes before naming them")
                })
        };
        for command in &commands {
            match command {
                Command::WriteBuffer { bytes, .. }
                | Command::WriteTexture(_, _, bytes, _, _)
                | Command::WriteTextureMip(_, _, bytes, _, _, _)
                | Command::CreateShaderModule(_, bytes, _) => check(*bytes)?,
                Command::CreateRenderPipeline(_, desc) => {
                    check(desc.vertex_entry)?;
                    desc.fragment_entry.map_or(Ok(()), check)?;
                }
                Command::CreateComputePipeline(_, desc) => check(desc.entry)?,
                _ => {}
            }
        }
        Ok(Frame {
            commands,
            bytes: arena.to_vec(),
        })
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;

    fn local(frame: &Frame) -> Vec<u8> {
        let mut out = vec![];
        frame.encode_live(&mut out);
        out
    }

    #[test]
    fn an_unverified_count_cannot_multiply_a_large_arena_into_commands() {
        let arena = vec![0; 65_536];
        let reader = Reader(&arena);
        assert!(reader.vector_capacity::<Command>(16_384) <= 1024);
        assert!(reader.vector_capacity::<Reply>(65_536) * size_of::<Reply>() <= arena.len());
    }

    #[test]
    fn a_single_upload_does_not_double_the_arena() {
        let frame = Frame {
            commands: vec![Command::WriteBuffer {
                buffer: Handle::new(0, 1),
                offset: 0,
                bytes: ByteRange {
                    offset: 0,
                    length: 65536,
                },
            }],
            bytes: vec![0; 65536],
        };
        for wire in [local(&frame), encode(&frame)] {
            assert!(
                wire.capacity() < 2 * frame.bytes.len(),
                "{}",
                wire.capacity()
            );
        }
    }

    #[test]
    fn a_short_recorded_arena_keeps_the_vector_length_refusal() {
        let mut wire = encode(&Frame {
            commands: vec![],
            bytes: vec![7],
        });
        wire.truncate(wire.len() - size_of::<u64>() - 1);
        checksum(&wire).put(&mut wire);
        assert_eq!(decode(&wire), Err(DecodeError("length exceeds input")));
    }

    #[test]
    fn seeded_late_checksum_grows_a_large_frame() {
        let frame = Frame {
            commands: vec![Command::EndRenderPass],
            bytes: vec![7; 64 * 1024 + 37],
        };
        let mut live = local(&frame);
        let recorded = encode(&frame);
        for wire in [&live, &recorded] {
            // Reproduce filling the allocation with the arena, then adding the checksum.
            let (body, footer) = wire.split_at(wire.len() - size_of::<u64>());
            let mut late = body.to_vec();
            late.extend_from_slice(footer);
            assert_eq!(&late, wire);
            assert!(wire.capacity() < late.capacity(), "checksum grew the frame");
        }
        assert_eq!(decode(&recorded).unwrap(), frame);
        let allocation = (live.as_ptr(), live.capacity());
        frame.encode_live(&mut live);
        assert_eq!((live.as_ptr(), live.capacity()), allocation);
        assert_eq!(Frame::decode_live(&live).unwrap(), frame);
    }

    fn ranges(command: &mut Command) -> Vec<&mut ByteRange> {
        match command {
            Command::WriteBuffer { bytes, .. }
            | Command::WriteTexture(_, _, bytes, _, _)
            | Command::WriteTextureMip(_, _, bytes, _, _, _)
            | Command::CreateShaderModule(_, bytes, _) => vec![bytes],
            Command::CreateRenderPipeline(_, desc) => {
                let mut ranges = vec![&mut desc.vertex_entry];
                ranges.extend(desc.fragment_entry.as_mut());
                ranges
            }
            Command::CreateComputePipeline(_, desc) => vec![&mut desc.entry],
            _ => vec![],
        }
    }

    #[test]
    fn live_commands_and_arena_equal_every_recorded_case() {
        for mut command in Command::examples() {
            let valid = ranges(&mut command)
                .iter()
                .all(|r| r.offset <= 3 && r.length <= 3 - r.offset);
            let frame = Frame {
                commands: vec![command],
                bytes: vec![0, 1, 255],
            };
            let mut bytes = local(&frame);
            let decoded = Frame::decode_live(&bytes);
            if valid {
                assert_eq!(decoded.unwrap(), frame);
            } else {
                assert!(
                    decoded.is_err(),
                    "recorded corpus has an out-of-arena range"
                );
            }
            assert!(decode(&bytes).is_err(), "a live handoff is not a recording");
            bytes[4..8].copy_from_slice(&FRAME_VERSION.to_le_bytes());
            let end = bytes.len() - 8;
            let sum = checksum(&bytes[..end]);
            bytes[end..].copy_from_slice(&sum.to_le_bytes());
            assert_eq!(bytes, encode(&frame), "only the mark and checksum differ");
        }
    }

    #[test]
    fn live_headers_lengths_tags_and_truncations_are_checked() {
        let frame = Frame {
            commands: vec![Command::EndRenderPass],
            bytes: vec![1; 64],
        };
        let bytes = local(&frame);
        for end in 0..bytes.len() {
            assert!(Frame::decode_live(&bytes[..end]).is_err());
        }
        for at in 0..28 {
            let mut bad = bytes.clone();
            bad[at] ^= 1;
            assert!(Frame::decode_live(&bad).is_err());
        }
        let mut bad = bytes.clone();
        bad[20..28].copy_from_slice(&65u64.to_le_bytes());
        let sum = checksum(&bad[..28]);
        bad[92..].copy_from_slice(&sum.to_le_bytes());
        assert!(
            Frame::decode_live(&bad).is_err(),
            "payload length past input"
        );
        let mut changed = bytes;
        changed[28] ^= 1;
        assert!(
            Frame::decode_live(&changed).is_ok(),
            "live payload is not checksummed"
        );
        assert!(decode(&changed).is_err(), "transport refuses the live mark");
    }

    #[test]
    #[cfg(debug_assertions)]
    fn live_checksum_work_is_commands_and_lengths_only() {
        // One payload-free command: 8-byte identity, count, tag, arena length.
        let bound = 28;
        for size in [8_000, 64_000] {
            let frame = Frame {
                commands: vec![Command::EndRenderPass],
                bytes: vec![7; size],
            };
            let mut out = vec![];
            let checked = encode_into(&frame, &mut out, true, false);
            assert_eq!(checked, bound);
            assert_eq!(out.len(), bound + size + 8);
            let excess = encode_into(&frame, &mut out, true, true);
            assert!(excess > bound, "whole-payload checksum seed is refused");
            println!("payload={size} visited={checked} bound={bound} seeded={excess}");
        }
    }

    #[test]
    fn live_hostile_command_ranges_are_refused() {
        let mut cases = 0;
        for mut command in Command::examples() {
            let count = ranges(&mut command).len();
            for range in ranges(&mut command) {
                *range = ByteRange {
                    offset: 64,
                    length: 0,
                };
            }
            let frame = Frame {
                commands: vec![command],
                bytes: vec![0; 64],
            };
            assert_eq!(Frame::decode_live(&local(&frame)).unwrap(), frame);
            for index in 0..count {
                for (offset, length) in [(0, 65), (65, 0), (64, 1), (u32::MAX, 1), (1, u32::MAX)] {
                    let mut bad = frame.clone();
                    *ranges(&mut bad.commands[0])[index] = ByteRange { offset, length };
                    assert!(
                        Frame::decode_live(&local(&bad)).is_err(),
                        "hostile command range: {:?}",
                        bad.commands
                    );
                    cases += 1;
                }
            }
        }
        assert!(cases > 10);
        println!("hostile command ranges refused={cases}");
    }
}
