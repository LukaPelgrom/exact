use super::{Changed, Live, SmallHandleSet, Validation, Validator, arena, require, text};
use crate::*;
use std::collections::BTreeSet;
use std::sync::Arc;

pub(super) fn rect_fits(x: u32, y: u32, w: u32, h: u32, size: Size) -> bool {
    x.checked_add(w).is_some_and(|e| e <= size.width)
        && y.checked_add(h).is_some_and(|e| e <= size.height)
}

impl<'a> Validator<'a> {
    pub(super) fn create_texture<V: Validation>(
        &mut self,
        h: &Handle<Texture>,
        d: &TextureDesc,
        levels: u32,
    ) -> Result<(), String> {
        require(
            d.size.width > 0 && d.size.height > 0 && d.usage.0 != 0 && d.usage.0 & !63 == 0,
            "invalid texture descriptor; fix: supply size and supported usages",
        )?;
        crate::validate_compute::validate_storage_texture_desc(d)?;
        #[cfg(not(target_arch = "wasm32"))]
        self.samples::<V>(d.samples)?;
        if let Some(cap) = d.format.required_capability() {
            let (bw, bh) = d.format.block_size();
            require(
                self.table.capabilities.has(cap),
                "ungranted compressed texture capability; fix: request the texture compression capability",
            )?;
            require(
                d.samples == SampleCount::One
                    && !d.usage.contains(TextureUsage::RENDER_ATTACHMENT)
                    && !d.usage.contains(TextureUsage::STORAGE_BINDING)
                    && !d.usage.contains(TextureUsage::TRANSIENT)
                    && d.size.width.is_multiple_of(bw)
                    && d.size.height.is_multiple_of(bh),
                "compressed texture descriptor; fix: use block-aligned single-sample sampled dimensions",
            )?;
        }
        if d.layers > 0 {
            require(
                d.samples == SampleCount::One
                    && d.format != Format::Depth32Float
                    && !d.usage.contains(TextureUsage::RENDER_ATTACHMENT)
                    && !d.usage.contains(TextureUsage::TRANSIENT),
                "array texture; fix: make an array a sampled single-sample colour texture",
            )?;
        }
        if d.usage.contains(TextureUsage::TRANSIENT) {
            require(
                self.table
                    .capabilities
                    .contains(Capabilities::TRANSIENT_ATTACHMENTS),
                "ungranted TransientAttachments; fix: request the capability",
            )?;
        }
        require(
            levels > 0
                && levels <= u32::BITS - d.size.width.max(d.size.height).leading_zeros()
                && (levels == 1 || d.samples == SampleCount::One),
            "texture mip count; fix: supply one level through the full single-sample mip chain",
        )?;
        self.table
            .add(Kind::Texture, h, Live::Texture(d.clone(), levels))
    }

    pub(super) fn create_bind_group(
        &mut self,
        h: &Handle<BindGroup>,
        layout: &Handle<BindGroupLayout>,
        entries: &[Binding],
    ) -> Result<(), String> {
        let expected = &self.table.binding_layout(layout)?.kinds;
        require(
            expected.len() == entries.len(),
            "binding count; fix: supply each declared binding",
        )?;
        let mut seen_mask = 0u64;
        let mut seen_extra = BTreeSet::new();
        for e in entries {
            let fresh = if e.binding < 64 {
                let bit = 1u64 << e.binding;
                let was = seen_mask & bit != 0;
                seen_mask |= bit;
                !was
            } else {
                seen_extra.insert(e.binding)
            };
            require(fresh, "duplicate binding; fix: supply each binding once")?;
            let kind = expected
                .get(&e.binding)
                .ok_or("unknown binding; fix: match the layout")?;
            match (&e.resource, kind) {
                (
                    BindingResource::Buffer(b, o, s),
                    BindingKind::Uniform | BindingKind::StorageRead,
                ) => {
                    require(*s > 0, "empty binding; fix: supply a positive buffer size")?;
                    let usage = if *kind == BindingKind::Uniform {
                        BufferUsage::UNIFORM
                    } else {
                        BufferUsage::STORAGE
                    };
                    self.table.buffer(b, usage, *o, *s)?;
                }
                (
                    BindingResource::Texture(v),
                    BindingKind::Texture | BindingKind::DepthTexture | BindingKind::TextureArray,
                ) => {
                    let (.., d) = self.table.view_info(v)?;
                    require(
                        d.usage.contains(TextureUsage::TEXTURE_BINDING),
                        "texture binding usage; fix: declare TEXTURE_BINDING",
                    )?;
                    self.table.layer(
                        (d.layers > 0) == (*kind == BindingKind::TextureArray),
                        "texture dimension; fix: bind an array view where the layout declares TextureArray and a plain view elsewhere",
                    )?;
                }
                (
                    BindingResource::Sampler(s),
                    BindingKind::Sampler | BindingKind::ComparisonSampler,
                ) => {
                    self.table.get(Kind::Sampler, s)?;
                }
                _ => crate::validate_compute::validate_compute_binding(
                    &self.table,
                    &e.resource,
                    *kind,
                )?,
            }
        }
        self.table
            .add(Kind::BindGroup, h, Live::Group(*layout, Box::from(entries)))
    }

    pub(super) fn create_render_pipeline<V: Validation>(
        &mut self,
        h: &Handle<RenderPipeline>,
        d: &PipelineDesc,
    ) -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        self.samples::<V>(d.samples)?;
        self.table.get(Kind::PipelineLayout, &d.layout)?;
        self.table.get(Kind::ShaderModule, &d.shader)?;
        text(self.frame, d.vertex_entry)?;
        if let Some(entry) = d.fragment_entry {
            text(self.frame, entry)?;
        }
        require(
            d.fragment_entry.is_some() || (d.targets.is_empty() && d.depth.is_some()),
            "fragment stage absent; fix: supply a fragment entry or a depth-only pipeline",
        )?;
        require(
            d.strip_index.is_none()
                || matches!(d.topology, Topology::LineStrip | Topology::TriangleStrip),
            "strip index on list topology; fix: omit strip_index or use a strip topology",
        )?;
        require(
            d.targets.iter().all(|t| {
                t.format != Format::Depth32Float
                    && !t.format.is_compressed()
                    && t.write_mask & !15 == 0
            }),
            "invalid color format or mask; fix: use a listed color format",
        )?;
        if let Some(depth) = &d.depth {
            require(
                depth.bias_slope.value().is_finite(),
                "nonfinite depth bias; fix: supply a finite slope bias",
            )?;
            require(
                depth.format == Format::Depth32Float && depth.stencil == StencilState::default(),
                "invalid depth/stencil format; fix: use Depth32Float with stencil disabled",
            )?;
        }
        let desc = Live::Pipeline(Arc::new(d.clone()));
        self.table.add(Kind::RenderPipeline, h, desc)
    }

    pub(super) fn write_texture(
        &self,
        h: &Handle<Texture>,
        region: &Rect,
        bytes: ByteRange,
        pitch: u32,
        layer: u32,
        mip: u32,
    ) -> Result<(), String> {
        let data = arena(self.frame, bytes)?;
        let (d, levels) = self.table.texture_levels(h)?;
        require(
            mip < levels,
            "texture mip level; fix: write an allocated level",
        )?;
        self.table.layer(
            layer < d.layers.max(1),
            "texture write layer; fix: write a layer below the texture's count",
        )?;
        require(
            d.usage.contains(TextureUsage::COPY_DST)
                && d.samples == SampleCount::One
                && d.format != Format::Depth32Float,
            "texture write usage; fix: use a single sample color COPY_DST texture",
        )?;
        let m = d.size.mip(mip);
        require(
            region.width > 0
                && region.height > 0
                && rect_fits(region.x, region.y, region.width, region.height, m),
            "texture write bounds; fix: keep region inside texture",
        )?;
        let (bw, bh) = d.format.block_size();
        if bw > 1 {
            require(
                region.x.is_multiple_of(bw)
                    && region.y.is_multiple_of(bh)
                    && (region.width.is_multiple_of(bw) || region.x + region.width == m.width)
                    && (region.height.is_multiple_of(bh) || region.y + region.height == m.height),
                "compressed texture write alignment; fix: align region origin and interior extent to block size",
            )?;
        }
        let row = d.format.row_bytes(region.width);
        let rows = u64::from(d.format.block_rows(region.height));
        require(
            pitch as u64 >= row && data.len() as u64 >= (pitch as u64) * (rows - 1) + row,
            "texture byte layout; fix: supply complete rows",
        )
    }

    pub(super) fn begin_render_pass<V: Validation>(
        &mut self,
        p: &'a PassDesc,
    ) -> Result<(), String> {
        let mut writes = SmallHandleSet::default();
        let mut extent = None;
        for (v, depth) in p
            .colors
            .iter()
            .map(|a| (&a.view, false))
            .chain(p.depth.iter().map(|a| (&a.view, true)))
        {
            let (h, base_mip, mip_count, explicit_mip, d) = self.table.view_info(v)?;
            require(
                writes.insert(h.index),
                "duplicate attachment; fix: attach a texture once",
            )?;
            require(
                !explicit_mip || mip_count == 1,
                "attachment mip count; fix: attach a single-mip view in a render pass",
            )?;
            require(
                d.usage.contains(TextureUsage::RENDER_ATTACHMENT)
                    && (d.format == Format::Depth32Float) == depth,
                "attachment format or usage; fix: use the declared color/depth attachment format",
            )?;
            let shape = (d.size.mip(base_mip), d.samples);
            if let Some(e) = extent {
                require(
                    e == shape,
                    "attachment sizes; fix: match dimensions and samples",
                )?;
            }
            extent = Some(shape);
        }
        for a in &p.colors {
            if let Some(resolve) = a.resolve {
                let (target, to_mip, to_count, to_explicit, to) = self.table.view_info(&resolve)?;
                let (_, from_mip, _, _, from) = self.table.view_info(&a.view)?;
                require(
                    !to_explicit || to_count == 1,
                    "resolve mip count; fix: resolve into a single-mip view",
                )?;
                #[cfg(not(target_arch = "wasm32"))]
                let two = V::NATIVE
                    && self
                        .table
                        .capabilities
                        .contains(Capabilities::SAMPLE_COUNT_TWO);
                #[cfg(target_arch = "wasm32")]
                let two = false;
                let multisampled = from.samples == SampleCount::Four;
                #[cfg(not(target_arch = "wasm32"))]
                let multisampled = multisampled || (two && from.samples == SampleCount::Two);
                require(
                    multisampled
                        && to.samples == SampleCount::One
                        && from.size.mip(from_mip) == to.size.mip(to_mip)
                        && from.format == to.format
                        && to.usage.contains(TextureUsage::RENDER_ATTACHMENT),
                    if two {
                        "resolve format, size or samples; fix: resolve two or four samples into a matching single-sample attachment"
                    } else {
                        "resolve format, size or samples; fix: resolve four samples into a matching single-sample attachment"
                    },
                )?;
                require(
                    writes.insert(target.index),
                    "duplicate resolve attachment; fix: resolve to a distinct texture",
                )?;
            }
        }
        self.pass_reads.clear();
        for h in &p.reads {
            let d = self.table.texture(h)?;
            require(
                d.usage.contains(TextureUsage::TEXTURE_BINDING),
                "sampled texture usage; fix: declare TEXTURE_BINDING",
            )?;
            require(
                !writes.contains(&h.index),
                "pass samples what it writes; fix: use separate input and attachment textures",
            )?;
            self.pass_reads.insert(*h);
        }
        require(
            p.colors.iter().all(|a| match a.load {
                ColorLoad::Clear(values) => values.iter().all(|value| value.value().is_finite()),
                ColorLoad::Load => true,
            }),
            "nonfinite clear; fix: supply finite colors",
        )?;
        if let Some(d) = &p.depth
            && let DepthLoad::Clear(v) = d.load
        {
            require(
                (0.0..=1.0).contains(&v.value()),
                "invalid depth clear; fix: clear reversed depth to zero",
            )?;
        }
        self.pass = Some(p);
        self.pass_extent = extent.map(|(size, _)| size);
        self.constant = false;
        self.pipeline = None;
        self.clear_pass_bindings();
        self.indexed = None;
        self.forget(Changed::Pass);
        Ok(())
    }

    pub(super) fn copy_texture(
        &self,
        source: &Handle<Texture>,
        r: &Rect,
        target: &Handle<Texture>,
        x: u32,
        y: u32,
    ) -> Result<(), String> {
        let (s, t) = (self.table.texture(source)?, self.table.texture(target)?);
        let plain = |d: &TextureDesc, usage| {
            d.usage.contains(usage)
                && !d.usage.contains(TextureUsage::TRANSIENT)
                && d.samples == SampleCount::One
                && d.layers == 0
        };
        require(
            plain(s, TextureUsage::COPY_SRC) && plain(t, TextureUsage::COPY_DST),
            "copy usage; fix: copy from a COPY_SRC to a COPY_DST single sample texture, neither an array nor transient",
        )?;
        require(
            s.format == t.format && source.index != target.index,
            "copy textures; fix: copy between two textures of one format",
        )?;
        require(
            r.width > 0
                && r.height > 0
                && rect_fits(r.x, r.y, r.width, r.height, s.size)
                && rect_fits(x, y, r.width, r.height, t.size),
            "copy region; fix: copy a nonempty region inside both textures",
        )?;
        // WebGPU copies a depth texture only whole.
        let whole = |x: u32, y: u32, size: &Size| {
            x == 0 && y == 0 && r.width == size.width && r.height == size.height
        };
        require(
            s.format != Format::Depth32Float || (whole(r.x, r.y, &s.size) && whole(x, y, &t.size)),
            "depth copy region; fix: copy the whole of a depth texture",
        )?;
        let (bw, bh) = s.format.block_size();
        if bw > 1 {
            require(
                [r.x, x, r.width].into_iter().all(|v| v.is_multiple_of(bw))
                    && [r.y, y, r.height].into_iter().all(|v| v.is_multiple_of(bh)),
                "compressed copy alignment; fix: align copy origins and extent to block size",
            )?;
        }
        Ok(())
    }

    pub(super) fn present(&self, target: &PresentTarget) -> Result<(), String> {
        let h = match target {
            PresentTarget::Surface { texture: h, .. } | PresentTarget::SharedTexture(h) => h,
            PresentTarget::CompletedImage(i) => &i.texture,
        };
        let d = self.table.texture(h)?;
        require(
            !matches!(
                d.format,
                Format::Depth32Float | Format::R32Uint | Format::R32Float | Format::Rg16Float
            ) && !d.format.is_compressed()
                && d.samples == SampleCount::One
                && d.layers == 0,
            "present format; fix: present a single sample uncompressed color texture that is no array",
        )?;
        match target {
            PresentTarget::Surface { surface, .. } => {
                if !self.table.surfaces.contains(surface) {
                    return Err(format!(
                        "surface {} is not attached; fix: attach surface {} before presenting",
                        surface.0, surface.0
                    ));
                }
                require(
                    d.usage.contains(TextureUsage::RENDER_ATTACHMENT),
                    "surface usage; fix: declare RENDER_ATTACHMENT",
                )
            }
            PresentTarget::SharedTexture(_) => require(
                d.usage.contains(TextureUsage::TEXTURE_BINDING),
                "shared texture usage; fix: declare TEXTURE_BINDING",
            ),
            PresentTarget::CompletedImage(i) => require(
                self.table.adapter.as_ref() == Some(&i.adapter)
                    && i.generation == self.table.generation
                    && i.format == d.format
                    && i.size == d.size
                    && i.producer_completion > 0
                    && i.consumer_release >= i.producer_completion,
                "completed image contract; fix: match adapter/generation/format/size and ordered completion/release tokens",
            ),
        }
    }
}
