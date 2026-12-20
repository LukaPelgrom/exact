//! Core Text behind the engine's shaping boundary (LLP 1186 §5.4). The
//! request's context is the typesetter's whole string, the embedding level
//! is forced, and the target's glyphs are the line Core Text makes of it.
use crate::{
    certify::{is_safe_cjk_or_kana_slice, is_safe_space_neighbor, is_safe_thai_base, FaceSafety},
    ffi::*,
    FastHashMap, FastHashSet, Fonts,
};
use exact_layout::{
    BidiLevel, FeatureSetId, FontId, FontMetrics, FontStyle, Glyph, Lang, Segmentation,
    ShapeRequest, ShapedRun, Shaper, ShaperCapabilities,
};
use std::{collections::VecDeque, ops::Range};

mod word_cache;
use word_cache::{WordCache, WordCacheKey};

/// Maximum number of recent `fallback()` windows retained for immediate `shape()` reuse.
const MAX_FALLBACK_WINDOWS: usize = 4;
/// Maximum UTF-8 byte length of a single `fallback()` window retained in cache.
const MAX_FALLBACK_WINDOW_BYTES: usize = 4096;
/// Maximum number of cached isolated single-scalar shaping results per session.
const MAX_SINGLE_CHAR_CACHE: usize = 2048;

/// High-water element capacity above which transient `ShapeScratch` vectors
/// are released after a burst run so steady-state RAM stays bounded.
const SCRATCH_HIGH_WATER: usize = 2048;

#[derive(Default)]
struct ShapeScratch {
    utf16: Utf16,
    glyphs: Vec<CGGlyph>,
    positions: Vec<CGPoint>,
    advances: Vec<CGSize>,
    indices: Vec<CFIndex>,
    overhang_batch: Vec<CGGlyph>,
    clusters: Vec<(usize, usize, usize)>,
    candidates: Vec<(usize, CGGlyph)>,
    found: Vec<(Range<usize>, FontId, usize)>,
}

impl ShapeScratch {
    #[inline]
    fn trim_oversized(&mut self) {
        let caps = [
            self.utf16.units.capacity(),
            self.utf16.bytes.capacity(),
            self.glyphs.capacity(),
            self.positions.capacity(),
            self.advances.capacity(),
            self.indices.capacity(),
            self.clusters.capacity(),
            self.overhang_batch.capacity(),
            self.candidates.capacity(),
            self.found.capacity(),
        ];
        if caps.into_iter().any(|c| c > SCRATCH_HIGH_WATER) {
            *self = Self::default();
        }
    }

    /// The word cache can reject a displaced or oversized run before collecting its glyphs.
    fn run_glyphs(
        &mut self,
        run: &CtRun,
        add: usize,
        sub: usize,
        next_pen: &mut Option<f64>,
    ) -> (bool, impl ExactSizeIterator<Item = Glyph> + '_) {
        let width = run.width();
        run.copy_into(
            &mut self.glyphs,
            &mut self.positions,
            &mut self.advances,
            &mut self.indices,
        );
        let (mut pen, lead) = run_pen(width, &self.advances, &self.positions, next_pen);
        let glyphs = (0..self.glyphs.len()).map(move |i| {
            let advance = self.advances[i].width + if i == 0 { lead } else { 0.0 };
            let byte = self.utf16.byte(self.indices[i]);
            let glyph = Glyph {
                id: self.glyphs[i].into(),
                advance: advance as f32,
                x_offset: snap_x_offset(self.positions[i].x - pen),
                y_offset: self.positions[i].y as f32,
                cluster: (byte + add).saturating_sub(sub) as u32,
            };
            pen += advance;
            glyph
        });
        (lead == 0., glyphs)
    }

    fn append_run(
        &mut self,
        run: &CtRun,
        add: usize,
        sub: usize,
        next_pen: &mut Option<f64>,
        last: bool,
        out: &mut Vec<Glyph>,
    ) -> bool {
        let (clean, glyphs) = self.run_glyphs(run, add, sub, next_pen);
        if last {
            out.reserve_exact(glyphs.len());
        }
        out.extend(glyphs);
        clean
    }
}

struct CachedFallbackRun {
    /// Byte range inside `FallbackWindow::text`.
    bytes: Range<usize>,
    font: FontId,
    rtl: bool,
    /// `true` when `!rtl` and `(width - sum_advances).abs() <= 1e-3`.
    single_clean: bool,
    /// Glyphs with cluster offsets relative to `bytes.start` (`None` once moved out
    /// by an exact 1-to-1 `try_reuse_fallback` hit).
    glyphs: Option<Vec<Glyph>>,
    /// Cursor inside `0..bytes.len()` for sequential certified sub-slicing.
    sub_cursor: usize,
}

struct FallbackWindow {
    text: String,
    lang: Lang,
    features: FeatureSetId,
    runs: Vec<CachedFallbackRun>,
    remaining: usize,
    cursor: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum CoalesceScript {
    Hebrew,
    Arabic,
    Devanagari,
    Hangul,
}

/// Core script block for `cmap`-verified script-wide cascade learning (excludes
/// Arabic-Extended / Urdu codepoints `0x0671..=0x06FF` which may cascade to a
/// distinct face).
#[inline]
pub(super) fn coalesce_script_core(ch: char) -> Option<CoalesceScript> {
    match ch as u32 {
        0x0591..=0x05F4 => Some(CoalesceScript::Hebrew),
        0x060C | 0x061B | 0x061F | 0x0621..=0x065F | 0x0660..=0x0669 => {
            Some(CoalesceScript::Arabic)
        }
        0x0900..=0x097F => Some(CoalesceScript::Devanagari),
        0xAC00..=0xD7A3 => Some(CoalesceScript::Hangul),
        _ => None,
    }
}

/// Common Western typographic punctuation (dashes, curly quotes, ellipsis)
/// covered directly by standard Latin UI faces without Core Text fallback.
#[inline]
pub(super) fn is_western_typography_punct(ch: char) -> bool {
    matches!(ch as u32, 0x2010..=0x2027)
}

#[derive(Default)]
pub struct CoreTextShaper {
    pub fonts: Fonts,
    /// Bounded session-local cache for isolated single-scalar shaping runs
    /// (`target == context`, 1 Unicode scalar), exact on all faces including
    /// AAT and emoji because no neighbor context exists.
    single_char_cache: FastHashMap<(FontId, Lang, BidiLevel, FeatureSetId, char), ShapedRun>,
    /// Exact isolated runs and words certified for assembly across spaces.
    word_cache: WordCache,
    /// Cached Core Text typesetter option dictionaries: `[None, Some(0), Some(1)]`.
    typesetter_opts: [Option<CfDictionary>; 3],
    /// Cached options for rare forced embedding levels `>= 2`.
    extra_opts: FastHashMap<u8, CfDictionary>,
    /// Cached empty `CFString` used to release paragraph text from reused tokenizers.
    empty_cf: Option<CfString>,
    /// Reused per-language `CFStringTokenizer` handles avoiding dictionary reloads.
    tokenizers: FastHashMap<Lang, Option<CfTokenizer>>,
    /// Reusable extraction buffers avoiding per-call heap allocations.
    scratch: ShapeScratch,
    /// Bounded transient buffer of recent `fallback()` `CTLine` runs reused by
    /// the immediately following isolated `shape()` pass in `Prepared::new`.
    fallback_windows: VecDeque<FallbackWindow>,
    /// Session-local `(requested_font, lang)` -> exact `char -> FontId` cascade map
    /// learned directly from Core Text `fallback()` runs for space-separated scripts.
    cascade_chars: FastHashMap<(FontId, Lang), FastHashMap<char, FontId>>,
    /// Session-local `(requested_font, lang, CoalesceScript)` -> unique learned
    /// fallback `FontId` (`None` if conflicting faces were ever observed).
    cascade_scripts: FastHashMap<(FontId, Lang, CoalesceScript), Option<FontId>>,
}

/// `text` in one font and language, as an attributed string.
pub(crate) fn attributed(
    utf16: &[u16],
    font: &CtFont,
    lang: Option<&CfString>,
) -> CfAttributedString {
    let mut out = CfMutableAttributedString::new(utf16);
    let all = out.all();
    out.set_font(all, font);
    if let Some(lang) = lang {
        out.set_language(all, lang);
    }
    out.freeze()
}

/// Snaps sub-nanopixel floating-point cancellation noise (`|x| < 1e-9`) from
/// `CTRun` baseline subtraction to exact `0.0`.
#[inline]
fn snap_x_offset(x_off: f64) -> f32 {
    if x_off.abs() < 1e-9 {
        0.0
    } else {
        x_off as f32
    }
}

/// Non-ASCII scalars in space-separated scripts where Core Text splits words
/// around ASCII spaces when the authored face covers ASCII.
#[inline]
fn is_coalescable_script_char(ch: char) -> bool {
    matches!(
        ch as u32,
        // Hebrew letters & marks.
        0x0591..=0x05F4
            // Arabic letters & marks (excluding U+061C ALM bidi control).
            | 0x0600..=0x061B
            | 0x061D..=0x06FF
            // Devanagari letters, matras, and dandas.
            | 0x0900..=0x097F
            // Hangul Syllables.
            | 0xAC00..=0xD7A3
    )
}

/// Non-combining standalone base letters and pictographs that cannot alter an
/// adjacent LTR `CTRun` (in a different `CTFont`) whose touching edge is `' '`.
#[inline]
fn is_safe_ltr_space_edge_neighbor(ch: char) -> bool {
    matches!(
        ch as u32,
        // Hebrew & Arabic base letters (no marks/controls).
        0x05D0..=0x05EA
            | 0x0621..=0x064A
            // Devanagari base letters/vowels.
            | 0x0904..=0x0939
            // Standalone pictographs / emoji (no ZWJ/VS/skin-tone modifiers).
            | 0x2600..=0x27BF
            | 0x1F300..=0x1F3FA
            | 0x1F400..=0x1F9FF
            | 0x1FA70..=0x1FAFF
    )
}

/// CJK punctuation standing outside an untouched Han/Kana sub-slice.
#[inline]
fn is_cjk_punct_outside(ch: char) -> bool {
    matches!(ch, '、' | '。' | '・' | '，' | '．')
}
/// Whether `ch` can undergo Core Text line-edge or adjacent-punctuation
/// compression (CJK fullwidth punctuation and quotes) even across `CTFont`
/// boundaries.
#[inline]
fn is_cjk_compressible_edge(ch: char) -> bool {
    matches!(
        ch as u32,
        0x2018..=0x201F | 0x3000..=0x303F | 0xFF00..=0xFF65
    )
}

/// Whether `ch` standing immediately outside a `CTRun` (in a different `CTFont`)
/// during `fallback()` cannot alter the run's shaping (joining, mark attachment,
/// or variation/emoji sequences).
#[inline]
fn is_safe_fallback_neighbor(ch: char, run_rtl: bool) -> bool {
    // Core Text can add spacing next to CJK text on either edge of a
    // Latin or numeric run. That spacing is absent in isolated shaping.
    matches!(ch as u32, 0x0020..=0x007E | 0x200B | 0x2010..=0x2027)
        || !run_rtl && matches!(ch as u32, 0x0964..=0x0965 | 0x104A..=0x104B | 0x17D4..=0x17DA)
}

#[inline]
fn is_safe_pair(
    cert: &crate::certify::FaceCert,
    prev_ch: char,
    prev_gid: CGGlyph,
    cur_ch: char,
    cur_gid: CGGlyph,
) -> bool {
    if cur_ch == ' ' {
        cert.is_space_pair_safe(prev_gid, cur_gid, true) && is_safe_space_neighbor(prev_ch)
    } else if prev_ch == ' ' {
        cert.is_space_pair_safe(prev_gid, cur_gid, false) && is_safe_space_neighbor(cur_ch)
    } else if is_safe_cjk_or_kana_slice(prev_ch) && is_safe_cjk_or_kana_slice(cur_ch) {
        cert.is_glyph_untouched(prev_gid) && cert.is_glyph_untouched(cur_gid)
    } else {
        false
    }
}

#[inline]
fn single_scalar(s: &str) -> Option<char> {
    let mut chars = s.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) => Some(ch),
        _ => None,
    }
}

impl CoreTextShaper {
    fn finish_run(
        &mut self,
        font: FontId,
        req: &ShapeRequest<'_>,
        glyphs: Vec<Glyph>,
        certify: bool,
    ) -> ShapedRun {
        let safety_bits = if certify && glyphs.len() > 1 {
            self.certify_ltr_boundaries(font, req.paragraph, &req.target, &glyphs)
        } else {
            None
        };
        ShapedRun {
            glyphs: glyphs.into(),
            font,
            unsafe_to_break: safety_bits.clone(),
            unsafe_to_concat: safety_bits,
        }
    }

    /// Clears session-local shaping, word, fallback, and font caches after a
    /// host environment change (Dynamic Type, Bold Text, locale, or registered
    /// font change) so subsequent layouts re-shape with fresh system faces (`P12`).
    pub fn reset_session_caches(&mut self) {
        self.single_char_cache = FastHashMap::default();
        self.word_cache = WordCache::default();
        self.fallback_windows = VecDeque::new();
        self.cascade_chars = FastHashMap::default();
        self.cascade_scripts = FastHashMap::default();
        self.tokenizers = FastHashMap::default();
        self.extra_opts = FastHashMap::default();
        self.scratch = ShapeScratch::default();
        self.fonts.clear_environment_caches();
    }

    fn options_for(&mut self, level: Option<u8>) -> &CfDictionary {
        match level {
            None => self.typesetter_opts[0].get_or_insert_with(|| CtTypesetter::options(None)),
            Some(l @ 0..=1) => self.typesetter_opts[l as usize + 1]
                .get_or_insert_with(|| CtTypesetter::options(Some(l))),
            Some(lvl) => self
                .extra_opts
                .entry(lvl)
                .or_insert_with(|| CtTypesetter::options(Some(lvl))),
        }
    }

    /// Attempts to serve an isolated `shape()` request (`target == context`)
    /// directly from a `CTRun` already shaped during the preceding `fallback()`.
    fn try_reuse_fallback(&mut self, req: &ShapeRequest<'_>, rtl: bool) -> Option<ShapedRun> {
        let slice = &req.paragraph[req.target.clone()];
        let target_start = req.target.start as u32;

        // First search for an exact single-CTRun match (newest window first).
        for w_idx in (0..self.fallback_windows.len()).rev() {
            let win = &mut self.fallback_windows[w_idx];
            if win.lang != req.lang || win.features != req.features || win.runs.is_empty() {
                continue;
            }
            let n = win.runs.len();
            let start_i = win.cursor % n;
            for step in 0..n {
                let r_idx = (start_i + step) % n;
                let run = &mut win.runs[r_idx];
                if run.font == req.font
                    && run.rtl == rtl
                    && run.bytes.len() == slice.len()
                    && run.glyphs.is_some()
                    && &win.text[run.bytes.clone()] == slice
                {
                    let single_clean = run.single_clean;
                    let mut glyphs = run.glyphs.take().unwrap();
                    for g in &mut glyphs {
                        g.cluster += target_start;
                    }
                    win.cursor = (r_idx + 1) % n;
                    win.remaining -= 1;
                    if win.remaining == 0 {
                        self.fallback_windows.remove(w_idx);
                    }
                    return Some(self.finish_run(req.font, req, glyphs, single_clean));
                }
            }
        }

        // Second, for LTR requests, attempt a fail-closed certified sub-slice
        // from an OpenType single-clean LTR CTRun (e.g. Japanese Han/Kana split).
        if rtl {
            return None;
        }
        let mut found: Option<(usize, usize, usize, usize, usize, usize)> = None;
        'outer: for w_idx in (0..self.fallback_windows.len()).rev() {
            let win = &self.fallback_windows[w_idx];
            if win.lang != req.lang || win.features != req.features {
                continue;
            }
            for (r_idx, run) in win.runs.iter().enumerate() {
                let Some(run_glyphs) = run.glyphs.as_deref() else {
                    continue;
                };
                if !run.single_clean || run.font != req.font || slice.len() >= run.bytes.len() {
                    continue;
                }
                let run_text = &win.text[run.bytes.clone()];
                let Some(off) = run_text.get(run.sub_cursor..).and_then(|s| s.find(slice)) else {
                    continue;
                };
                let (local_start, local_end) =
                    (run.sub_cursor + off, run.sub_cursor + off + slice.len());
                let g_start = run_glyphs.partition_point(|g| (g.cluster as usize) < local_start);
                let g_end = run_glyphs.partition_point(|g| (g.cluster as usize) < local_end);
                if g_start < g_end {
                    found = Some((w_idx, r_idx, local_start, local_end, g_start, g_end));
                    break 'outer;
                }
            }
        }

        let (w_idx, r_idx, local_start, local_end, g_start, g_end) = found?;
        let certified = self.certify_fallback_subslice(
            w_idx,
            r_idx,
            req.font,
            local_start..local_end,
            g_start..g_end,
        );
        self.fallback_windows[w_idx].runs[r_idx].sub_cursor = local_end;
        if !certified {
            return None;
        }
        let glyphs = self.fallback_windows[w_idx].runs[r_idx].glyphs.as_deref()?[g_start..g_end]
            .iter()
            .map(|&g| Glyph {
                cluster: g.cluster - local_start as u32 + target_start,
                ..g
            })
            .collect();
        Some(self.finish_run(req.font, req, glyphs, true))
    }

    // Both interior cuts need independent glyphs on either side. Check
    // overhang at the new start and where the adjacent text will resume.
    fn certify_fallback_subslice(
        &mut self,
        w_idx: usize,
        r_idx: usize,
        font_id: FontId,
        local: Range<usize>,
        g_range: Range<usize>,
    ) -> bool {
        let win = &self.fallback_windows[w_idx];
        let run = &win.runs[r_idx];
        let run_text = &win.text[run.bytes.clone()];
        let Some(glyphs) = run.glyphs.as_deref() else {
            return false;
        };
        let (mut cuts, mut n_cuts) = ([(false, '\0', 0u16, '\0', 0u16); 2], 0usize);
        for (cond, is_start, cut_byte, g_idx) in [
            (local.start > 0, true, local.start, g_range.start),
            (local.end < run_text.len(), false, local.end, g_range.end),
        ] {
            if !cond {
                continue;
            }
            if g_idx == 0 || g_idx >= glyphs.len() {
                return false;
            }
            let (prev_g, cur_g) = (glyphs[g_idx - 1], glyphs[g_idx]);
            if cur_g.cluster as usize != cut_byte
                || (g_idx >= 2 && glyphs[g_idx - 2].cluster == prev_g.cluster)
                || (g_idx + 1 < glyphs.len() && glyphs[g_idx + 1].cluster == cur_g.cluster)
                || (if is_start {
                    cur_g.x_offset
                } else {
                    prev_g.x_offset
                }) != 0.0
            {
                return false;
            }
            let (Some(prev_ch), Some(cur_ch), Ok(prev_gid), Ok(cur_gid)) = (
                run_text[..cut_byte].chars().next_back(),
                run_text[cut_byte..].chars().next(),
                CGGlyph::try_from(prev_g.id),
                CGGlyph::try_from(cur_g.id),
            ) else {
                return false;
            };
            if prev_g.cluster as usize != cut_byte - prev_ch.len_utf8() {
                return false;
            }
            cuts[n_cuts] = (is_start, prev_ch, prev_gid, cur_ch, cur_gid);
            n_cuts += 1;
        }
        let (cert, ct_font) = self.fonts.face_cert(font_id);
        if matches!(cert.safety, FaceSafety::Unsafe) {
            return false;
        }
        cuts[..n_cuts]
            .iter()
            .all(|&(is_start, prev_ch, prev_gid, cur_ch, cur_gid)| {
                let safe = is_safe_pair(cert, prev_ch, prev_gid, cur_ch, cur_gid)
                    || (is_start
                        && is_cjk_punct_outside(prev_ch)
                        && is_safe_cjk_or_kana_slice(cur_ch)
                        && cert.is_glyph_untouched(cur_gid))
                    || (!is_start
                        && is_safe_cjk_or_kana_slice(prev_ch)
                        && is_cjk_punct_outside(cur_ch)
                        && cert.is_glyph_untouched(prev_gid));
                safe && ((!is_start && is_cjk_punct_outside(cur_ch))
                    || cert.has_zero_left_overhang(ct_font, cur_gid))
            })
    }
}

impl Shaper for CoreTextShaper {
    fn shape(&mut self, req: &ShapeRequest<'_>) -> ShapedRun {
        let empty = |font| ShapedRun {
            glyphs: Box::default(),
            font,
            unsafe_to_break: None,
            unsafe_to_concat: None,
        };
        if req.target.is_empty() || !req.is_valid() {
            return empty(req.font);
        }
        let is_isolated = req.target == req.context;
        let single_char = (is_isolated && req.target.len() <= 4)
            .then(|| single_scalar(&req.paragraph[req.target.clone()]))
            .flatten();
        if let Some(ch) = single_char {
            let key = (req.font, req.lang, req.level, req.features, ch);
            if let Some(cached) = self.single_char_cache.get(&key) {
                let mut out = cached.clone();
                for g in out.glyphs.iter_mut() {
                    g.cluster = req.target.start as u32;
                }
                return out;
            }
        }
        let rtl = req.level.0 & 1 == 1;
        if is_isolated && single_char != Some(' ') {
            if let Some(reused) = self.try_reuse_fallback(req, rtl) {
                self.scratch.trim_oversized();
                return reused;
            }
        }
        if is_isolated && single_char.is_none() {
            if let Some(cached) = self.try_shape_isolated_run(req) {
                return cached;
            }
            if !rtl {
                if let Some(assembled) = self.try_shape_ltr_words(req) {
                    return assembled;
                }
            }
        }

        let context = &req.paragraph[req.context.clone()];
        self.scratch.utf16.fill(context);
        let cf_str = CfString::new(&self.scratch.utf16.units);
        let start = self
            .scratch
            .utf16
            .unit(req.target.start - req.context.start);
        let range = CFRange {
            location: start,
            length: self.scratch.utf16.unit(req.target.end - req.context.start) - start,
        };
        let string = {
            let attrs = self.fonts.attributes(req.font, req.lang);
            CfAttributedString::new(&cf_str, attrs)
        };
        let line = {
            let opts = self.options_for(Some(req.level.0));
            CtTypesetter::with_options(&string, opts)
                .line(range, 0.)
                .expect("a line")
        };

        let glyph_runs = line.glyph_runs();
        let mut glyphs = Vec::new();
        let mut font = None;
        let mut next_pen = None;
        let mut single_clean_run = false;
        for (r_idx, run) in glyph_runs.iter().enumerate() {
            let Some(ct_font) = run.font() else { continue };
            // The engine retries in the first reported face if fallback disagrees.
            let first = font.is_none();
            font.get_or_insert_with(|| self.fonts.intern(&ct_font));
            let clean = self.scratch.append_run(
                run,
                req.context.start,
                0,
                &mut next_pen,
                r_idx + 1 == glyph_runs.len(),
                &mut glyphs,
            );
            single_clean_run = first && !rtl && clean;
        }

        monotone(&mut glyphs, rtl, |glyph| &mut glyph.cluster);
        let resolved_font = font.unwrap_or(req.font);
        let shaped = self.finish_run(
            resolved_font,
            req,
            glyphs,
            single_clean_run && resolved_font == req.font,
        );
        if let Some(ch) = single_char {
            if self.single_char_cache.len() >= MAX_SINGLE_CHAR_CACHE {
                self.single_char_cache.clear();
            }
            let mut template = shaped.clone();
            for g in template.glyphs.iter_mut() {
                g.cluster = 0;
            }
            self.single_char_cache
                .insert((req.font, req.lang, req.level, req.features, ch), template);
        } else if is_isolated && resolved_font == req.font {
            let slice = &req.paragraph[req.target.clone()];
            let mut harvested = false;
            if !rtl && single_clean_run && slice.as_bytes().contains(&b' ') {
                let sp_gid = self
                    .fonts
                    .face_cert(resolved_font)
                    .0
                    .opentype_safe_space_gid();
                if let Some(sp_gid) = sp_gid {
                    let key = WordCacheKey::from_req(req);
                    harvested = self.harvest_ltr_words_from_run(
                        key,
                        sp_gid,
                        slice,
                        req.target.start,
                        &shaped.glyphs,
                        shaped.unsafe_to_break.as_deref(),
                    );
                }
            }
            if !harvested {
                self.insert_isolated_run(req, &shaped);
            }
        }
        self.scratch.trim_oversized();
        shaped
    }
    fn metrics(&mut self, font: FontId) -> FontMetrics {
        self.fonts.metrics(font)
    }
    fn fallback(
        &mut self,
        text: &str,
        style: &FontStyle,
        lang: Lang,
    ) -> Vec<(Range<usize>, FontId)> {
        if text.is_empty() {
            return vec![];
        }
        let requested = self
            .fonts
            .resolve_font(style.font, style.size, style.weight);
        if let Some(mask) = self.fonts.ascii_cmap_mask(requested) {
            let covered = |b: u8| {
                matches!(b, b'\n' | b'\r' | b'\t')
                    || ((0x20..=0x7E).contains(&b)
                        && mask[usize::from(b >> 6)] & (1u64 << (b & 63)) != 0)
            };
            let ok = if text.is_ascii() {
                text.bytes().all(covered)
            } else {
                text.chars().all(|ch| {
                    (ch.is_ascii() && covered(ch as u8))
                        || (is_western_typography_punct(ch)
                            && self.fonts.covers_char(requested, ch))
                })
            };
            if ok {
                return vec![(0..text.len(), requested)];
            }
        }
        if let Some(coalesced) = self.try_coalesced_fallback(text, requested, lang, style.features)
        {
            return coalesced;
        }
        self.scratch.utf16.fill(text);
        let cf_str = CfString::new(&self.scratch.utf16.units);
        let string = {
            let attrs = self.fonts.attributes(requested, lang);
            CfAttributedString::new(&cf_str, attrs)
        };
        let line = CtLine::from_attributed(&string);
        let glyph_runs = line.glyph_runs();
        self.scratch.found.clear();
        for (idx, run) in glyph_runs.iter().enumerate() {
            let Some(ct_font) = run.font() else { continue };
            let r = run.range();
            let (s, e) = (
                self.scratch.utf16.byte(r.location),
                self.scratch.utf16.byte(r.location + r.length),
            );
            self.scratch
                .found
                .push((s..e, self.fonts.intern(&ct_font), idx));
        }
        let found = &mut self.scratch.found;
        found.sort_by_key(|f| (f.0.start, f.0.end));
        // A scalar with no glyph stays with the previous face.
        let mut out: Vec<(Range<usize>, FontId)> = Vec::with_capacity(found.len());
        for (i, (range, font, _)) in found.iter().enumerate() {
            let start = if i == 0 { 0 } else { range.start };
            let end = found.get(i + 1).map_or(text.len(), |n| n.0.start);
            match out.last_mut() {
                Some(last) if last.1 == *font => last.0.end = end,
                _ if start < end => out.push((start..end, *font)),
                _ => (),
            }
        }
        if out.is_empty() {
            self.scratch.trim_oversized();
            return vec![(0..text.len(), requested)];
        }

        let edge_ok = |outside: Option<char>, inside: Option<char>, rtl: bool| {
            let ok = outside.is_some_and(|ch| {
                is_safe_fallback_neighbor(ch, rtl)
                    || (!rtl && inside == Some(' ') && is_safe_ltr_space_edge_neighbor(ch))
            });
            ok && !inside.is_some_and(is_cjk_compressible_edge)
        };
        if text.len() <= MAX_FALLBACK_WINDOW_BYTES {
            let mut cached_runs = Vec::new();
            let mut f_pos = 0usize;
            let scratch = &mut self.scratch;
            for (out_range, out_font) in &out {
                let (os, oe) = (out_range.start, out_range.end);
                while f_pos < scratch.found.len() && scratch.found[f_pos].0.end <= os {
                    f_pos += 1;
                }
                let g_start = f_pos;
                while f_pos < scratch.found.len() && scratch.found[f_pos].0.start < oe {
                    f_pos += 1;
                }
                let g_end = f_pos;
                if os >= oe || g_start >= g_end {
                    continue;
                }
                // Skip isolated spaces (already served in O(1) by `space_cache`).
                if oe - os == 1 && text.as_bytes()[os] == b' ' {
                    continue;
                }
                // Cache only a contiguous visual slice with one face and direction.
                // A lone run must cover the whole slice, including any controls.
                let (mut min_r, mut max_r) = (usize::MAX, 0usize);
                let items = &scratch.found[g_start..g_end];
                let n = items.len();
                if !items.iter().all(|it| {
                    min_r = min_r.min(it.2);
                    max_r = max_r.max(it.2);
                    it.1 == *out_font && it.0.start >= os && it.0.end <= oe
                }) || max_r - min_r + 1 != n
                    || (n == 1 && (items[0].0.start != os || items[0].0.end != oe))
                {
                    continue;
                }
                let first_rtl = glyph_runs[min_r].rtl();
                let run_slice = &text[os..oe];
                if (min_r + 1..=max_r).any(|idx| glyph_runs[idx].rtl() != first_rtl)
                    || (first_rtl && !run_slice.bytes().all(|b| b == b' ' || !b.is_ascii()))
                    || (os > 0
                        && !edge_ok(
                            text[..os].chars().next_back(),
                            run_slice.chars().next(),
                            first_rtl,
                        ))
                    || (oe < text.len()
                        && !edge_ok(
                            text[oe..].chars().next(),
                            run_slice.chars().next_back(),
                            first_rtl,
                        ))
                {
                    continue;
                }
                let (mut gs, mut group_start_pen, mut single_clean) = (Vec::new(), None, false);
                for r_idx in min_r..=max_r {
                    let clean = scratch.append_run(
                        &glyph_runs[r_idx],
                        0,
                        os,
                        &mut group_start_pen,
                        r_idx == max_r,
                        &mut gs,
                    );
                    single_clean = n == 1 && !first_rtl && clean;
                }
                monotone(&mut gs, first_rtl, |g| &mut g.cluster);
                cached_runs.push(CachedFallbackRun {
                    bytes: os..oe,
                    font: *out_font,
                    rtl: first_rtl,
                    single_clean,
                    glyphs: Some(gs),
                    sub_cursor: 0,
                });
            }
            if !cached_runs.is_empty() {
                if self.fallback_windows.len() >= MAX_FALLBACK_WINDOWS {
                    self.fallback_windows.pop_front();
                }
                self.fallback_windows.push_back(FallbackWindow {
                    text: text.to_owned(),
                    lang,
                    features: style.features,
                    remaining: cached_runs.len(),
                    runs: cached_runs,
                    cursor: 0,
                });
            }
        }
        // Learn exact `(requested, lang) -> char -> FontId` and script-wide
        // cascade mappings for clean space-separated scripts (skipping join/VS).
        if out.iter().any(|(_, f)| *f != requested)
            && !text
                .chars()
                .any(|c| matches!(c as u32, 0x200C..=0x200D | 0xFE00..=0xFE0F | 0xE0100..=0xE01EF))
        {
            let map = self.cascade_chars.entry((requested, lang)).or_default();
            for (range, font) in &out {
                if *font == requested {
                    continue;
                }
                for ch in text[range.clone()].chars() {
                    if is_coalescable_script_char(ch) && map.len() < 1024 {
                        map.entry(ch).or_insert(*font);
                    }
                    if let Some(sg) = coalesce_script_core(ch) {
                        self.cascade_scripts
                            .entry((requested, lang, sg))
                            .and_modify(|slot| {
                                if *slot != Some(*font) {
                                    *slot = None;
                                }
                            })
                            .or_insert(Some(*font));
                    }
                }
            }
        }
        self.scratch.trim_oversized();
        out
    }
    fn word_boundaries(&mut self, text: &str, lang: Lang) -> Option<Segmentation> {
        let empty = self.empty_cf.get_or_insert_with(|| CfString::new(&[]));
        let tokenizer = self.tokenizers.entry(lang).or_insert_with(|| {
            let locale = self.fonts.lang_tag(lang).and_then(CfLocale::new);
            CfTokenizer::new(empty, locale.as_ref())
        });
        let tokenizer = tokenizer.as_mut()?;
        self.scratch.utf16.fill(text);
        let cf_str = CfString::new(&self.scratch.utf16.units);
        let tokens = tokenizer.words(&cf_str, empty);
        let mut boundaries = Vec::with_capacity(tokens.len() + 1);
        for t in tokens {
            for b in [
                self.scratch.utf16.byte(t.location),
                self.scratch.utf16.byte(t.location + t.length),
            ] {
                if boundaries.last() != Some(&b) {
                    boundaries.push(b);
                }
            }
        }
        if !boundaries.is_sorted() {
            boundaries.sort_unstable();
            boundaries.dedup();
        }
        self.scratch.trim_oversized();
        Some(Segmentation {
            boundaries,
            provider: "CFStringTokenizer".into(),
            version: core_foundation_version().to_string(),
        })
    }
    fn capabilities(&self) -> ShaperCapabilities {
        // Core Text shapes a line's range in context and emits fail-closed
        // per-face safe break and concatenation bits certified from the
        // face's OpenType tables and glyph bounding boxes (LLP 1186.003 D3).
        ShaperCapabilities {
            range_in_context: true,
            unsafe_to_break: true,
            unsafe_to_concat: true,
        }
    }
}

impl CoreTextShaper {
    /// Emits fail-closed logical cluster safety flags (`false` = safe to break
    /// and concatenate, `true` = unsafe) for an LTR single-face run.
    fn certify_ltr_boundaries(
        &mut self,
        font_id: FontId,
        paragraph: &str,
        target: &Range<usize>,
        glyphs: &[Glyph],
    ) -> Option<Vec<bool>> {
        let (cert, ct_font) = self.fonts.face_cert(font_id);
        if matches!(cert.safety, FaceSafety::Unsafe) {
            return None;
        }
        // Build distinct logical cluster ranges `(byte, glyph_start, glyph_end)`
        // matching `CachedRun::build` 1-to-1 for LTR monotone clusters.
        self.scratch.clusters.clear();
        for (gi, g) in glyphs.iter().enumerate() {
            let byte = g.cluster as usize;
            if let Some(last) = self.scratch.clusters.last_mut().filter(|c| c.0 == byte) {
                last.2 = gi + 1;
            } else {
                self.scratch.clusters.push((byte, gi, gi + 1));
            }
        }
        let n_clusters = self.scratch.clusters.len();
        if n_clusters < 2 {
            return None;
        }
        // Pass 1: filter table-safe candidate boundaries and batch all uncached
        // glyph IDs for one `CTFontGetBoundingRectsForGlyphs` call.
        self.scratch.candidates.clear();
        self.scratch.overhang_batch.clear();
        for i in 1..n_clusters {
            let (prev_byte, prev_g0, prev_g1) = self.scratch.clusters[i - 1];
            let (cur_byte, cur_g0, cur_g1) = self.scratch.clusters[i];
            let next_byte = self.scratch.clusters.get(i + 1).map_or(target.end, |c| c.0);
            if cur_g1 - cur_g0 != 1
                || prev_byte < target.start
                || cur_byte <= prev_byte
                || next_byte > target.end
            {
                continue;
            }
            let (Some(prev_slice), Some(cur_slice)) = (
                paragraph.get(prev_byte..cur_byte),
                paragraph.get(cur_byte..next_byte),
            ) else {
                continue;
            };
            let (Some(cur_ch), Ok(cur_gid)) = (
                single_scalar(cur_slice),
                CGGlyph::try_from(glyphs[cur_g0].id),
            ) else {
                continue;
            };
            let table_safe = if is_safe_thai_base(cur_ch) {
                // A clean Thai base blocks lookups even after combining marks.
                // Leading vowels and negative advances cannot use that proof.
                prev_slice
                    .chars()
                    .all(|c| matches!(c as u32, 0x0E01..=0x0E3A | 0x0E45..=0x0E4E))
                    && glyphs[prev_g0..prev_g1].iter().all(|g| g.advance >= 0.0)
                    && cert.is_clean_base_barrier(cur_gid)
            } else if prev_g1 - prev_g0 == 1 {
                match (
                    single_scalar(prev_slice),
                    CGGlyph::try_from(glyphs[prev_g0].id),
                ) {
                    (Some(prev_ch), Ok(prev_gid)) => {
                        is_safe_pair(cert, prev_ch, prev_gid, cur_ch, cur_gid)
                            || (prev_ch == '-'
                                && !matches!(cur_ch, '-' | ' ')
                                && is_safe_space_neighbor(cur_ch)
                                && cert.is_hyphen_right_safe(prev_gid, cur_gid))
                    }
                    _ => false,
                }
            } else {
                false
            };
            if !table_safe {
                continue;
            }
            self.scratch.candidates.push((i, cur_gid));
            if cert.cached_zero_left_overhang(cur_gid).is_none() {
                self.scratch.overhang_batch.push(cur_gid);
            }
        }
        if self.scratch.candidates.is_empty() {
            return None;
        }
        if !self.scratch.overhang_batch.is_empty() {
            self.scratch.overhang_batch.sort_unstable();
            self.scratch.overhang_batch.dedup();
            cert.ensure_left_overhangs(ct_font, &self.scratch.overhang_batch);
        }
        let mut unsafe_bits = vec![true; n_clusters];
        let mut any_safe = false;
        for &(i, cur_gid) in &self.scratch.candidates {
            if cert.cached_zero_left_overhang(cur_gid) == Some(true) {
                (unsafe_bits[i], any_safe) = (false, true);
            }
        }
        any_safe.then_some(unsafe_bits)
    }
}

// Core Text sets trailing RTL whitespace before the start of the line.
/// Runs follow one another in visual order. The first glyph carries any
/// difference between the run width and the sum of its glyph advances.
pub(crate) fn run_pen(
    width: f64,
    advances: &[CGSize],
    positions: &[CGPoint],
    next: &mut Option<f64>,
) -> (f64, f64) {
    let diff = width - advances.iter().map(|a| a.width).sum::<f64>();
    let lead = if diff.abs() <= 1e-3 { 0. } else { diff };
    let start = next.unwrap_or_else(|| {
        let first = advances.iter().position(|a| a.width != 0.).unwrap_or(0);
        positions.get(first).map_or(0., |p| p.x - lead)
    });
    *next = Some(start + width);
    (start, lead)
}

/// Core Text reports a reordered cluster's glyphs with their own string
/// indices. The boundary's clusters run one way, so each glyph takes the
/// least index of the glyphs it cannot be separated from.
pub(crate) fn monotone<T>(glyphs: &mut [T], rtl: bool, cluster: impl Fn(&mut T) -> &mut u32) {
    if rtl {
        for i in 1..glyphs.len() {
            let least = (*cluster(&mut glyphs[i])).min(*cluster(&mut glyphs[i - 1]));
            *cluster(&mut glyphs[i]) = least;
        }
    } else {
        for i in (1..glyphs.len()).rev() {
            let least = (*cluster(&mut glyphs[i - 1])).min(*cluster(&mut glyphs[i]));
            *cluster(&mut glyphs[i - 1]) = least;
        }
    }
}
