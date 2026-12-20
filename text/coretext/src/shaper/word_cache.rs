//! Session cache for exact isolated runs and certified words
//! (`LLP 1186.003` D3, `P12`).
//!
//! Caches intact space-delimited words shaped by Core Text on faces whose
//! OpenType tables prove `U+0020` (`space_gid`) is untouched by all
//! non-explicit-pair multi-glyph lookups, and only when each word's edge
//! clusters are single-glyph, single-scalar, space-pair-safe, and free of
//! negative left-sidebearing overhang.
use super::*;

/// Maximum total entries retained across all faces in one session.
pub(super) const MAX_WORD_CACHE_ENTRIES: usize = 4096;
/// Maximum total cached glyphs retained across all `word_cache` entries.
pub(super) const MAX_WORD_CACHE_GLYPHS: usize = 12_288;
/// Maximum UTF-8 byte length of a single cached word for multi-word assembly.
pub(super) const MAX_CACHED_WORD_BYTES: usize = 64;
/// Maximum UTF-8 byte length of a cached exact isolated run.
pub(super) const MAX_ISOLATED_RUN_BYTES: usize = 160;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct WordCacheKey {
    pub(super) font: FontId,
    pub(super) lang: Lang,
    pub(super) level: BidiLevel,
    pub(super) features: FeatureSetId,
}

impl WordCacheKey {
    #[inline]
    pub(super) fn from_req(req: &ShapeRequest<'_>) -> Self {
        Self {
            font: req.font,
            lang: req.lang,
            level: req.level,
            features: req.features,
        }
    }
}

#[derive(Clone)]
pub(super) struct CachedWord {
    /// Glyphs with cluster byte offsets relative to word start (`0..word.len()`).
    pub(super) glyphs: Box<[Glyph]>,
    /// Distinct logical cluster count inside this word.
    pub(super) cluster_count: u16,
    /// Optional safe interior logical cluster indices (`1..cluster_count`, e.g.
    /// after an ASCII hyphen). Empty for almost all words (zero heap allocation).
    pub(super) safe_interior_clusters: Box<[u16]>,
    /// `true` iff this word is OpenType-certified for multi-word LTR assembly
    /// across ASCII `' '` boundaries; `false` restricts hits strictly to exact
    /// isolated `shape()` calls (`target == context`).
    pub(super) concat_safe: bool,
}

type WordBuckets = FastHashMap<WordCacheKey, FastHashMap<Box<str>, CachedWord>>;

#[derive(Default)]
pub(super) struct WordCache {
    buckets: [WordBuckets; 2],
    /// Words that previously failed edge certification (e.g. negative left
    /// sidebearing on `'j'`/`'f'`), preventing repeated failed batch shaping.
    uncertifiable: FastHashMap<WordCacheKey, FastHashSet<Box<str>>>,
    entries: [usize; 2],
    glyphs: [usize; 2],
    uncertifiable_entries: usize,
    total_glyphs: usize,
}

impl WordCache {
    #[inline]
    pub(super) fn get(&self, key: &WordCacheKey, word: &str) -> Option<&CachedWord> {
        self.buckets.iter().find_map(|g| g.get(key)?.get(word))
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        self.entries[0] + self.entries[1] + self.uncertifiable_entries
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    fn rotate(&mut self) {
        self.buckets.swap(0, 1);
        self.buckets[0] = FastHashMap::default();
        self.entries = [0, self.entries[0]];
        self.glyphs = [0, self.glyphs[0]];
        self.total_glyphs = self.glyphs[1];
    }

    fn promote(&mut self, key: &WordCacheKey, word: &str) {
        let Some((k, v)) = self.buckets[1]
            .get_mut(key)
            .and_then(|b| b.remove_entry(word))
        else {
            return;
        };
        let n = v.glyphs.len();
        self.entries[0] += 1;
        self.entries[1] -= 1;
        self.glyphs[0] += n;
        self.glyphs[1] -= n;
        self.buckets[0].entry(*key).or_default().insert(k, v);
    }

    pub(super) fn mark_uncertifiable(&mut self, key: WordCacheKey, word: &str) {
        if self.len() >= MAX_WORD_CACHE_ENTRIES
            || word.is_empty()
            || word.len() > MAX_CACHED_WORD_BYTES
        {
            return;
        }
        let set = self.uncertifiable.entry(key).or_default();
        if !set.contains(word) {
            self.uncertifiable_entries += 1;
            set.insert(Box::from(word));
        }
    }

    pub(super) fn insert(&mut self, key: WordCacheKey, word: &str, entry: CachedWord) {
        let glyphs = entry.glyphs.len();
        if word.is_empty() || word.len() > MAX_ISOLATED_RUN_BYTES || glyphs > MAX_WORD_CACHE_GLYPHS
        {
            return;
        }
        self.promote(&key, word);
        if let Some(existing) = self.buckets[0].get_mut(&key).and_then(|b| b.get_mut(word)) {
            let total = self.total_glyphs - existing.glyphs.len() + glyphs;
            if !existing.concat_safe && entry.concat_safe && total <= MAX_WORD_CACHE_GLYPHS {
                self.glyphs[0] = self.glyphs[0] - existing.glyphs.len() + glyphs;
                self.total_glyphs = total;
                *existing = entry;
            }
            return;
        }
        const HALF_ENTRIES: usize = MAX_WORD_CACHE_ENTRIES / 2;
        const HALF_GLYPHS: usize = MAX_WORD_CACHE_GLYPHS / 2;
        if self.len() >= MAX_WORD_CACHE_ENTRIES
            || self.total_glyphs + glyphs > MAX_WORD_CACHE_GLYPHS
        {
            self.uncertifiable = FastHashMap::default();
            self.uncertifiable_entries = 0;
            if self.entries[0] >= MAX_WORD_CACHE_ENTRIES
                || self.glyphs[0] + glyphs > MAX_WORD_CACHE_GLYPHS
            {
                self.clear();
            } else {
                self.rotate();
            }
        } else if self.entries[1] == 0
            && self.entries[0] > 0
            && (self.entries[0] >= HALF_ENTRIES || self.glyphs[0] >= HALF_GLYPHS)
            && self.glyphs[0] <= HALF_GLYPHS + MAX_ISOLATED_RUN_BYTES
        {
            self.rotate();
        }
        self.buckets[0]
            .entry(key)
            .or_default()
            .insert(Box::from(word), entry);
        self.entries[0] += 1;
        self.glyphs[0] += glyphs;
        self.total_glyphs += glyphs;
    }
}

fn shifted_glyphs(glyphs: &[Glyph], delta: u32, add: bool) -> Box<[Glyph]> {
    glyphs
        .iter()
        .map(|g| Glyph {
            cluster: if add {
                g.cluster + delta
            } else {
                g.cluster.saturating_sub(delta)
            },
            ..*g
        })
        .collect()
}

/// Counts distinct logical clusters for a monotone glyph slice (LTR or RTL).
pub(super) fn count_clusters(glyphs: &[Glyph]) -> usize {
    glyphs
        .iter()
        .fold((0usize, u32::MAX), |(n, prev), g| {
            (n + usize::from(g.cluster != prev), g.cluster)
        })
        .0
}

/// Builds `CachedWord::safe_interior_clusters` from an LTR `safety_bits` slice.
pub(super) fn extract_safe_interior(safety_bits: Option<&[bool]>) -> Box<[u16]> {
    safety_bits
        .map(|bits| {
            bits.iter()
                .enumerate()
                .skip(1)
                .filter(|(_, &blocked)| !blocked)
                .filter_map(|(i, _)| u16::try_from(i).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// Reconstructs `unsafe_to_break` / `unsafe_to_concat` for a single cached word.
pub(super) fn single_word_safety(word: &CachedWord) -> Option<Vec<bool>> {
    if word.safe_interior_clusters.is_empty() || word.cluster_count < 2 {
        return None;
    }
    let mut bits = vec![true; word.cluster_count as usize];
    for &idx in word.safe_interior_clusters.iter() {
        if let Some(slot) = bits.get_mut(idx as usize) {
            *slot = false;
        }
    }
    Some(bits)
}

impl CoreTextShaper {
    /// Returns an exact isolated run (`target == context`, up to
    /// `MAX_ISOLATED_RUN_BYTES`) directly from `word_cache` when cached.
    pub(super) fn try_shape_isolated_run(&mut self, req: &ShapeRequest<'_>) -> Option<ShapedRun> {
        let slice = &req.paragraph[req.target.clone()];
        if slice.is_empty() || slice.len() > MAX_ISOLATED_RUN_BYTES {
            return None;
        }
        let key = WordCacheKey::from_req(req);
        self.word_cache.promote(&key, slice);
        let cached = self.word_cache.get(&key, slice)?;
        let target_start = req.target.start as u32;
        let glyphs = shifted_glyphs(&cached.glyphs, target_start, true);
        let safety_bits = single_word_safety(cached);
        Some(ShapedRun {
            glyphs,
            font: req.font,
            unsafe_to_break: safety_bits.clone(),
            unsafe_to_concat: safety_bits,
        })
    }

    #[inline]
    fn valid_space_glyph(run: &ShapedRun, font: FontId, sp_gid: CGGlyph) -> Option<Glyph> {
        let [g] = run.glyphs.as_ref() else {
            return None;
        };
        (run.font == font
            && g.id == u32::from(sp_gid)
            && g.x_offset == 0.0
            && g.y_offset == 0.0
            && g.advance >= 0.0)
            .then_some(*g)
    }

    /// Ensures the isolated ASCII `' '` glyph for `key` is shaped and verified
    /// against `sp_gid`, returning the cached `Glyph` template (`cluster = 0`).
    fn verified_space_glyph(&mut self, key: WordCacheKey, sp_gid: CGGlyph) -> Option<Glyph> {
        let sc_key = (key.font, key.lang, key.level, key.features, ' ');
        if let Some(cached) = self.single_char_cache.get(&sc_key) {
            return Self::valid_space_glyph(cached, key.font, sp_gid);
        }
        let sp_req = ShapeRequest {
            paragraph: " ",
            shared: None,
            context: 0..1,
            target: 0..1,
            font: key.font,
            features: key.features,
            level: key.level,
            script: exact_layout::Script(0),
            lang: key.lang,
        };
        let shaped = self.shape(&sp_req);
        Self::valid_space_glyph(&shaped, key.font, sp_gid)
    }

    /// Attempts to assemble an isolated multi-word LTR run (`target == context`,
    /// `level == 0`) from certified words in `word_cache`, batch-shaping only the
    /// unseen unique words in one `CTLine` call on partial hits (`>= 25%` cached).
    pub(super) fn try_shape_ltr_words(&mut self, req: &ShapeRequest<'_>) -> Option<ShapedRun> {
        let slice = &req.paragraph[req.target.clone()];
        if slice.len() > MAX_FALLBACK_WINDOW_BYTES || !slice.as_bytes().contains(&b' ') {
            return None;
        }
        let key = WordCacheKey::from_req(req);
        if self.word_cache.buckets[0].get(&key).is_none()
            && self.word_cache.buckets[1].get(&key).is_none()
        {
            return None;
        }
        let (sp_gid, sp_zero_overhang, sp_self_safe) = {
            let (cert, ct_font) = self.fonts.face_cert(req.font);
            let sp_gid = cert.opentype_safe_space_gid()?;
            let zero_oh = cert.has_zero_left_overhang(ct_font, sp_gid);
            let self_safe = cert.is_space_pair_safe(sp_gid, sp_gid, true);
            (sp_gid, zero_oh, self_safe)
        };
        if !sp_zero_overhang {
            return None;
        }

        // Keep the first 128 parts on the stack; spill only if a full-hit run exceeds 128 parts.
        let (bytes, target_start) = (slice.as_bytes(), req.target.start as u32);
        let (mut inline_parts, mut inline_len, mut spilled) =
            ([(0u32, None); 128], 0usize, Vec::new());
        let (mut total_glyphs, mut total_clusters, mut hits, mut misses) = (0, 0, 0, 0);
        let (mut has_double_space, mut any_cold_hit, mut unseen, mut unseen_set) =
            (false, false, Vec::new(), None);
        let all_hit_run: Option<ShapedRun> = {
            let [hot, cold] = [
                self.word_cache.buckets[0].get(&key),
                self.word_cache.buckets[1].get(&key),
            ];
            let bad = self.word_cache.uncertifiable.get(&key);
            let mut i = 0usize;
            while i < bytes.len() {
                let (part_off, part_word, glyphs_n, clusters_n) = if bytes[i] == b' ' {
                    has_double_space |= i > 0 && bytes[i - 1] == b' ';
                    let off = i as u32;
                    i += 1;
                    (off, None, 1, 1)
                } else {
                    let ws = i;
                    while i < bytes.len() && bytes[i] != b' ' {
                        i += 1;
                    }
                    if i - ws > MAX_CACHED_WORD_BYTES {
                        return None;
                    }
                    let word = &slice[ws..i];
                    let (first_ch, last_ch) = (word.chars().next()?, word.chars().next_back()?);
                    if !is_safe_space_neighbor(first_ch) || !is_safe_space_neighbor(last_ch) {
                        return None;
                    }
                    let hit = hot
                        .and_then(|b| b.get(word))
                        .or_else(|| {
                            let w = cold?.get(word)?;
                            any_cold_hit = true;
                            Some(w)
                        })
                        .filter(|w| w.concat_safe);
                    if let Some(cached) = hit {
                        hits += 1;
                        (
                            ws as u32,
                            Some(cached),
                            cached.glyphs.len(),
                            cached.cluster_count as usize,
                        )
                    } else {
                        if bad.is_some_and(|s| s.contains(word)) {
                            return None;
                        }
                        misses += 1;
                        record_unique(&mut unseen, &mut unseen_set, word);
                        continue;
                    }
                };
                if misses == 0 {
                    total_glyphs += glyphs_n;
                    total_clusters += clusters_n;
                    if !spilled.is_empty() {
                        spilled.push((part_off, part_word));
                    } else if inline_len < inline_parts.len() {
                        inline_parts[inline_len] = (part_off, part_word);
                        inline_len += 1;
                    } else {
                        spilled.extend_from_slice(&inline_parts);
                        spilled.push((part_off, part_word));
                    }
                }
            }
            if (has_double_space && !sp_self_safe) || hits == 0 {
                return None;
            }
            let sc_key = (key.font, key.lang, key.level, key.features, ' ');
            (misses == 0)
                .then(|| self.single_char_cache.get(&sc_key))
                .flatten()
                .and_then(|c| Self::valid_space_glyph(c, key.font, sp_gid))
                .map(|sp| {
                    let parts = if spilled.is_empty() {
                        &inline_parts[..inline_len]
                    } else {
                        &spilled
                    };
                    assemble_parts(
                        parts,
                        total_glyphs,
                        total_clusters,
                        target_start,
                        sp,
                        req.font,
                    )
                })
        };
        if any_cold_hit {
            slice
                .split(' ')
                .for_each(|w| self.word_cache.promote(&key, w));
        }
        if let Some(assembled) = all_hit_run {
            return Some(assembled);
        }
        // Only pay for a partial synthetic batch when cache hits eliminate at
        // least 25% of the paragraph's words.
        if misses > 0 && hits * 4 < (hits + misses) {
            return None;
        }
        // Bail out cleanly if inserting unseen words would trigger a cache clear
        // and evict the words we just hit in Pass 1.
        if self.word_cache.len() + unseen.len() > MAX_WORD_CACHE_ENTRIES {
            return None;
        }

        let sp_glyph = self.verified_space_glyph(key, sp_gid)?;

        if !unseen.is_empty() {
            let batch_str = unseen.join(" ");
            self.scratch.utf16.fill(&batch_str);
            let cf_str = CfString::new(&self.scratch.utf16.units);
            let string =
                CfAttributedString::new(&cf_str, self.fonts.attributes(req.font, req.lang));
            let line = if batch_str.is_ascii() {
                CtLine::from_attributed(&string)
            } else {
                let range = CFRange {
                    location: 0,
                    length: self.scratch.utf16.units.len() as CFIndex,
                };
                CtTypesetter::with_options(&string, self.options_for(Some(0))).line(range, 0.)?
            };
            let glyph_runs = line.glyph_runs();
            let [run] = glyph_runs.as_slice() else {
                return None;
            };
            let ct_font = run.font()?;
            if run.rtl() || self.fonts.intern(&ct_font) != req.font {
                return None;
            }
            let cap = MAX_WORD_CACHE_GLYPHS.saturating_sub(self.word_cache.total_glyphs);
            let mut batch_glyphs = self.extract_clean_run_glyphs(run, Some(cap))?;
            monotone(&mut batch_glyphs, false, |g| &mut g.cluster);
            let batch_safety = if batch_glyphs.len() > 1 {
                self.certify_ltr_boundaries(
                    req.font,
                    &batch_str,
                    &(0..batch_str.len()),
                    &batch_glyphs,
                )
            } else {
                None
            };
            let all_ok = self.harvest_ltr_words_from_run(
                key,
                sp_gid,
                &batch_str,
                0,
                &batch_glyphs,
                batch_safety.as_deref(),
            );
            self.scratch.trim_oversized();
            if !all_ok {
                return None;
            }
        }

        // A batch or uncached space glyph needs a second pass.
        let mut parts: Vec<(u32, Option<&CachedWord>)> = Vec::with_capacity((hits + misses) * 2);
        let (mut total_glyphs, mut total_clusters, mut i) = (0usize, 0usize, 0usize);
        while i < bytes.len() {
            if bytes[i] == b' ' {
                total_glyphs += 1;
                total_clusters += 1;
                parts.push((i as u32, None));
                i += 1;
                continue;
            }
            let ws = i;
            while i < bytes.len() && bytes[i] != b' ' {
                i += 1;
            }
            let cached = self
                .word_cache
                .get(&key, &slice[ws..i])
                .filter(|w| w.concat_safe)?;
            total_glyphs += cached.glyphs.len();
            total_clusters += cached.cluster_count as usize;
            parts.push((ws as u32, Some(cached)));
        }
        Some(assemble_parts(
            &parts,
            total_glyphs,
            total_clusters,
            target_start,
            sp_glyph,
            req.font,
        ))
    }

    /// Scans an already-shaped single-clean LTR `CTRun` and inserts every
    /// certified space-delimited word into `word_cache`.
    ///
    /// Returns `true` iff every non-space word in `slice` certified cleanly.
    pub(super) fn harvest_ltr_words_from_run(
        &mut self,
        key: WordCacheKey,
        sp_gid: CGGlyph,
        slice: &str,
        base_offset: usize,
        glyphs: &[Glyph],
        safety_bits: Option<&[bool]>,
    ) -> bool {
        if glyphs.is_empty() || slice.is_empty() || slice.len() > MAX_FALLBACK_WINDOW_BYTES {
            return false;
        }
        let bytes = slice.as_bytes();
        let mut all_certified = true;
        let (mut g_idx, mut c_idx, mut prev_cluster_seen, mut i) =
            (0usize, 0usize, u32::MAX, 0usize);
        let step_one = |g_idx: &mut usize, c_idx: &mut usize, prev: &mut u32| {
            let cl = glyphs[*g_idx].cluster;
            if cl != *prev {
                *c_idx += 1;
                *prev = cl;
            }
            *g_idx += 1;
        };

        while i < bytes.len() {
            if bytes[i] == b' ' {
                let sp_byte = (base_offset + i) as u32;
                while g_idx < glyphs.len() && glyphs[g_idx].cluster < sp_byte {
                    step_one(&mut g_idx, &mut c_idx, &mut prev_cluster_seen);
                }
                if g_idx >= glyphs.len()
                    || glyphs[g_idx].cluster != sp_byte
                    || glyphs[g_idx].id != u32::from(sp_gid)
                {
                    return false;
                }
                step_one(&mut g_idx, &mut c_idx, &mut prev_cluster_seen);
                i += 1;
                continue;
            }
            let ws = i;
            while i < bytes.len() && bytes[i] != b' ' {
                i += 1;
            }
            let we = i;
            let abs_ws = (base_offset + ws) as u32;
            let abs_we = (base_offset + we) as u32;
            while g_idx < glyphs.len() && glyphs[g_idx].cluster < abs_ws {
                step_one(&mut g_idx, &mut c_idx, &mut prev_cluster_seen);
            }
            let (g0, word_c0) = (g_idx, c_idx);
            while g_idx < glyphs.len() && glyphs[g_idx].cluster < abs_we {
                step_one(&mut g_idx, &mut c_idx, &mut prev_cluster_seen);
            }
            let (g1, word_c_count) = (g_idx, c_idx - word_c0);
            let word = &slice[ws..we];
            if we - ws > MAX_CACHED_WORD_BYTES || g0 == g1 || word_c_count == 0 {
                all_certified = false;
                continue;
            }
            if self
                .word_cache
                .get(&key, word)
                .is_some_and(|w| w.concat_safe)
            {
                continue;
            }
            // Verify surrounding glyphs are `sp_gid` and edge clusters are
            // single-glyph, single-scalar, space-pair-safe, zero-left-overhang.
            let edges_ok = (|| -> Option<bool> {
                let sp = u32::from(sp_gid);
                let (first_g, last_g) = (glyphs[g0], glyphs[g1 - 1]);
                let (first_ch, last_ch) = (word.chars().next()?, word.chars().next_back()?);
                if (g0 > 0 && glyphs[g0 - 1].id != sp)
                    || (g1 < glyphs.len() && glyphs[g1].id != sp)
                    || first_g.cluster != abs_ws
                    || first_g.advance < 0.0
                    || first_g.x_offset != 0.0
                    || !is_safe_space_neighbor(first_ch)
                    || !is_safe_space_neighbor(last_ch)
                {
                    return Some(false);
                }
                let first_ok = if g0 + 1 < g1 {
                    glyphs[g0 + 1].cluster == abs_ws + first_ch.len_utf8() as u32
                } else {
                    first_ch.len_utf8() == word.len()
                };
                let last_ok = last_g.cluster == abs_we - last_ch.len_utf8() as u32
                    && (g1 - g0 < 2 || glyphs[g1 - 2].cluster != last_g.cluster);
                if !first_ok || !last_ok {
                    return Some(false);
                }
                let (first_gid, last_gid) = (
                    CGGlyph::try_from(first_g.id).ok()?,
                    CGGlyph::try_from(last_g.id).ok()?,
                );
                let (cert, ct_font) = self.fonts.face_cert(key.font);
                Some(
                    cert.is_space_pair_safe(sp_gid, first_gid, false)
                        && cert.is_space_pair_safe(last_gid, sp_gid, true)
                        && cert.has_zero_left_overhang(ct_font, first_gid),
                )
            })()
            .unwrap_or(false);
            if !edges_ok {
                self.word_cache.mark_uncertifiable(key, word);
                all_certified = false;
                continue;
            }
            let Ok(cluster_count) = u16::try_from(word_c_count) else {
                all_certified = false;
                continue;
            };
            let copy = shifted_glyphs(&glyphs[g0..g1], abs_ws, false);
            let safe_interior = if let Some(bits) = safety_bits {
                (1..word_c_count)
                    .filter(|&rel| bits.get(word_c0 + rel) == Some(&false))
                    .map(|rel| rel as u16)
                    .collect()
            } else {
                Box::default()
            };
            self.word_cache.insert(
                key,
                word,
                CachedWord {
                    glyphs: copy,
                    cluster_count,
                    safe_interior_clusters: safe_interior,
                    concat_safe: true,
                },
            );
        }
        all_certified && g_idx == glyphs.len()
    }

    /// Caches an exact isolated `shape()` result (`target == context`) strictly
    /// for exact isolated hits (`concat_safe = false`).
    pub(super) fn insert_isolated_run(&mut self, req: &ShapeRequest<'_>, shaped: &ShapedRun) {
        if shaped.font != req.font || shaped.glyphs.is_empty() {
            return;
        }
        let slice = &req.paragraph[req.target.clone()];
        if slice.is_empty() || slice.len() > MAX_ISOLATED_RUN_BYTES {
            return;
        }
        let key = WordCacheKey::from_req(req);
        if self.word_cache.get(&key, slice).is_some() {
            return;
        }
        let Ok(cluster_count) = u16::try_from(count_clusters(&shaped.glyphs)) else {
            return;
        };
        let target_start = req.target.start as u32;
        let copy = shifted_glyphs(&shaped.glyphs, target_start, false);
        let safe_interior = extract_safe_interior(shaped.unsafe_to_break.as_deref());
        self.word_cache.insert(
            key,
            slice,
            CachedWord {
                glyphs: copy,
                cluster_count,
                safe_interior_clusters: safe_interior,
                concat_safe: false,
            },
        );
    }

    /// Attempts to resolve and shape space-separated single-script prose (e.g.
    /// Korean, Arabic, Hebrew, Devanagari) using learned cascade faces + `cmap`
    /// verification and `word_cache`, shaping only unseen unique words in ONE
    /// Core Text `CTLine` call (or zero Core Text calls on full cache hits).
    pub(super) fn try_coalesced_fallback(
        &mut self,
        text: &str,
        requested: FontId,
        lang: Lang,
        features: FeatureSetId,
    ) -> Option<Vec<(Range<usize>, FontId)>> {
        if text.len() > MAX_FALLBACK_WINDOW_BYTES {
            return None;
        }
        let req_mask = self.fonts.ascii_cmap_mask(requested)?;
        let char_map = self.cascade_chars.get(&(requested, lang));

        let mut out: Vec<(Range<usize>, FontId)> = Vec::new();
        let mut fb_font: Option<FontId> = None;
        let mut fb_runs = 0usize;
        let mut inferred_rtl: Option<bool> = None;
        let mut has_non_ascii_requested = false;
        for (byte, ch) in text.char_indices() {
            let end = byte + ch.len_utf8();
            let font = if ch.is_ascii() {
                let b = ch as u8;
                if !(0x20..=0x7E).contains(&b)
                    || (req_mask[(b as usize) >> 6] & (1u64 << ((b as usize) & 63))) == 0
                {
                    return None;
                }
                requested
            } else if is_western_typography_punct(ch) && self.fonts.covers_char(requested, ch) {
                has_non_ascii_requested = true;
                requested
            } else {
                if !is_coalescable_script_char(ch) {
                    return None;
                }
                let f = if let Some(exact) = char_map.and_then(|m| m.get(&ch).copied()) {
                    exact
                } else {
                    let sg = coalesce_script_core(ch)?;
                    let learned_f = (*self.cascade_scripts.get(&(requested, lang, sg))?)?;
                    if self.fonts.covers_char(requested, ch)
                        || !self.fonts.covers_char(learned_f, ch)
                    {
                        return None;
                    }
                    learned_f
                };
                if f == requested || fb_font.is_some_and(|prev| prev != f) {
                    return None;
                }
                let ch_rtl = matches!(ch as u32, 0x0591..=0x05F4 | 0x0600..=0x06FF);
                if inferred_rtl.is_some_and(|prev| prev != ch_rtl) {
                    return None;
                }
                inferred_rtl = Some(ch_rtl);
                fb_font = Some(f);
                f
            };
            match out.last_mut() {
                Some(last) if last.1 == font => last.0.end = end,
                _ => {
                    if font != requested {
                        fb_runs += 1;
                    }
                    out.push((byte..end, font));
                }
            }
        }
        if fb_runs < 2 {
            return None;
        }
        let fb_font = fb_font?;
        let rtl_hint = inferred_rtl?;

        // Prove the fallback face is inspectable OpenType with an untouched space glyph.
        let sp_gid = {
            let (cert, _) = self.fonts.face_cert(fb_font);
            cert.opentype_safe_space_gid()?
        };

        // Check `word_cache` first: if all `fb_font` words are cached, skip Core Text
        // completely (0 CTLine calls); if partially cached, shape only unique misses.
        let cache_key = WordCacheKey {
            font: fb_font,
            lang,
            level: BidiLevel(if rtl_hint { 1 } else { 0 }),
            features,
        };
        let mut missing_words: Vec<&str> = Vec::new();
        let mut missing_set: Option<FastHashSet<&str>> = None;
        for (r, f) in &out {
            if *f == fb_font {
                let w = &text[r.clone()];
                if self.word_cache.get(&cache_key, w).is_none() {
                    record_unique(&mut missing_words, &mut missing_set, w);
                }
            }
        }
        if missing_words.is_empty() {
            return Some(out);
        }

        // Build the compact batch buffer (either only unique unseen words on a
        // partial hit, or the full `fb_font` span with ASCII replaced by `' '`).
        let mut batch_storage = String::new();
        let mut word_ranges: Vec<(Range<usize>, Range<usize>)> =
            Vec::with_capacity(missing_words.len());
        let (batch_text, is_partial): (&str, bool) = if missing_words.len() < fb_runs
            && self.word_cache.len() + missing_words.len() < MAX_WORD_CACHE_ENTRIES
        {
            let cap: usize = missing_words.iter().map(|w| w.len() + 1).sum();
            batch_storage.reserve(cap);
            for (idx, w) in missing_words.iter().enumerate() {
                if idx > 0 {
                    batch_storage.push(' ');
                }
                let start = batch_storage.len();
                batch_storage.push_str(w);
                let end = batch_storage.len();
                word_ranges.push((start..end, start..end));
            }
            self.scratch.utf16.fill(&batch_storage);
            (&batch_storage, true)
        } else {
            let span_start = out.iter().find(|r| r.1 == fb_font)?.0.start;
            let span_end = out.iter().rfind(|r| r.1 == fb_font)?.0.end;
            self.scratch.utf16.fill(&text[span_start..span_end]);
            for u in &mut self.scratch.utf16.units {
                if *u < 0x80 || (has_non_ascii_requested && (0x2010..=0x2027).contains(u)) {
                    *u = 0x20;
                }
            }
            for (r, f) in &out {
                if *f == fb_font {
                    word_ranges.push(((r.start - span_start)..(r.end - span_start), r.clone()));
                }
            }
            (&text[span_start..span_end], false)
        };

        let cf_str = CfString::new(&self.scratch.utf16.units);
        let string = CfAttributedString::new(&cf_str, self.fonts.attributes(fb_font, lang));
        let line = CtLine::from_attributed(&string);
        let glyph_runs = line.glyph_runs();
        let [run] = glyph_runs.as_slice() else {
            return None;
        };
        let ct_font = run.font()?;
        let rtl = run.rtl();
        if self.fonts.intern(&ct_font) != fb_font || rtl != rtl_hint {
            return None;
        }
        let all_glyphs = self.extract_clean_run_glyphs(run, None)?;

        // Partition the single CTRun into certified per-word entries, verifying
        // every separator glyph is `sp_gid` with zero pair interaction.
        let mut extracted: Vec<(Range<usize>, Range<usize>, Vec<Glyph>, bool)> =
            Vec::with_capacity(word_ranges.len());
        let mut g_idx = 0usize;
        {
            let (cert, ct_font) = self.fonts.face_cert(fb_font);
            let sp = u32::from(sp_gid);
            let mut step_range =
                |b_os: usize,
                 b_oe: usize,
                 orig: Range<usize>|
                 -> Option<Option<(Range<usize>, Range<usize>, Vec<Glyph>, bool)>> {
                    while g_idx < all_glyphs.len() {
                        let c = all_glyphs[g_idx].cluster as usize;
                        if c >= b_os && c < b_oe {
                            break;
                        }
                        if all_glyphs[g_idx].id != sp {
                            return None;
                        }
                        g_idx += 1;
                    }
                    let word_g0 = g_idx;
                    while g_idx < all_glyphs.len()
                        && (b_os..b_oe).contains(&(all_glyphs[g_idx].cluster as usize))
                    {
                        g_idx += 1;
                    }
                    let word_g1 = g_idx;
                    if word_g0 == word_g1
                        || (word_g0 > 0 && all_glyphs[word_g0 - 1].id != sp)
                        || (word_g1 < all_glyphs.len() && all_glyphs[word_g1].id != sp)
                    {
                        return None;
                    }
                    let word_str = &batch_text[b_os..b_oe];
                    let rtl_ends_with_mark = rtl
                        && word_str.chars().next_back().is_some_and(|c| {
                            matches!(
                                c as u32,
                                0x0591..=0x05C7 | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06ED
                            )
                        });
                    if rtl_ends_with_mark || all_glyphs[word_g0].advance < 0.0 {
                        return Some(None);
                    }
                    let first_gid = CGGlyph::try_from(all_glyphs[word_g0].id).ok()?;
                    let space_both = |gid| {
                        cert.is_space_pair_safe(sp_gid, gid, false)
                            && cert.is_space_pair_safe(gid, sp_gid, true)
                    };
                    if (word_g0 > 0 && !space_both(first_gid))
                        || (word_g1 < all_glyphs.len()
                            && !space_both(CGGlyph::try_from(all_glyphs[word_g1 - 1].id).ok()?))
                    {
                        return Some(None);
                    }
                    let cache_eligible = word_str.len() <= MAX_CACHED_WORD_BYTES
                        && all_glyphs[word_g0].x_offset == 0.0
                        && (rtl || cert.has_zero_left_overhang(ct_font, first_gid));
                    let mut gs = shifted_glyphs(&all_glyphs[word_g0..word_g1], b_os as u32, false)
                        .into_vec();
                    monotone(&mut gs, rtl, |g| &mut g.cluster);
                    Some(Some((b_os..b_oe, orig, gs, cache_eligible)))
                };

            let count = word_ranges.len();
            for idx in 0..count {
                let (b_r, orig) = &word_ranges[if rtl { count - 1 - idx } else { idx }];
                if let Some(item) = step_range(b_r.start, b_r.end, orig.clone())? {
                    extracted.push(item);
                }
            }
            if rtl {
                extracted.reverse();
            }
        }
        if g_idx != all_glyphs.len() {
            return None;
        }

        // Insert certified words into `word_cache` (so subsequent paragraphs and
        // immediate `shape()` calls serve them in O(1)); keep non-cacheable
        // coalesced words in `fallback_windows` so nothing is re-shaped.
        if !is_partial && self.word_cache.len() + extracted.len() >= MAX_WORD_CACHE_ENTRIES {
            self.word_cache.clear();
        }
        let mut overflow_runs = Vec::new();
        for (b_r, orig, gs, cache_eligible) in extracted {
            let word_str = &batch_text[b_r.clone()];
            if cache_eligible {
                if let Ok(cluster_count) = u16::try_from(count_clusters(&gs)) {
                    let is_hangul = !rtl
                        && word_str
                            .chars()
                            .next()
                            .is_some_and(|c| (0xAC00..=0xD7A3).contains(&(c as u32)));
                    let safety_bits = if is_hangul && gs.len() > 1 {
                        self.certify_ltr_boundaries(fb_font, word_str, &(0..word_str.len()), &gs)
                    } else {
                        None
                    };
                    let safe_interior = extract_safe_interior(safety_bits.as_deref());
                    self.word_cache.insert(
                        cache_key,
                        word_str,
                        CachedWord {
                            glyphs: gs.into_boxed_slice(),
                            cluster_count,
                            safe_interior_clusters: safe_interior,
                            concat_safe: false,
                        },
                    );
                    continue;
                }
            }
            overflow_runs.push(CachedFallbackRun {
                bytes: if is_partial { b_r } else { orig },
                font: fb_font,
                rtl,
                single_clean: !rtl,
                glyphs: Some(gs),
                sub_cursor: 0,
            });
        }
        if !overflow_runs.is_empty() {
            if self.fallback_windows.len() >= MAX_FALLBACK_WINDOWS {
                self.fallback_windows.pop_front();
            }
            self.fallback_windows.push_back(FallbackWindow {
                text: if is_partial {
                    batch_storage
                } else {
                    text.to_owned()
                },
                lang,
                features,
                remaining: overflow_runs.len(),
                runs: overflow_runs,
                cursor: 0,
            });
        }
        self.scratch.trim_oversized();
        Some(out)
    }

    fn extract_clean_run_glyphs(
        &mut self,
        run: &CtRun,
        max_glyphs: Option<usize>,
    ) -> Option<Vec<Glyph>> {
        let (clean, glyphs) = self.scratch.run_glyphs(run, 0, 0, &mut None);
        if !clean || max_glyphs.is_some_and(|cap| glyphs.len() > cap) {
            return None;
        }
        Some(glyphs.collect())
    }
}

fn assemble_parts(
    parts: &[(u32, Option<&CachedWord>)],
    total_glyphs: usize,
    total_clusters: usize,
    target_start: u32,
    sp_glyph: Glyph,
    font: FontId,
) -> ShapedRun {
    let mut glyphs = Vec::with_capacity(total_glyphs);
    let mut unsafe_bits = vec![true; total_clusters];
    let (mut any_safe, mut c_idx) = (false, 0usize);
    for &(offset, word) in parts {
        if c_idx > 0 {
            unsafe_bits[c_idx] = false;
            any_safe = true;
        }
        match word {
            None => {
                glyphs.push(Glyph {
                    cluster: target_start + offset,
                    ..sp_glyph
                });
                c_idx += 1;
            }
            Some(cached) => {
                let word_base = target_start + offset;
                glyphs.extend(cached.glyphs.iter().map(|g| Glyph {
                    cluster: g.cluster + word_base,
                    ..*g
                }));
                for &rel in cached.safe_interior_clusters.iter() {
                    unsafe_bits[c_idx + rel as usize] = false;
                    any_safe = true;
                }
                c_idx += cached.cluster_count as usize;
            }
        }
    }
    let safety_bits = (total_clusters > 1 && any_safe).then_some(unsafe_bits);
    ShapedRun {
        glyphs: glyphs.into_boxed_slice(),
        font,
        unsafe_to_break: safety_bits.clone(),
        unsafe_to_concat: safety_bits,
    }
}

/// Appends `word` to `list` if unseen, switching to a `FastHashSet` past 8 items.
#[inline]
fn record_unique<'a>(
    list: &mut Vec<&'a str>,
    set: &mut Option<FastHashSet<&'a str>>,
    word: &'a str,
) {
    let fresh = match set.as_mut() {
        Some(seen) => seen.insert(word),
        None if list.contains(&word) => false,
        None => {
            if list.len() == 8 {
                let mut seen: FastHashSet<&'a str> = list.iter().copied().collect();
                seen.insert(word);
                *set = Some(seen);
            }
            true
        }
    };
    if fresh {
        list.push(word);
    }
}

#[cfg(test)]
#[path = "word_cache_tests.rs"]
mod tests;
