use crate::{metal::bake_metal_parsed, reflect::Shader};
use exact_gpu_device::*;
use exact_gpu_manifest::*;
use std::{
    collections::{BTreeMap, btree_map::Entry},
    fs,
    io::{self, Write},
    path::Path,
};

pub struct RewrittenRecording {
    pub frames: Vec<Frame>,
    pub sources: Vec<SourceShaderEntry>,
    pub metal_variants: Vec<BakedMetalVariant>,
}

impl RewrittenRecording {
    /// Writes the native shader table and its sealed libraries. Source stays in the build.
    pub fn write_metal_manifest(&self, path: &Path) -> Result<(), String> {
        let bytes = encode_metal_manifest(&self.metal_variants)?;
        write_manifest(path, |file| file.write_all(&bytes))
            .map_err(|e| format!("write Metal manifest: {e}"))
    }
}

fn write_manifest(
    path: &Path,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> io::Result<()> {
    for suffix in 0.. {
        let temporary =
            path.with_file_name(format!(".metal-manifest-{}-{suffix}", std::process::id()));
        if temporary == path {
            continue;
        }
        let mut file = match fs::File::create_new(&temporary) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let written = write(&mut file).and_then(|()| file.sync_all());
        drop(file);
        let result = written.and_then(|()| fs::rename(&temporary, path));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        return result;
    }
    unreachable!("unbounded temporary file sequence")
}

#[cfg(test)]
#[path = "rewrite_tests.rs"]
mod tests;

pub fn rewrite_frames_source_only(
    frames: &[Frame],
) -> Result<(Vec<Frame>, Vec<SourceShaderEntry>), String> {
    rewrite_frames_inner(frames, None)
}

fn rewrite_frames_inner(
    frames: &[Frame],
    mut parsed: Option<&mut BTreeMap<ShaderKey, Shader>>,
) -> Result<(Vec<Frame>, Vec<SourceShaderEntry>), String> {
    let mut keys = BTreeMap::new();
    let mut sources = Vec::new();
    let mut rewritten = Vec::with_capacity(frames.len());
    for source in frames {
        let mut changed = false;
        let mut commands = source.commands.clone();
        for cmd in &mut commands {
            if let Command::CreateShaderModule(handle, range, requires) = cmd {
                let wgsl =
                    std::str::from_utf8(arena(source, *range)?).map_err(|e| e.to_string())?;
                let key = match keys.entry(wgsl) {
                    Entry::Occupied(entry) => *entry.get(),
                    Entry::Vacant(entry) => {
                        let shader = Shader::parse(wgsl)?;
                        let key = shader.reflection.key;
                        let reflection = if let Some(cache) = &mut parsed {
                            let reflection = shader.reflection.clone();
                            cache.insert(key, shader);
                            reflection
                        } else {
                            shader.reflection
                        };
                        sources.push(SourceShaderEntry {
                            key,
                            wgsl: wgsl.into(),
                            reflection,
                        });
                        *entry.insert(key)
                    }
                };
                *cmd = Command::CreateBakedShaderModule(*handle, key, *requires);
                changed = true;
            }
        }
        let bytes = if changed {
            compact_arena(source, &mut commands)?
        } else {
            source.bytes.clone()
        };
        rewritten.push(Frame { commands, bytes });
    }
    sources.sort_unstable_by_key(|source| source.key);
    if sources.windows(2).any(|pair| pair[0].key == pair[1].key) {
        return Err("distinct shader sources share a key".into());
    }
    Ok((rewritten, sources))
}

/// Copy the union of live arena ranges once. Uploads and entry names may alias
/// each other or the original shader text.
fn compact_arena(source: &Frame, commands: &mut [Command]) -> Result<Vec<u8>, String> {
    let mut ranges = Vec::new();
    for cmd in commands {
        match cmd {
            Command::WriteBuffer { bytes, .. }
            | Command::WriteTexture(_, _, bytes, ..)
            | Command::WriteTextureMip(_, _, bytes, ..) => ranges.push(bytes),
            Command::CreateRenderPipeline(_, desc) => {
                ranges.push(&mut desc.vertex_entry);
                ranges.extend(desc.fragment_entry.iter_mut());
            }
            Command::CreateComputePipeline(_, desc) => ranges.push(&mut desc.entry),
            _ => {}
        }
    }
    ranges.sort_unstable_by_key(|r| r.offset);
    let (mut total, mut scan_end) = (0usize, 0usize);
    for r in &ranges {
        let (start, end) = (
            r.offset as usize,
            r.offset as usize + arena(source, **r)?.len(),
        );
        total += end.saturating_sub(start.max(scan_end));
        scan_end = scan_end.max(end);
    }
    let mut bytes = Vec::with_capacity(total);
    let mut copied_end = 0usize;
    for r in ranges {
        let (start, end) = (r.offset as usize, r.offset as usize + r.length as usize);
        r.offset = (bytes.len() - copied_end.saturating_sub(start))
            .try_into()
            .map_err(|_| "rewritten arena offset overflow")?;
        if end > copied_end {
            bytes.extend_from_slice(&source.bytes[start.max(copied_end)..end]);
            copied_end = end;
        }
    }
    Ok(bytes)
}

fn check_entry(
    reflection: &ShaderReflection,
    stage: Stages,
    name: &[u8],
    vertices: &[VertexLayout],
) -> Result<(), String> {
    let entry = reflection
        .entries
        .iter()
        .find(|e| e.stage == stage && e.name.as_bytes() == name)
        .ok_or_else(|| format!(
            "a recorded pipeline names {stage:?} entry `{}`, which the module lacks; fix: name an entry of the requested stage",
            String::from_utf8_lossy(name)
        ))?;
    if !serves(entry, vertices) {
        return Err(format!(
            "a recorded pipeline names Vertex entry `{}`, which its vertex layouts do not serve; fix: supply each input location once with its reflected numeric kind",
            entry.name
        ));
    }
    Ok(())
}

/// Check both names against the recorded module before grouping pipelines by layout.
pub fn check_render_entries(
    reflection: &ShaderReflection,
    frame: &Frame,
    desc: &PipelineDesc,
) -> Result<(), String> {
    check_entry(
        reflection,
        Stages::Vertex,
        arena(frame, desc.vertex_entry)?,
        &desc.vertices,
    )?;
    if let Some(range) = desc.fragment_entry {
        check_entry(reflection, Stages::Fragment, arena(frame, range)?, &[])?;
    }
    Ok(())
}

/// A compute request shares the empty layout with other entries in its module.
pub fn check_compute_entry(
    reflection: &ShaderReflection,
    frame: &Frame,
    desc: &ComputePipelineDesc,
) -> Result<(), String> {
    check_entry(reflection, Stages::Compute, arena(frame, desc.entry)?, &[])
}

pub fn rewrite_frames(
    frames: &[Frame],
    target: MetalTarget,
    math_mode: MetalMathMode,
) -> Result<RewrittenRecording, String> {
    let mut parsed = BTreeMap::new();
    let (frames, sources) = rewrite_frames_inner(frames, Some(&mut parsed))?;
    let mut handles = BTreeMap::new();
    let mut requests = vec![BTreeMap::new(); sources.len()];
    for frame in &frames {
        for cmd in &frame.commands {
            let module = |handle| {
                let key = handles
                    .get(&handle)
                    .ok_or("pipeline shader missing from recording")?;
                // The source table is in key order, including modules no pipeline uses.
                sources.binary_search_by_key(key, |s| s.key).map_err(
                    |_| "pipeline references a baked shader with no source in this recording",
                )
            };
            let (index, vertices) = match cmd {
                Command::CreateBakedShaderModule(h, key, _) => {
                    handles.insert(*h, *key);
                    continue;
                }
                Command::Destroy(Kind::ShaderModule, h) => {
                    handles.remove(&Handle::new(h.index, h.generation));
                    continue;
                }
                Command::CreateRenderPipeline(_, desc) => {
                    let index = module(desc.shader)?;
                    check_render_entries(&sources[index].reflection, frame, desc)?;
                    (index, desc.vertices.as_slice())
                }
                Command::CreateComputePipeline(_, desc) => {
                    let index = module(desc.shader)?;
                    check_compute_entry(&sources[index].reflection, frame, desc)?;
                    (index, &[][..])
                }
                _ => continue,
            };
            requests[index].insert(vertex_layouts_digest(vertices), vertices);
        }
    }
    let mut metal_variants = Vec::new();
    for (source, mut layouts) in sources.iter().zip(requests) {
        let shader = parsed.remove(&source.key).expect("parsed source");
        // Modules with no pipeline still register their key.
        if layouts.is_empty() {
            layouts.insert(vertex_layouts_digest(&[]), &[]);
        }
        for vertices in layouts.into_values() {
            metal_variants.push(bake_metal_parsed(&shader, vertices, target, math_mode)?);
        }
    }
    Ok(RewrittenRecording {
        frames,
        sources,
        metal_variants,
    })
}
