use super::*;
const CHUNK: usize = 1 << 20;
const RUN: usize = 2 * CHUNK;

/// Completed chunks are budgeted by the last accepted upload shape, not by age.
#[derive(Default)]
pub(super) struct Belt {
    standard: Bucket,
    large: BTreeMap<usize, Bucket>,
}

#[derive(Default)]
struct Bucket {
    free: Vec<Chunk>,
    quota: usize,
}

impl Belt {
    fn bucket(&self, requested: usize) -> Option<&Bucket> {
        if requested == CHUNK {
            Some(&self.standard)
        } else {
            self.large.get(&requested)
        }
    }
    fn bucket_mut(&mut self, requested: usize) -> Option<&mut Bucket> {
        if requested == CHUNK {
            Some(&mut self.standard)
        } else {
            self.large.get_mut(&requested)
        }
    }
    #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
    pub fn largest_request(&self) -> Option<usize> {
        self.large
            .keys()
            .next_back()
            .copied()
            .or_else(|| (self.standard.quota != 0).then_some(CHUNK))
    }

    pub fn submitted(&mut self, transfers: &mut Transfers) {
        if transfers.chunks.is_empty() {
            return;
        }
        self.standard.quota = 0;
        for bucket in self.large.values_mut() {
            bucket.quota = 0;
        }
        let borrowed = std::mem::take(&mut transfers.borrowed_chunk);
        for (size, used) in
            std::iter::once((CHUNK, borrowed)).chain(transfers.borrowed_large.drain(..))
        {
            if used != 0 {
                let bucket = self.bucket_mut(size).expect("borrowed bucket");
                bucket.free.truncate(bucket.free.len() - used);
            }
        }
        for chunk in &transfers.chunks {
            if chunk.requested == CHUNK {
                self.standard.quota += 3;
            } else {
                self.large.entry(chunk.requested).or_default().quota += 3;
            }
        }
        self.standard.free.truncate(self.standard.quota);
        if !self.large.is_empty() {
            self.large.retain(|_, bucket| {
                bucket.free.truncate(bucket.quota);
                bucket.quota != 0
            });
        }
    }
    #[cfg(debug_assertions)]
    pub fn idle_bytes(&self) -> u64 {
        let chunks = self
            .standard
            .free
            .iter()
            .chain(self.large.values().flat_map(|b| &b.free));
        chunks.map(|c| crate::memory::size(&*c.buffer)).sum()
    }
    pub fn recycle(&mut self, chunks: &mut Vec<Chunk>) {
        for chunk in chunks.drain(..) {
            if let Some(bucket) = self.bucket_mut(chunk.requested)
                && bucket.free.len() < bucket.quota
            {
                bucket.free.push(chunk);
            }
        }
    }
}
#[derive(Clone)]
pub(super) struct Chunk {
    buffer: Obj<dyn MTLBuffer>,
    requested: usize,
}
pub(super) struct Readback {
    pub buffer: Obj<dyn MTLBuffer>,
    pub width: u32,
    pub height: u32,
    pub format: Format,
    pub id: ReadbackId,
    pub pitch: usize,
}
impl Readback {
    pub fn finish(&self) -> Result<ReplyBody, String> {
        let (width, height, format) = (self.width, self.height, self.format);
        Ok(ReplyBody::Readback {
            id: self.id,
            width,
            height,
            format,
            bytes: ffi::read(
                &self.buffer,
                (width * format.bytes_per_pixel()) as usize,
                self.pitch,
                height as usize,
            )?,
        })
    }
}
pub(super) enum PendingReadback {
    Texture(Readback),
    Buffer(BufferReadback),
}
impl PendingReadback {
    pub fn finish(&self) -> Result<ReplyBody, String> {
        match self {
            Self::Texture(r) => r.finish(),
            Self::Buffer(b) => b.finish(),
        }
    }
    #[cfg(debug_assertions)]
    pub fn buffer(&self) -> &Obj<dyn MTLBuffer> {
        match self {
            Self::Texture(r) => &r.buffer,
            Self::Buffer(b) => &b.buffer,
        }
    }
}
pub(super) struct BufferReadback {
    pub buffer: Obj<dyn MTLBuffer>,
    pub len: usize,
    pub id: ReadbackId,
}
impl BufferReadback {
    pub fn finish(&self) -> Result<ReplyBody, String> {
        Ok(ReplyBody::BufferReadback {
            id: self.id,
            bytes: ffi::read_bytes(&self.buffer, self.len)?,
        })
    }
}
#[cfg(exact_world_snapshot)]
pub(super) struct PresentSnapshotReadback {
    pub buffer: Obj<dyn MTLBuffer>,
    pub width: u32,
    pub height: u32,
    pub pitch: usize,
    pub sink: std::sync::Arc<surface::SnapshotSink>,
}

#[cfg(exact_world_snapshot)]
impl PresentSnapshotReadback {
    pub fn finish(&self) {
        if let Ok(bytes) = ffi::read(
            &self.buffer,
            (self.width as usize) * 4,
            self.pitch,
            self.height as usize,
        ) {
            self.sink.publish(self.width, self.height, bytes);
        }
    }
}

#[derive(Default)]
pub(super) struct Transfers {
    pub chunks: Vec<Chunk>,
    cursor: usize,
    borrowed_chunk: usize,
    borrowed_large: Vec<(usize, usize)>,
    pub indirect_scratch: Vec<Obj<dyn MTLBuffer>>,
    pub indirect_cursor: usize,
    pub reads: Vec<PendingReadback>,
    #[cfg(exact_world_snapshot)]
    pub present_snapshots: Vec<PresentSnapshotReadback>,
    pub skipped: Vec<SurfaceId>,
    pub acquired: Vec<(SurfaceId, bool)>,
    pub ticket: Option<feedback::Ticket>,
    pub snapshots: Vec<(SurfaceId, Obj<dyn MTLTexture>)>,
    pub timestamps: Option<timestamps::Submission>,
}

struct Blit<'a> {
    enc: Option<ffi::Encoding<'a, dyn MTLBlitCommandEncoder>>,
    scope: &'a ffi::EncoderScope<'a>,
}

impl<'a> Blit<'a> {
    fn new(scope: &'a ffi::EncoderScope<'a>) -> Self {
        Self { enc: None, scope }
    }
    fn end(&mut self) {
        if let Some(b) = self.enc.take() {
            b.end();
        }
    }
    fn get(
        &mut self,
        count: &mut MetalCounters,
    ) -> Result<&ProtocolObject<dyn MTLBlitCommandEncoder>, String> {
        if self.enc.is_none() {
            self.enc = Some(
                self.scope.open(
                    self.scope
                        .cmd
                        .blitCommandEncoder()
                        .ok_or("Metal blit encoder allocation failed")?,
                ),
            );
            count.encoders_opened(1);
        }
        Ok(self.enc.as_deref().unwrap())
    }
    fn define(
        &mut self,
        discarded: &mut Vec<(u32, u32)>,
        zeros: &ProtocolObject<dyn MTLBuffer>,
        count: &mut MetalCounters,
        tex_id: u32,
        t: &TextureData,
        mips: std::ops::Range<u32>,
    ) -> Result<(), String> {
        if discarded.is_empty() {
            return Ok(());
        }
        for level in mips.start..mips.end.min(t.levels) {
            if !discarded_remove(discarded, (tex_id, level)) {
                continue;
            }
            if t.desc.samples != SampleCount::One {
                self.end();
                clear_multisample(self.scope, t, count)?;
            } else {
                clear_texture_mip(self.get(count)?, zeros, t, level);
            }
        }
        Ok(())
    }
}

impl Transfers {
    /// The upload chunks, indirect scratch buffers, and readback buffers this submission holds.
    #[cfg(debug_assertions)]
    pub fn held_bytes(&self) -> u64 {
        let chunks = self.chunks.iter().map(|c| &c.buffer);
        let buffers = chunks
            .chain(self.indirect_scratch.iter())
            .chain(self.reads.iter().map(|r| r.buffer()));
        buffers.map(|b| crate::memory::size(&**b)).sum()
    }
    pub fn reset(&mut self) {
        reset_vec(&mut self.chunks, 8, 4);
        self.cursor = 0;
        self.borrowed_chunk = 0;
        reset_vec(&mut self.borrowed_large, 16, 0);
        reset_vec(&mut self.indirect_scratch, 16, 0);
        self.indirect_cursor = 0;
        reset_vec(&mut self.reads, 16, 0);
        #[cfg(exact_world_snapshot)]
        reset_vec(&mut self.present_snapshots, 16, 0);
        reset_vec(&mut self.skipped, 16, 0);
        reset_vec(&mut self.acquired, 16, 0);
        self.ticket = None;
        reset_vec(&mut self.snapshots, 16, 0);
        self.timestamps = None;
    }
    fn reserve(
        &mut self,
        raw: &ProtocolObject<dyn MTLDevice>,
        belt: &Belt,
        count: &mut MetalCounters,
        len: usize,
        alignment: usize,
    ) -> Result<(usize, usize), String> {
        let requested = CHUNK.max(len);
        let start = self.cursor.next_multiple_of(alignment);
        if let Some(b) = self.chunks.last()
            && start + len <= b.buffer.length()
        {
            self.cursor = start + len;
            return Ok((self.chunks.len() - 1, start));
        }
        let used = if requested == CHUNK {
            &mut self.borrowed_chunk
        } else if let Some(slot) = self
            .borrowed_large
            .iter_mut()
            .find(|(s, _)| *s == requested)
        {
            &mut slot.1
        } else {
            self.borrowed_large.push((requested, 0));
            &mut self.borrowed_large.last_mut().unwrap().1
        };
        let buf = belt.bucket(requested).and_then(|bucket| {
            let at = bucket.free.len().checked_sub(*used + 1)?;
            *used += 1;
            Some(bucket.free[at].clone())
        });
        let buf = match buf {
            Some(buf) => buf,
            None => {
                count.staging_allocations(1);
                Chunk {
                    buffer: shared(raw, requested)?,
                    requested,
                }
            }
        };
        self.cursor = len;
        let idx = self.chunks.len();
        self.chunks.push(buf);
        Ok((idx, 0))
    }
    pub fn encode(
        &mut self,
        device: &mut MetalDevice,
        staged: &Map,
        scope: &ffi::EncoderScope<'_>,
        frame: &Frame,
    ) -> Result<(), String> {
        #[cfg(debug_assertions)]
        let initial_encoders = device.count.encoders_opened;
        let mut last_texture_writes = None;
        let mut blit = Blit::new(scope);
        // Committed with the frame: a frame that fails to encode leaves it.
        let mut discarded = std::mem::take(&mut device.discarded_scratch);
        discarded.clear();
        discarded.extend_from_slice(&device.discarded);
        macro_rules! define_mips {
            ($id:expr, $t:expr, $mips:expr) => {
                blit.define(
                    &mut discarded,
                    &device.zeros,
                    &mut device.count,
                    $id,
                    $t,
                    $mips,
                )?
            };
        }
        let mut first_surface = None;
        let mut extra_surfaces = Vec::new();
        let mut picture = None;
        let mut iter = frame.commands.iter();
        while let Some(c) = iter.next() {
            let r = Resources {
                live: &device.resources,
                staged,
            };
            match c {
                Command::BeginRenderPass(pass) => {
                    if !discarded.is_empty() {
                        let loads = pass
                            .colors
                            .iter()
                            .filter(|a| a.load == ColorLoad::Load)
                            .map(|a| a.view)
                            .chain(
                                pass.depth
                                    .iter()
                                    .filter(|a| matches!(a.load, DepthLoad::Load))
                                    .map(|a| a.view),
                            );
                        for view in loads {
                            let vd = r.view_data(view.index);
                            let t = r.texture(vd.texture);
                            define_mips!(vd.texture, t, vd.base_mip..vd.base_mip.saturating_add(1));
                        }
                        for h in &pass.reads {
                            let t = r.texture(h.index);
                            define_mips!(h.index, t, 0..t.levels);
                        }
                    }
                    blit.end();
                    let commands = iter.as_slice();
                    let end = commands
                        .iter()
                        .position(|c| matches!(c, Command::EndRenderPass))
                        .expect("validated pass");
                    let commands = &commands[..end];
                    let clamped_spec =
                        indirect::prepare_pass(device, self, scope, commands, staged)?;
                    let no_depth =
                        (!is_seeded!(device, NilDepthState)).then_some(&*device.no_depth);
                    let r = Resources {
                        live: &device.resources,
                        staged,
                    };
                    let clamped =
                        clamped_spec.map(|(buf_idx, base_offset, count)| indirect::PassIndirect {
                            buffer: &self.indirect_scratch[buf_idx],
                            base_offset,
                            count,
                        });
                    let sample = self
                        .timestamps
                        .as_mut()
                        .and_then(|sub| sub.attach_pass(pass.pass));
                    render::render(
                        scope,
                        pass,
                        commands,
                        &r,
                        render::PassContext {
                            no_depth,
                            sample,
                            indirect: clamped,
                        },
                        &mut device.count,
                    )?;
                    iter.nth(end);
                    let keep_discarded = is_seeded!(device, KeepDiscarded);
                    let stores = pass.colors.iter().map(|a| (a.view, a.store, a.resolve));
                    let depth = pass.depth.iter().map(|a| (a.view, a.store, None));
                    for (view, store, resolve) in stores.chain(depth) {
                        let vd = r.view_data(view.index);
                        let key = (vd.texture, vd.base_mip);
                        if store == Store::Discard
                            && resolve.is_none()
                            && !vd.transient
                            && !keep_discarded
                        {
                            if !discarded.contains(&key) {
                                discarded.push(key);
                            }
                        } else {
                            discarded_remove(&mut discarded, key);
                        }
                        if let Some(h) = resolve {
                            let rd = r.view_data(h.index);
                            discarded_remove(&mut discarded, (rd.texture, rd.base_mip));
                        }
                    }
                }
                Command::BeginComputePass(pass) => {
                    if !discarded.is_empty() {
                        for view in pass.reads.iter().chain(&pass.writes) {
                            let vd = r.view_data(view.index);
                            let t = r.texture(vd.texture);
                            define_mips!(
                                vd.texture,
                                t,
                                vd.base_mip..vd.base_mip.saturating_add(vd.mip_count)
                            );
                        }
                    }
                    blit.end();
                    let commands = iter.as_slice();
                    let end = commands
                        .iter()
                        .position(|c| matches!(c, Command::EndComputePass))
                        .expect("validated compute pass");
                    let commands = &commands[..end];
                    let sample = self
                        .timestamps
                        .as_mut()
                        .and_then(|sub| sub.attach_pass(pass.pass));
                    compute::compute(scope, commands, &r, sample, &mut device.count)?;
                    iter.nth(end);
                }
                Command::CreateTexture(h, _) | Command::CreateMipTexture(h, _, _) => {
                    let t = r.texture(h.index);
                    if !discarded.is_empty() {
                        discarded.retain(|&(tex, _)| tex != h.index);
                    }
                    if !t.desc.usage.contains(TextureUsage::TRANSIENT) {
                        if t.desc.samples != SampleCount::One {
                            blit.end();
                            clear_multisample(scope, t, &mut device.count)?;
                        } else {
                            let blit = blit.get(&mut device.count)?;
                            for level in 0..t.levels {
                                clear_texture_mip(blit, &device.zeros, t, level);
                            }
                        }
                    }
                }
                Command::WriteBuffer {
                    buffer,
                    offset,
                    bytes,
                } if bytes.length > 0 => {
                    let dst = r.buffer(buffer.index);
                    let data = arena(frame, *bytes)?;
                    for (i, run) in data.chunks(RUN).enumerate() {
                        let (chunk, start) = self.reserve(
                            &device.raw,
                            &device.belt,
                            &mut device.count,
                            run.len(),
                            4,
                        )?;
                        let src = &*self.chunks[chunk].buffer;
                        ffi::write(src, start, run)?;
                        ffi::copy_buffer(
                            blit.get(&mut device.count)?,
                            src,
                            start,
                            dst,
                            *offset as usize + i * RUN,
                            run.len(),
                        );
                    }
                    device.count.upload_bytes_logical(data.len() as u64);
                }
                Command::WriteTexture(h, rect, bytes, source_pitch, layer)
                | Command::WriteTextureMip(h, rect, bytes, source_pitch, layer, _) => {
                    let level = if let Command::WriteTextureMip(_, _, _, _, _, level) = c {
                        *level
                    } else {
                        0
                    };
                    let t = r.texture(h.index);
                    define_mips!(h.index, t, level..level.saturating_add(1));
                    let (_, bh) = t.desc.format.block_size();
                    let row = t.desc.format.row_bytes(rect.width) as usize;
                    let pitch = row.next_multiple_of(256);
                    let src_pitch = *source_pitch as usize;
                    let data = arena(frame, *bytes)?;
                    let block_rows = t.desc.format.block_rows(rect.height) as usize;
                    let rows = (RUN / pitch).max(1);
                    for first in (0..block_rows).step_by(rows) {
                        let count = rows.min(block_rows - first);
                        let (chunk, offset) = self.reserve(
                            &device.raw,
                            &device.belt,
                            &mut device.count,
                            pitch * count,
                            256,
                        )?;
                        let buffer = &*self.chunks[chunk].buffer;
                        ffi::write_rows(
                            buffer,
                            offset,
                            pitch,
                            &data[first * src_pitch..],
                            src_pitch,
                            row,
                            count,
                        )?;
                        let y_off = (first * bh as usize) as u32;
                        let h_px = (rect.height - y_off).min((count * bh as usize) as u32);
                        ffi::TextureCopy {
                            buffer,
                            offset,
                            pitch,
                            texture: &t.raw,
                            rect: Rect {
                                y: rect.y + y_off,
                                height: h_px,
                                ..*rect
                            },
                            layer: *layer,
                            level,
                        }
                        .encode(blit.get(&mut device.count)?, false);
                    }
                    device.count.upload_bytes_logical((row * block_rows) as u64);
                }
                Command::Present {
                    target: PresentTarget::Surface { surface, texture },
                } if device.layers.contains_key(surface) => {
                    picture = Some(*surface);
                    let source = r.texture(texture.index);
                    define_mips!(texture.index, source, 0..1);
                    let at = frame.commands.len() - iter.len();
                    // A picture converted into the layer's format is read by a
                    // kernel, so from the surface's snapshot, which it may read.
                    let layer_cfg = device.layers[surface].config_size();
                    let converts = device.layers[surface].format() != source.desc.format;
                    let scales = source.desc.size.width != layer_cfg.0
                        || source.desc.size.height != layer_cfg.1;
                    let missing = device.layers[surface].drawable_known_missing();
                    let image = if !missing
                        && (converts
                            || scales
                            || last_texture_writes
                                .get_or_insert_with(|| {
                                    device.count.present_scan_commands(iter.len() as u64);
                                    last_writes(iter.as_slice(), at, &r)
                                })
                                .get(&texture.index)
                                .is_some_and(|last| *last >= at))
                    {
                        let any_format = is_seeded!(device, SnapshotAnyFormat);
                        // A snapshot serves a source of its own format, readable
                        // by the conversion where the present converts.
                        let fits = |image: &&Obj<dyn MTLTexture>| {
                            any_format
                                || (image.pixelFormat() == source.raw.pixelFormat()
                                    && image.width() == source.raw.width()
                                    && image.height() == source.raw.height()
                                    && (!(converts || scales)
                                        || image.usage().contains(MTLTextureUsage::ShaderRead)))
                        };
                        let snapshot = match device.layers[surface].snapshot.as_ref().filter(fits) {
                            Some(image) => image.clone(),
                            None => {
                                let mut desc = source.desc.clone();
                                if converts || scales {
                                    desc.usage = desc.usage | TextureUsage::TEXTURE_BINDING;
                                }
                                let image = ffi::texture(&device.raw, &desc, 1)
                                    .ok_or("Metal present snapshot unavailable; fix: reduce surface extent")?;
                                device.count.allocations(1);
                                self.snapshots.push((*surface, image.clone()));
                                image
                            }
                        };
                        ffi::copy_image(blit.get(&mut device.count)?, &source.raw, &snapshot);
                        snapshot
                    } else {
                        source.raw.clone()
                    };
                    push_one(
                        &mut first_surface,
                        &mut extra_surfaces,
                        (*surface, image, missing),
                    );
                }
                Command::Present { .. } => picture = None,
                Command::CopyTexture {
                    source,
                    region,
                    target,
                    x,
                    y,
                } => {
                    // A discarded target is zeroed too: the copy leaves the
                    // rest of it as the reference does.
                    for h in [source, target] {
                        define_mips!(h.index, r.texture(h.index), 0..1);
                    }
                    ffi::copy_region(
                        blit.get(&mut device.count)?,
                        &r.texture(source.index).raw,
                        region,
                        &r.texture(target.index).raw,
                        [*x, *y],
                    )
                }
                Command::ReadTexture { texture, into } => {
                    let t = r.texture(texture.index);
                    define_mips!(texture.index, t, 0..1);
                    self.read_drawable(
                        &device.raw,
                        &mut device.count,
                        &mut blit,
                        &t.raw,
                        t.desc.format,
                        *into,
                    )?;
                }
                Command::ReadBuffer {
                    buffer,
                    offset,
                    size,
                    into,
                } => {
                    let len = *size as usize;
                    device.count.allocations(1);
                    let staging = shared(&device.raw, len)?;
                    ffi::copy_buffer(
                        blit.get(&mut device.count)?,
                        r.buffer(buffer.index),
                        *offset as usize,
                        &staging,
                        0,
                        len,
                    );
                    self.reads.push(PendingReadback::Buffer(BufferReadback {
                        buffer: staging,
                        len,
                        id: *into,
                    }));
                }
                _ => {}
            }
        }
        // Drawable acquisition follows every offscreen encoder, even for interleaved presents.
        blit.end();
        let mut first_drawable = None;
        let mut extra_drawables = Vec::new();
        #[cfg(exact_world_snapshot)]
        let mut offscreen_presents: Vec<SurfaceId> = Vec::new();
        for (id, src, missing) in first_surface.into_iter().chain(extra_surfaces) {
            let surface = device.layers.get_mut(&id).expect("attached surface");
            #[cfg(debug_assertions)]
            device
                .frame_record
                .encoders_before_first_drawable
                .get_or_insert(device.count.encoders_opened - initial_encoders);

            #[cfg(exact_world_snapshot)]
            let offscreen_probe = surface
                .snapshot_sink
                .as_ref()
                .is_some_and(|s| s.is_offscreen_probe());

            #[cfg(exact_world_snapshot)]
            if !missing && offscreen_probe {
                let (cfg_w, cfg_h) = surface.config_size();
                let format = surface.format();
                let need_alloc = surface.offscreen_target.as_ref().is_none_or(|t| {
                    t.width() != cfg_w as usize
                        || t.height() != cfg_h as usize
                        || t.pixelFormat() != pixel_format(format)
                });
                if need_alloc {
                    let desc = TextureDesc {
                        size: Size {
                            width: cfg_w.max(1),
                            height: cfg_h.max(1),
                        },
                        format,
                        usage: TextureUsage::RENDER_ATTACHMENT
                            | TextureUsage::COPY_DST
                            | TextureUsage::COPY_SRC
                            | TextureUsage::STORAGE_BINDING,
                        samples: SampleCount::One,
                        layers: 0,
                    };
                    let tex = ffi::texture(&device.raw, &desc, 1)
                        .ok_or("offscreen snapshot target allocation failed")?;
                    device.count.allocations(1);
                    surface.offscreen_target = Some(tex);
                }
                let dst = surface
                    .offscreen_target
                    .as_ref()
                    .expect("allocated offscreen target")
                    .clone();
                let sink = surface.snapshot_sink.clone();
                present_image(
                    &device.raw,
                    &mut device.scaler,
                    device.conversion.as_deref(),
                    &mut device.count,
                    &mut blit,
                    &src,
                    &dst,
                    false,
                )?;
                if let Some(sink) = sink {
                    self.capture_present_snapshot(
                        &device.raw,
                        &mut device.count,
                        &mut blit,
                        &dst,
                        sink,
                    )?;
                }
                self.acquired.push((id, true));
                offscreen_presents.push(id);
                continue;
            }

            if !missing
                && let Some((drawable, dst)) = surface.acquire()?
                && std::ptr::eq(
                    &*ffi::texture_device(&dst)
                        .ok_or("Metal drawable texture device unavailable")?,
                    &*device.raw,
                )
            {
                let (read, format) = (surface.read, surface.format());
                #[cfg(exact_world_snapshot)]
                let snap_sink = surface
                    .snapshot_sink
                    .as_ref()
                    .filter(|s| s.is_enabled())
                    .cloned();
                let read_first = read.filter(|_| is_seeded!(device, ReadsBeforePicture));
                if let Some(into) = read_first {
                    self.read_drawable(
                        &device.raw,
                        &mut device.count,
                        &mut blit,
                        &dst,
                        format,
                        into,
                    )?;
                }
                present_image(
                    &device.raw,
                    &mut device.scaler,
                    device.conversion.as_deref(),
                    &mut device.count,
                    &mut blit,
                    &src,
                    &dst,
                    is_seeded!(device, SkipsConversion),
                )?;
                if let Some(into) = read.filter(|_| read_first.is_none()) {
                    self.read_drawable(
                        &device.raw,
                        &mut device.count,
                        &mut blit,
                        &dst,
                        format,
                        into,
                    )?;
                }
                #[cfg(exact_world_snapshot)]
                if let Some(sink) = snap_sink {
                    self.capture_present_snapshot(
                        &device.raw,
                        &mut device.count,
                        &mut blit,
                        &dst,
                        sink,
                    )?;
                }
                self.acquired.push((id, true));
                push_one(&mut first_drawable, &mut extra_drawables, (id, drawable));
            } else {
                self.acquired.push((id, false));
                self.skipped.push(id);
            }
        }
        blit.end();
        for (id, drawable) in first_drawable.into_iter().chain(extra_drawables) {
            let ticket = if picture == Some(id) {
                Some(self.ticket.insert(device.feedback.ticket()).callback())
            } else {
                None
            };
            device.layers[&id].present(scope.cmd, &drawable, device.submitting, ticket);
            device.count.presents(1);
        }
        #[cfg(exact_world_snapshot)]
        for id in offscreen_presents {
            if picture == Some(id) {
                let cb = self.ticket.insert(device.feedback.ticket()).callback();
                ffi::on_completed(scope.cmd, move |ok| {
                    if ok {
                        cb(Some(objc2_quartz_core::CACurrentMediaTime()));
                    } else {
                        cb(Some(0.0));
                    }
                });
            }
            device.count.presents(1);
        }
        std::mem::swap(&mut device.discarded, &mut discarded);
        reset_vec(&mut discarded, 32, 32);
        device.discarded_scratch = discarded;
        Ok(())
    }
}
impl Transfers {
    /// Reads a drawable back as it stands at this point of the frame.
    fn read_drawable(
        &mut self,
        raw: &ProtocolObject<dyn MTLDevice>,
        count: &mut MetalCounters,
        blit: &mut Blit<'_>,
        dst: &ProtocolObject<dyn MTLTexture>,
        format: Format,
        into: ReadbackId,
    ) -> Result<(), String> {
        let (width, height) = (dst.width() as u32, dst.height() as u32);
        let (buffer, pitch) = stage_texture_read(
            raw,
            count,
            blit,
            dst,
            (width, height),
            format.bytes_per_pixel() as usize,
        )?;
        self.reads.push(PendingReadback::Texture(Readback {
            buffer,
            width,
            height,
            format,
            id: into,
            pitch,
        }));
        Ok(())
    }

    #[cfg(exact_world_snapshot)]
    fn capture_present_snapshot(
        &mut self,
        raw: &ProtocolObject<dyn MTLDevice>,
        count: &mut MetalCounters,
        blit: &mut Blit<'_>,
        dst: &ProtocolObject<dyn MTLTexture>,
        sink: std::sync::Arc<surface::SnapshotSink>,
    ) -> Result<(), String> {
        let (width, height) = (dst.width() as u32, dst.height() as u32);
        if width == 0 || height == 0 {
            return Ok(());
        }
        let (buffer, pitch) = stage_texture_read(raw, count, blit, dst, (width, height), 4)?;
        self.present_snapshots.push(PresentSnapshotReadback {
            buffer,
            width,
            height,
            pitch,
            sink,
        });
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn present_image(
    raw: &ProtocolObject<dyn MTLDevice>,
    scaler: &mut Option<Retained<objc2_metal_performance_shaders::MPSImageBilinearScale>>,
    conversion: Option<&objc2_metal_performance_shaders::MPSImageConversion>,
    count: &mut MetalCounters,
    blit: &mut Blit<'_>,
    src: &ProtocolObject<dyn MTLTexture>,
    dst: &ProtocolObject<dyn MTLTexture>,
    skip_conversion: bool,
) -> Result<(), String> {
    let same_size = src.width() == dst.width() && src.height() == dst.height();
    if same_size && src.pixelFormat() == dst.pixelFormat() {
        ffi::copy_image(blit.get(count)?, src, dst);
    } else if !same_size {
        blit.end();
        if scaler.is_none() {
            *scaler = ffi::native("make the present scaler", || ffi::bilinear_scale(raw))?;
        }
        let s = scaler
            .as_deref()
            .ok_or("no present scaler; fix: present at drawable extent")?;
        ffi::scale_image(s, blit.scope.cmd, src, dst);
        count.encoders_opened(1);
    } else if !skip_conversion {
        blit.end();
        let conv = conversion.ok_or("no present conversion; fix: attach the layer as a window")?;
        ffi::convert_image(conv, blit.scope.cmd, src, dst);
        count.encoders_opened(1);
    }
    Ok(())
}

fn stage_texture_read(
    raw: &ProtocolObject<dyn MTLDevice>,
    count: &mut MetalCounters,
    blit: &mut Blit<'_>,
    texture: &ProtocolObject<dyn MTLTexture>,
    (width, height): (u32, u32),
    bpp: usize,
) -> Result<(Obj<dyn MTLBuffer>, usize), String> {
    let pitch = (width as usize * bpp).next_multiple_of(256);
    count.allocations(1);
    let buffer = shared(raw, pitch * height as usize)?;
    ffi::TextureCopy {
        buffer: &buffer,
        offset: 0,
        pitch,
        texture,
        rect: Rect {
            x: 0,
            y: 0,
            width,
            height,
        },
        layer: 0,
        level: 0,
    }
    .encode(blit.get(count)?, true);
    Ok((buffer, pitch))
}
type TextureWrites = BTreeMap<u32, usize>;

fn last_writes(commands: &[Command], start: usize, r: &Resources<'_>) -> TextureWrites {
    let mut last = TextureWrites::new();
    for (i, command) in commands.iter().enumerate() {
        let mut written = |texture: u32| {
            last.insert(texture, start + i);
        };
        match command {
            Command::WriteTexture(texture, ..)
            | Command::WriteTextureMip(texture, _, _, _, _, 0)
            | Command::CopyTexture {
                target: texture, ..
            } => {
                written(texture.index);
            }
            Command::BeginRenderPass(pass) => {
                for color in &pass.colors {
                    let vd = r.view_data(color.view.index);
                    if vd.base_mip == 0 {
                        written(vd.texture);
                    }
                    if let Some(resolve) = color.resolve {
                        let rd = r.view_data(resolve.index);
                        if rd.base_mip == 0 {
                            written(rd.texture);
                        }
                    }
                }
            }
            Command::BeginComputePass(pass) => {
                for view in &pass.writes {
                    let vd = r.view_data(view.index);
                    if vd.base_mip == 0 {
                        written(vd.texture);
                    }
                }
            }
            _ => {}
        }
    }
    last
}

pub(super) fn shared(
    device: &ProtocolObject<dyn MTLDevice>,
    bytes: usize,
) -> Result<Obj<dyn MTLBuffer>, String> {
    if bytes > device.maxBufferLength() {
        return Err("staging range exceeds Metal buffer limit".into());
    }
    device
        .newBufferWithLength_options(bytes, MTLResourceOptions::StorageModeShared)
        .ok_or_else(|| "Metal staging allocation failed".into())
}
fn push_one<T>(first: &mut Option<T>, extra: &mut Vec<T>, item: T) {
    if first.is_none() {
        *first = Some(item);
    } else {
        extra.push(item);
    }
}

fn reset_vec<T>(v: &mut Vec<T>, max_cap: usize, shrink_to: usize) {
    v.clear();
    if v.capacity() > max_cap {
        v.shrink_to(shrink_to);
    }
}

fn discarded_remove(discarded: &mut Vec<(u32, u32)>, key: (u32, u32)) -> bool {
    if let Some(pos) = discarded.iter().position(|k| *k == key) {
        discarded.swap_remove(pos);
        true
    } else {
        false
    }
}
fn clear_texture_mip(
    blit: &ProtocolObject<dyn MTLBlitCommandEncoder>,
    zeros: &ProtocolObject<dyn MTLBuffer>,
    t: &TextureData,
    level: u32,
) {
    let (_, bh) = t.desc.format.block_size();
    let width = (t.desc.size.width >> level).max(1);
    let height = (t.desc.size.height >> level).max(1);
    let pitch = (t.desc.format.row_bytes(width) as usize).next_multiple_of(256);
    let block_rows = t.desc.format.block_rows(height) as usize;
    let rows = (zeros.length() / pitch).max(1);
    for layer in 0..t.desc.layers.max(1) {
        for first in (0..block_rows).step_by(rows) {
            let count = rows.min(block_rows - first);
            let y = (first * bh as usize) as u32;
            let rect = Rect {
                x: 0,
                y,
                width,
                height: (height - y).min((count * bh as usize) as u32),
            };
            ffi::TextureCopy {
                buffer: zeros,
                offset: 0,
                pitch,
                texture: &t.raw,
                rect,
                layer,
                level,
            }
            .encode(blit, false);
        }
    }
}
fn clear_multisample(
    scope: &ffi::EncoderScope<'_>,
    t: &TextureData,
    count: &mut MetalCounters,
) -> Result<(), String> {
    let pass = ffi::pass_descriptor()?;
    if t.desc.format == Format::Depth32Float {
        let a = ffi::pass_depth(&pass)?;
        a.setTexture(Some(&t.raw));
        a.setLoadAction(MTLLoadAction::Clear);
        a.setClearDepth(0.);
        a.setStoreAction(MTLStoreAction::Store);
    } else {
        let a = ffi::pass_color(&pass, 0)?;
        a.setTexture(Some(&t.raw));
        a.setLoadAction(MTLLoadAction::Clear);
        a.setClearColor(MTLClearColor {
            red: 0.,
            green: 0.,
            blue: 0.,
            alpha: 0.,
        });
        a.setStoreAction(MTLStoreAction::Store);
    }
    scope
        .open(
            scope
                .cmd
                .renderCommandEncoderWithDescriptor(&pass)
                .ok_or("Metal clear encoder allocation failed")?,
        )
        .end();
    count.encoders_opened(1);
    Ok(())
}
