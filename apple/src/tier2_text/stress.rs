use super::{session_state, Tier2Session};
use alloc::{boxed::Box, rc::Rc, string::String, vec::Vec};
use core::{ffi::c_void, ptr, task::Poll};
use exact_layout::{Budget, Direction, FontStyle, LayoutUnit, Rounding, TextStyle};
use exact_text::{
    items::Items,
    lines::{Line, LineOffer, Prepared, PreparedCore, Settings},
};
use exact_text_coretext::{ffi::CtTypesetter, CoreTextShaper, CoreTextTypesetter};
use exact_text_typeset::{rest, EngineTypesetter, ParagraphLines, Typesetter};
use std::time::Instant;

/// Realistic multilingual corpus covering 9 scripts & prose lengths.
/// Shared between the interactive Stress Lab and the head-to-head A13 benchmark.
const SAMPLES: &[(Direction, &str)] = &[
(Direction::Ltr, "Exact shapes every paragraph once through Core Text and reflows across widths in pure Rust with deterministic CSS line breaking and zero per-frame Core Text calls."),
(Direction::Ltr, "When you drag the width slider or sweep at 60 to 120 Hz, layout walks every paragraph's compact PreparedCore prefix table while only visible viewport paragraphs materialize glyph runs."),
(Direction::Ltr, "日本語の段落も禁則処理と約物の詰めを含めて、幅が変わるたびに再シェイプせず高速に折り返されます。長い文書でもスムーズに再配置できます。"),
(Direction::Ltr, "中文排版在改变容器宽度时无需重新塑形，只需在缓存的字形与断点表上执行线性折行，在移动设备上也能保持流畅帧率。"),
(Direction::Ltr, "한국어 문단도 음절 경계와 단어 간격을 유지하면서 다양한 화면 너비에 맞춰 즉시 재배치됩니다. 긴 문서에서도 일정한 성능을 유지합니다."),
(Direction::Rtl, "يدعم المحرك تشكيل النصوص العربية من اليمين إلى اليسار مع الحركات والروابط بدقة كاملة عند تغيير العرض دون إعادة التشكيل."),
(Direction::Rtl, "טקסט בעברית מוצג מימין לשמאל עם סידור דו-כיווני מדויק גם כאשר משלבים מספרים ומילים באנגלית 2026 בכל רוחב עמודה."),
(Direction::Ltr, "देवनागरी लिपि में संयुक्त अक्षर और मात्राएँ सही स्थान पर बैठती हैं और चौड़ाई बदलने पर तुरंत पुनः व्यवस्थित होती हैं।"),
(Direction::Ltr, "ภาษาไทยไม่มีช่องว่างระหว่างคำแต่ระบบแบ่งคำตามพจนานุกรมและจัดบรรทัดได้อย่างถูกต้องในทุกความกว้างของหน้าจอ"),
(Direction::Ltr, "Mixed bidirectional prose: Hello مرحبا שלום 世界 12365 — Emoji 🚀🎨📱 measured at 15pt across live widths without re-shaping."),
(Direction::Ltr, "Incremental text layout separates width-independent shaping from width-dependent line breaking. Each paragraph keeps a compact immutable core instead of retaining full platform framesetters."),
(Direction::Ltr, "Performance under real scrolling documents depends on measuring thousands of offscreen paragraphs quickly while painting only the ten or twelve paragraphs currently intersecting the screen."),
];

const STRESS_FONT_SIZE: f32 = 15.0;
const STRESS_PARAGRAPH_GAP: f32 = 10.0;

pub(super) struct StressParagraph {
    prepared: Prepared,
    direction: Direction,
    y: f32,
    height: f32,
    lines: u32,
}

pub(super) type StressCorpus = Vec<StressParagraph>;

unsafe fn write_session_output(raw: *mut c_void, text: String, out_len: *mut usize) -> *const u8 {
    let bytes = (*raw.cast::<Tier2Session>()).output(text);
    *out_len = bytes.len();
    bytes.as_ptr()
}

impl StressParagraph {
    fn materialize(&mut self, width: f64, shaper: &mut CoreTextShaper, lines: &mut Vec<Line>) {
        self.prepared.settings = bench_settings(width, self.direction);
        let mut job = self.prepared.job();
        lines.clear();
        while let Poll::Ready(Some(line)) =
            job.next(&self.prepared, shaper, None, &mut Budget::new(u32::MAX))
        {
            lines.push(line);
        }
    }
}

fn samples() -> Vec<(Items, Direction)> {
    SAMPLES
        .iter()
        .map(|&(dir, text)| (Items::plain(text), dir))
        .collect()
}

fn styles(size: f32) -> [TextStyle; 1] {
    [TextStyle {
        font: FontStyle {
            size,
            ..Default::default()
        },
        ..Default::default()
    }]
}

/// Run an on-device multilingual shaping + reflow benchmark comparing `exact-text` +
/// `CoreTextShaper` against Apple `CoreTextTypesetter` across 8 widths, returning a JSON
/// summary stored in the session's output buffer (`P12`).
///
/// # Safety
/// `raw` is a live exclusive session handle and `out_len` is writable.
#[no_mangle]
pub unsafe extern "C" fn exact_session_tier2_benchmark(
    raw: *mut c_void,
    out_len: *mut usize,
) -> *const u8 {
    if raw.is_null() || out_len.is_null() {
        return ptr::null();
    }
    let json = run_device_benchmark(90);
    write_session_output(raw, json, out_len)
}

/// Thread-safe, zero-global-state benchmark entry point that writes JSON into a caller-owned
/// buffer so UI threads can invoke it from a background queue without blocking rendering (`P12`).
///
/// # Safety
/// `buf` must be writable for `cap` bytes (or null if `cap == 0`).
#[no_mangle]
pub unsafe extern "C" fn exact_tier2_benchmark_into(count: u32, buf: *mut u8, cap: usize) -> usize {
    let clamped = (count as usize).clamp(12, 2000);
    let json = run_device_benchmark(clamped);
    let bytes = json.as_bytes();
    if !buf.is_null() && cap > 0 {
        let n = bytes.len().min(cap);
        ptr::copy_nonoverlapping(bytes.as_ptr(), buf, n);
        return n;
    }
    bytes.len()
}

/// Prepare `count` independent multilingual `Prepared` paragraphs on this session's
/// `CoreTextShaper` for live 60/120 Hz stress reflow.
///
/// # Safety
/// `raw` is a live main-thread session handle and `out_len` is writable.
#[no_mangle]
pub unsafe extern "C" fn exact_session_stress_prepare(
    raw: *mut c_void,
    count: u32,
    out_len: *mut usize,
) -> *const u8 {
    if raw.is_null() || out_len.is_null() {
        return ptr::null();
    }
    let Some(state) = session_state(raw) else {
        *out_len = 0;
        return ptr::null();
    };
    let count = (count as usize).clamp(1, 5000);
    // Drop any prior corpus first so heap measurement reflects the fresh allocation.
    *state.stress.borrow_mut() = None;
    let styles = styles(STRESS_FONT_SIZE);
    let items = samples();
    let before = heap_in_use();
    let t0 = Instant::now();
    let mut paragraphs = Vec::with_capacity(count);
    {
        let mut shaper = state.shaper.borrow_mut();
        for i in 0..count {
            let (ref it, dir) = items[i % items.len()];
            let settings = bench_settings(300.0, dir);
            let prepared = Prepared::new(it, &styles, settings, &mut *shaper).unwrap();
            paragraphs.push(StressParagraph {
                prepared,
                direction: dir,
                y: 0.0,
                height: 0.0,
                lines: 0,
            });
        }
    }
    let prepare_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let kept_bytes = heap_in_use().saturating_sub(before);
    *state.stress.borrow_mut() = Some(paragraphs);
    let json = alloc::format!(
        "{{\"count\":{},\"prepareMs\":{:.2},\"keptBytes\":{}}}",
        count,
        prepare_ms,
        kept_bytes
    );
    write_session_output(raw, json, out_len)
}

/// Reflow every prepared paragraph in the session's stress corpus at `width` points and encode
/// visible paragraphs with a 100 pt margin and a minimum 200 pt viewport as raw binary
/// `EXST` + `EXGL` payloads for zero-Base64 60/120 Hz `CTFontDrawGlyphs` rendering.
///
/// Binary layout (`EXST` v1, little-endian):
/// - Header (28 B): magic `"EXST"`, `reflow_ns: u64`, `total_height: f32`, `total_lines: u32`,
///   `para_count: u32`, `visible_count: u32`
/// - Per visible paragraph (20 B + EXGL): `para_index: u32`, `y: f32`, `height: f32`,
///   `line_count: u32`, `exgl_len: u32`, `exgl_bytes: [u8; exgl_len]`
///
/// # Safety
/// `raw` is a live main-thread session handle and `out_len` is writable. Returned pointer is
/// valid until the next `exact_session_stress_reflow` call on the same session.
#[no_mangle]
pub unsafe extern "C" fn exact_session_stress_reflow(
    raw: *mut c_void,
    width: f32,
    scroll_y: f32,
    viewport_h: f32,
    emit_all: u32,
    out_len: *mut usize,
) -> *const u8 {
    if raw.is_null() || out_len.is_null() {
        return ptr::null();
    }
    let Some(state) = session_state(raw) else {
        *out_len = 0;
        return ptr::null();
    };
    let mut corpus_guard = state.stress.borrow_mut();
    let Some(corpus) = corpus_guard.as_mut() else {
        *out_len = 0;
        return ptr::null();
    };
    let w_f64 = f64::from(width.clamp(80.0, 2000.0));
    let w_unit = LayoutUnit::from_f64(w_f64, Rounding::Trunc).unwrap();
    let offer = LineOffer::width(w_unit);
    let vis_top = (scroll_y - 100.0).max(0.0);
    let vis_bot = scroll_y + viewport_h.max(200.0) + 100.0;

    let mut wire = state.wire_scratch.borrow_mut();
    wire.clear();
    wire.extend_from_slice(&[0u8; 28]); // placeholder header

    let mut total_lines = 0u32;
    let mut visible_count = 0u32;
    let mut cursor_y = 0.0f32;
    let mut line_buf: Vec<Line> = Vec::with_capacity(16);

    let t0 = Instant::now();
    {
        let mut shaper = state.shaper.borrow_mut();
        for (idx, p) in corpus.iter_mut().enumerate() {
            p.y = cursor_y;
            if emit_all != 0 {
                p.materialize(w_f64, &mut shaper, &mut line_buf);
                p.height = line_buf
                    .last()
                    .map_or(0.0, |l| (l.block + l.height).raw() as f32 / 64.0);
                p.lines = line_buf.len() as u32;
                if p.y + p.height >= vis_top && p.y <= vis_bot {
                    append_visible_record(&mut wire, idx as u32, p.y, p.height, &line_buf);
                    visible_count += 1;
                }
            } else {
                // Walk each paragraph’s prefix table without shaping glyphs (LLP 1186.004 D2).
                let metrics = p.prepared.core.measure_block(offer, None).into_inner();
                p.height = metrics.height.raw() as f32 / 64.0;
                p.lines = metrics.line_count as u32;
            }
            total_lines = total_lines.saturating_add(p.lines);
            cursor_y += p.height + STRESS_PARAGRAPH_GAP;
        }
        if emit_all == 0 {
            // Pass 2: materialize glyph runs ONLY for paragraphs intersecting the viewport.
            for (idx, p) in corpus.iter_mut().enumerate() {
                if p.y + p.height < vis_top {
                    continue;
                }
                if p.y > vis_bot {
                    break;
                }
                p.materialize(w_f64, &mut shaper, &mut line_buf);
                append_visible_record(&mut wire, idx as u32, p.y, p.height, &line_buf);
                visible_count += 1;
            }
        }
    }
    let reflow_ns = t0.elapsed().as_nanos().min(u64::MAX as u128) as u64;
    let total_height = (cursor_y - STRESS_PARAGRAPH_GAP).max(0.0);
    let para_count = corpus.len() as u32;

    wire[0..4].copy_from_slice(b"EXST");
    wire[4..12].copy_from_slice(&reflow_ns.to_le_bytes());
    wire[12..16].copy_from_slice(&total_height.to_le_bytes());
    wire[16..20].copy_from_slice(&total_lines.to_le_bytes());
    wire[20..24].copy_from_slice(&para_count.to_le_bytes());
    wire[24..28].copy_from_slice(&visible_count.to_le_bytes());

    *out_len = wire.len();
    wire.as_ptr()
}

fn append_visible_record(wire: &mut Vec<u8>, index: u32, y: f32, height: f32, lines: &[Line]) {
    wire.extend_from_slice(&index.to_le_bytes());
    wire.extend_from_slice(&y.to_le_bytes());
    wire.extend_from_slice(&height.to_le_bytes());
    wire.extend_from_slice(&(lines.len() as u32).to_le_bytes());
    let len_at = wire.len();
    wire.extend_from_slice(&0u32.to_le_bytes());
    let start = wire.len();
    encode_raw_exgl(wire, lines, STRESS_FONT_SIZE);
    let exgl_len = (wire.len() - start) as u32;
    wire[len_at..len_at + 4].copy_from_slice(&exgl_len.to_le_bytes());
}

fn encode_raw_exgl(bytes: &mut Vec<u8>, lines: &[Line], font_size_px: f32) {
    use exact_scene::exgl::{encode_v1, ExglGlyph, ExglLine, ExglRun};

    let size_bits = font_size_px.to_bits();
    let mut encoded_lines = Vec::with_capacity(lines.len());
    for line in lines {
        let mut runs = Vec::new();
        for run in line.glyphs.chunk_by(|a, b| a.font.0 == b.font.0) {
            let mut glyphs = Vec::with_capacity(run.len());
            for g in run {
                glyphs.push(ExglGlyph {
                    gid: u16::try_from(g.glyph.id).unwrap_or(0),
                    x: g.inline.raw() as f32 / 64.0 + g.glyph.x_offset,
                    y: (line.block + g.baseline).raw() as f32 / 64.0 - g.glyph.y_offset,
                    advance: 0.0,
                    source_start: 0,
                    source_end: 0,
                });
            }
            runs.push(ExglRun {
                face_index: run[0].font.0,
                size_bits,
                color_rgba: 0,
                decorations: 0,
                glyphs,
            });
        }
        encoded_lines.push(ExglLine {
            origin_x: line.origin.raw() as f32 / 64.0,
            origin_y: line.block.raw() as f32 / 64.0,
            baseline: line.baseline.raw() as f32 / 64.0,
            used: line.used.raw() as f32 / 64.0,
            height: line.height.raw() as f32 / 64.0,
            runs,
        });
    }
    encode_v1(&encoded_lines, bytes);
}

#[repr(C)]
#[derive(Default)]
struct MallocStats {
    blocks_in_use: u32,
    size_in_use: usize,
    max_size_in_use: usize,
    size_allocated: usize,
}

extern "C" {
    fn malloc_zone_statistics(zone: *mut c_void, statistics: *mut MallocStats);
}

fn heap_in_use() -> usize {
    let mut stats = MallocStats::default();
    // SAFETY: null zone sums all malloc zones into a valid `MallocStats`.
    unsafe { malloc_zone_statistics(ptr::null_mut(), &mut stats) };
    stats.size_in_use
}

fn bench_settings(width: f64, direction: Direction) -> Settings {
    Settings {
        width: LayoutUnit::from_f64(width, Rounding::Trunc).unwrap(),
        direction,
        ..Default::default()
    }
}

struct BenchReading {
    first_ns: u128,
    sweep_ns: u128,
    kept_bytes: usize,
    lines: usize,
}

fn measure_typesetter(
    typesetter: &mut dyn Typesetter,
    paragraphs: &[(Items, Direction)],
    count: usize,
    sweep: &[f64],
) -> BenchReading {
    let styles = styles(16.0);
    let mut lines = 0usize;
    let before = heap_in_use();
    let t0 = Instant::now();
    let mut kept: Vec<Box<dyn ParagraphLines>> = Vec::with_capacity(count);
    for i in 0..count {
        let (items, dir) = &paragraphs[i % paragraphs.len()];
        let s = bench_settings(320.0, *dir);
        let mut p = typesetter.paragraph(items, &styles, &s).unwrap();
        lines += rest(p.as_mut(), None).unwrap().len();
        kept.push(p);
    }
    let first_ns = t0.elapsed().as_nanos();
    let kept_bytes = heap_in_use().saturating_sub(before);
    let t1 = Instant::now();
    for &w in sweep {
        for (i, p) in kept.iter_mut().enumerate() {
            p.rewind(&bench_settings(w, paragraphs[i % paragraphs.len()].1));
            lines += rest(p.as_mut(), None).unwrap().len();
        }
    }
    let sweep_ns = t1.elapsed().as_nanos();
    BenchReading {
        first_ns,
        sweep_ns,
        kept_bytes,
        lines,
    }
}

fn measure_walk_vs_suggest(
    paragraphs: &[(Items, Direction)],
    count: usize,
    sweep: &[f64],
) -> (u128, u128, usize, usize) {
    let styles = styles(16.0);
    // Exact PreparedCore::measure_block across all widths.
    let mut shaper = CoreTextShaper::default();
    let cores: Vec<Rc<PreparedCore>> = (0..count)
        .map(|i| {
            let (items, dir) = &paragraphs[i % paragraphs.len()];
            Prepared::new(items, &styles, bench_settings(320.0, *dir), &mut shaper)
                .unwrap()
                .core
        })
        .collect();
    let t_ex = Instant::now();
    let mut exact_walk_lines = 0usize;
    for &w in sweep {
        let offer = LineOffer::width(LayoutUnit::from_f64(w, Rounding::Trunc).unwrap());
        for c in &cores {
            exact_walk_lines += c.measure_block(offer, None).into_inner().line_count;
        }
    }
    let exact_walk_ns = t_ex.elapsed().as_nanos();
    drop(cores);

    // Apple CTTypesetterSuggestLineBreak across the same widths.
    let mut ct = CoreTextTypesetter::default();
    let opts_ltr = CtTypesetter::options(Some(0));
    let opts_rtl = CtTypesetter::options(Some(1));
    let ct_setters: Vec<CtTypesetter> = (0..count)
        .map(|i| {
            let (items, dir) = &paragraphs[i % paragraphs.len()];
            let attr = ct
                .attributed_string(items, &styles, &bench_settings(320.0, *dir))
                .unwrap();
            let opts = if *dir == Direction::Rtl {
                &opts_rtl
            } else {
                &opts_ltr
            };
            CtTypesetter::with_options(&attr, opts)
        })
        .collect();
    let t_ct = Instant::now();
    let mut apple_walk_lines = 0usize;
    for &w in sweep {
        for ts in &ct_setters {
            let len = ts.units();
            let mut at = 0;
            while at < len {
                let step = ts.suggest_line_break(at, w, 0.0);
                if step <= 0 {
                    break;
                }
                at += step;
                apple_walk_lines += 1;
            }
        }
    }
    let apple_walk_ns = t_ct.elapsed().as_nanos();
    (
        exact_walk_ns,
        apple_walk_ns,
        exact_walk_lines,
        apple_walk_lines,
    )
}

fn run_device_benchmark(count: usize) -> String {
    const SWEEP: [f64; 8] = [304.0, 288.0, 272.0, 256.0, 240.0, 224.0, 208.0, 192.0];

    let paragraphs = samples();

    let exact = |n, widths: &[f64]| {
        measure_typesetter(
            &mut EngineTypesetter::new(CoreTextShaper::default()),
            &paragraphs,
            n,
            widths,
        )
    };
    let apple = |n, widths: &[f64]| {
        measure_typesetter(&mut CoreTextTypesetter::default(), &paragraphs, n, widths)
    };
    // Warm up system fonts and tokenizer dictionaries once before timing.
    exact(paragraphs.len(), &SWEEP[..1]);
    apple(paragraphs.len(), &SWEEP[..1]);

    let mut exact_runs = Vec::new();
    let mut apple_runs = Vec::new();
    let rounds = if count >= 500 { 2 } else { 3 };
    for round in 0..rounds {
        if round % 2 == 0 {
            exact_runs.push(exact(count, &SWEEP));
            apple_runs.push(apple(count, &SWEEP));
        } else {
            apple_runs.push(apple(count, &SWEEP));
            exact_runs.push(exact(count, &SWEEP));
        }
    }

    let (exact_walk_ns, apple_walk_ns, walk_lines_exact, walk_lines_apple) =
        measure_walk_vs_suggest(&paragraphs, count, &SWEEP);

    let elapsed = |r: &&BenchReading| r.first_ns + r.sweep_ns;
    let best_exact = exact_runs.iter().min_by_key(elapsed).unwrap();
    let best_apple = apple_runs.iter().min_by_key(elapsed).unwrap();
    let denom_sweep = (count * SWEEP.len()) as f64 * 1000.0;
    let exact_first_us = best_exact.first_ns as f64 / count as f64 / 1000.0;
    let exact_resize_us = best_exact.sweep_ns as f64 / denom_sweep;
    let exact_walk_us = exact_walk_ns as f64 / denom_sweep;
    let apple_first_us = best_apple.first_ns as f64 / count as f64 / 1000.0;
    let apple_resize_us = best_apple.sweep_ns as f64 / denom_sweep;
    let apple_walk_us = apple_walk_ns as f64 / denom_sweep;
    let exact_total_us = exact_first_us + exact_resize_us * SWEEP.len() as f64;
    let apple_total_us = apple_first_us + apple_resize_us * SWEEP.len() as f64;

    let widths = SWEEP.len();
    let exact_kept = best_exact.kept_bytes / count;
    let apple_kept = best_apple.kept_bytes / count;
    alloc::format!(
        "{{\"paras\":{count},\"widths\":{widths},\
         \"exactFirstUs\":{exact_first_us:.1},\"exactWalkUs\":{exact_walk_us:.2},\
         \"exactResizeUs\":{exact_resize_us:.1},\"exactTotalUs\":{exact_total_us:.1},\
         \"exactKeptBytes\":{exact_kept},\"appleFirstUs\":{apple_first_us:.1},\
         \"appleWalkUs\":{apple_walk_us:.2},\"appleResizeUs\":{apple_resize_us:.1},\
         \"appleTotalUs\":{apple_total_us:.1},\"appleKeptBytes\":{apple_kept},\
         \"linesExact\":{},\"linesApple\":{},\
         \"walkLinesExact\":{walk_lines_exact},\"walkLinesApple\":{walk_lines_apple}}}",
        best_exact.lines,
        best_apple.lines,
    )
}
