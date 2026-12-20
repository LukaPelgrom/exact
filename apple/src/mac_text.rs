// A list replacement creates new measured leaves even for labels whose text and
// resolved metrics match a previous row. Keep short single-run answers in the
// window that owns the CoreText callback. LLP 1252 §7.
use exact_scene::text::{AxisOffer, Measurement, Paragraph, StyledPlatform};
use exact_scene::Metrics;
use std::cell::RefCell;

const BUCKETS: usize = 128;
const WAYS: usize = 8;
const MAX_BYTES: usize = 256;
const INLINE_BYTES: usize = 22;

pub(super) fn for_plan(
    platform: Box<dyn StyledPlatform>,
    plan: &exact_plan::Plan,
) -> Box<dyn StyledPlatform> {
    if const { super::LINKS.selection() & exact_core_plan::WINDOWS == 0 } {
        return platform;
    }
    if !crate::plan_has_list(plan) {
        return platform;
    }
    cached(platform)
}

fn cached(platform: Box<dyn StyledPlatform>) -> Box<Labels> {
    Box::new(Labels {
        platform,
        cache: RefCell::new(None),
    })
}

#[inline]
fn hash_key(text: &[u8], offer: u32, font_size: u32) -> u64 {
    let mut h = 0x517c_c1b7_2722_0a95u64 ^ ((u64::from(offer) << 32) | u64::from(font_size));
    h = (h ^ (text.len() as u64)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut chunks = text.chunks_exact(8);
    for chunk in chunks.by_ref() {
        let word = u64::from_le_bytes(chunk.try_into().unwrap());
        h = (h.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    for &b in chunks.remainder() {
        h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

enum LabelText {
    Inline { len: u8, bytes: [u8; INLINE_BYTES] },
    Heap(Box<str>),
}

const _: () = assert!(size_of::<LabelText>() == 24);

impl LabelText {
    #[inline]
    fn from_str(text: &str) -> Self {
        if text.len() <= INLINE_BYTES {
            let mut bytes = [0u8; INLINE_BYTES];
            bytes[..text.len()].copy_from_slice(text.as_bytes());
            Self::Inline {
                len: text.len() as u8,
                bytes,
            }
        } else {
            Self::Heap(text.into())
        }
    }

    #[inline]
    fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Inline { len, bytes } => &bytes[..usize::from(*len)],
            Self::Heap(s) => s.as_bytes(),
        }
    }
}

struct Entry {
    text: LabelText,
    width: AxisOffer,
    answer: Metrics,
    paragraph: u16,
}

struct ParagraphSlot {
    value: Paragraph,
    refs: u16,
}

#[derive(Clone, Copy, Default)]
struct Way {
    tag: u16,
    slot: u16,
}

struct Cache {
    buckets: [[Way; WAYS]; BUCKETS],
    lens: [u8; BUCKETS],
    slots: Vec<Entry>,
    paragraphs: Vec<ParagraphSlot>,
}

impl Cache {
    fn new() -> Self {
        Self {
            buckets: [[Way::default(); WAYS]; BUCKETS],
            lens: [0; BUCKETS],
            slots: Vec::new(),
            paragraphs: Vec::new(),
        }
    }

    fn intern_paragraph(&mut self, paragraph: Paragraph) -> u16 {
        let mut free = None;
        for (i, slot) in self.paragraphs.iter_mut().enumerate() {
            if slot.refs > 0 {
                if slot.value == paragraph {
                    slot.refs += 1;
                    return i as u16;
                }
            } else if free.is_none() {
                free = Some(i);
            }
        }
        let slot = ParagraphSlot {
            value: paragraph,
            refs: 1,
        };
        if let Some(i) = free {
            self.paragraphs[i] = slot;
            return i as u16;
        }
        self.paragraphs.push(slot);
        (self.paragraphs.len() - 1) as u16
    }

    #[inline]
    fn get(
        &mut self,
        index: usize,
        tag: u16,
        text: &[u8],
        width: AxisOffer,
        paragraph: &Paragraph,
    ) -> Option<Metrics> {
        let len = usize::from(self.lens[index]);
        let bucket = &mut self.buckets[index];
        for pos in 0..len {
            let way = bucket[pos];
            if way.tag != tag {
                continue;
            }
            let entry = &self.slots[usize::from(way.slot)];
            if entry.width == width
                && entry.text.as_bytes() == text
                && self.paragraphs[usize::from(entry.paragraph)].value == *paragraph
            {
                let answer = entry.answer;
                if pos > 0 {
                    bucket.copy_within(0..pos, 1);
                    bucket[0] = way;
                }
                return Some(answer);
            }
        }
        None
    }

    fn insert(
        &mut self,
        index: usize,
        tag: u16,
        text: &str,
        width: AxisOffer,
        paragraph: Paragraph,
        answer: Metrics,
    ) {
        let len = usize::from(self.lens[index]);
        let (slot, p) = if len == WAYS {
            let evicted = self.buckets[index][WAYS - 1].slot;
            let old_p = self.slots[usize::from(evicted)].paragraph;
            let p = if self.paragraphs[usize::from(old_p)].value == paragraph {
                old_p
            } else {
                self.paragraphs[usize::from(old_p)].refs -= 1;
                let idx = self.intern_paragraph(paragraph);
                while self.paragraphs.last().is_some_and(|s| s.refs == 0) {
                    self.paragraphs.pop();
                }
                idx
            };
            (evicted, p)
        } else {
            self.lens[index] += 1;
            if self.slots.len() == self.slots.capacity() {
                let target = (self.slots.capacity().max(32) * 2).min(BUCKETS * WAYS);
                self.slots.reserve_exact(target - self.slots.len());
            }
            (self.slots.len() as u16, self.intern_paragraph(paragraph))
        };
        let entry = Entry {
            text: LabelText::from_str(text),
            width,
            answer,
            paragraph: p,
        };
        if len == WAYS {
            self.slots[usize::from(slot)] = entry;
        } else {
            self.slots.push(entry);
        }
        let bucket = &mut self.buckets[index];
        bucket.copy_within(0..len.min(WAYS - 1), 1);
        bucket[0] = Way { tag, slot };
    }
}

struct Labels {
    platform: Box<dyn StyledPlatform>,
    cache: RefCell<Option<Box<Cache>>>,
}

impl StyledPlatform for Labels {
    fn measure_single_line_field(&self, request: &Measurement<'_>) -> Metrics {
        self.platform.measure_single_line_field(request)
    }

    fn measure(&self, request: &Measurement<'_>) -> Metrics {
        let [run] = request.runs else {
            return self.platform.measure(request);
        };
        if run.text.len() > MAX_BYTES
            || request.height != AxisOffer::MaxContent
            || run.inline.is_some()
            || !run.edges.is_empty()
            || !request.exclusions.is_empty()
            || request.atoms != Default::default()
            || run.style != request.paragraph.strut
        {
            return self.platform.measure(request);
        }
        let text = run.text.as_ref();
        let width = request.width;
        let paragraph = request.paragraph;
        // A hash only selects a bounded search. All text bytes, the full resolved
        // paragraph (including font and wrapping) and the width must match.
        let offer = match width {
            AxisOffer::MinContent => u32::MAX,
            AxisOffer::MaxContent => u32::MAX - 1,
            AxisOffer::Definite(w) => w.to_bits(),
        };
        let hash = hash_key(text.as_bytes(), offer, run.style.font_size.to_bits());
        let index = hash as usize & (BUCKETS - 1);
        let tag = (hash >> 16) as u16;
        if let Some(cache) = self.cache.borrow_mut().as_deref_mut() {
            if let Some(answer) = cache.get(index, tag, text.as_bytes(), width, &paragraph) {
                return answer;
            }
        }
        let answer = self.platform.measure(request);
        if answer.width.is_finite() && answer.height.is_finite() && answer.baseline.is_finite() {
            let mut guard = self.cache.borrow_mut();
            let cache = guard.get_or_insert_with(|| Box::new(Cache::new()));
            cache.insert(index, tag, text, width, paragraph, answer);
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_scene::text::{Paragraph, ResolvedStyle, TextRun};
    use std::cell::Cell;
    use std::rc::Rc;

    struct Counter(Rc<Cell<u32>>);
    impl StyledPlatform for Counter {
        fn measure_single_line_field(&self, request: &Measurement<'_>) -> Metrics {
            Metrics {
                height: 22.,
                ..self.measure(request)
            }
        }

        fn measure(&self, _: &Measurement<'_>) -> Metrics {
            self.0.set(self.0.get() + 1);
            Metrics {
                width: self.0.get() as f32,
                height: 12.,
                baseline: 9.,
            }
        }
    }

    #[test]
    fn dynamic_links_alone_do_not_enable_reuse_without_a_list() {
        let plan = contract::compile("component Hello\n  view\n    text \"Hello\"\n").unwrap();
        let count = Rc::new(Cell::new(0));
        let platform = for_plan(Box::new(Counter(count.clone())), &plan);
        let style = ResolvedStyle::initial();
        let label = Measurement {
            runs: &[TextRun::new("Hello", style)],
            paragraph: Paragraph::initial(style),
            width: AxisOffer::MaxContent,
            height: AxisOffer::MaxContent,
            atoms: Default::default(),
            exclusions: &[],
        };
        platform.measure(&label);
        platform.measure(&label);
        assert_eq!(count.get(), 2, "enabled list caching for a plain label");
    }

    #[test]
    fn seeded_replacement_labels_reuse_only_the_same_full_request_in_one_window() {
        let count = Rc::new(Cell::new(0));
        let open = || cached(Box::new(Counter(count.clone())));
        let first = open();
        let style = ResolvedStyle::initial();
        let runs = [TextRun::new("Invoice", style)];
        let mut r = Measurement {
            runs: &runs,
            paragraph: Paragraph::initial(style),
            width: AxisOffer::Definite(70.),
            height: AxisOffer::MaxContent,
            atoms: Default::default(),
            exclusions: &[],
        };
        let value = |r: &Measurement<'_>| first.measure(r).width;
        assert_eq!(value(&r), 1.);
        assert_eq!(value(&r), 1., "remeasured identical replacement");
        let separate = cached(Box::new(Counter(Rc::new(Cell::new(0)))));
        assert_eq!(separate.measure(&r).height, 12.);
        assert_eq!(separate.measure_single_line_field(&r).height, 22.);
        assert_eq!(separate.measure(&r).height, 12.);
        assert_eq!(open().measure(&r).width, 2., "shared windows");
        r.width = AxisOffer::Definite(69.);
        assert_eq!(value(&r), 3.);
        r.width = AxisOffer::MinContent;
        assert_eq!(value(&r), 4.);
        r.width = AxisOffer::MaxContent;
        assert_eq!(value(&r), 5.);
        r.paragraph.line_clamp = 1;
        assert_eq!(value(&r), 6.);
        let mut changed = style;
        changed.font_weight = 700;
        let bold = [TextRun::new("Invoice", changed)];
        r.runs = &bold;
        r.paragraph.strut = changed;
        assert_eq!(value(&r), 7.);
        let different = [TextRun::new("Receipt", changed)];
        r.runs = &different;
        assert_eq!(value(&r), 8.);
        assert_eq!(value(&r), 8.);
        r.height = AxisOffer::Definite(10.);
        assert_eq!(value(&r), 9.);
        assert_eq!(value(&r), 10., "unsupported offers must bypass reuse");
    }

    #[test]
    fn seeded_style_collisions_evict_and_oversized_labels_bypass() {
        let count = Rc::new(Cell::new(0));
        let labels = cached(Box::new(Counter(count.clone())));
        let measure = |text: &str, family: u16, size: f32| {
            let style = ResolvedStyle {
                font_family: family,
                font_size: size,
                ..ResolvedStyle::initial()
            };
            labels
                .measure(&Measurement {
                    runs: &[TextRun::new(text, style)],
                    paragraph: Paragraph::initial(style),
                    width: AxisOffer::MaxContent,
                    height: AxisOffer::MaxContent,
                    atoms: Default::default(),
                    exclusions: &[],
                })
                .width
        };
        // Font family is deliberately absent from the bucket hash.
        for family in 0..=WAYS as u16 {
            assert_eq!(measure("Total", family, 12.), f32::from(family) + 1.);
        }
        let after = WAYS as f32 + 1.;
        assert_eq!(measure("Total", 0, 12.), after + 1.);
        assert_eq!(measure("Total", 0, 12.), after + 1.);
        assert_eq!(measure("Total", 0, 24.), after + 2.);
        let large = "x".repeat(MAX_BYTES + 1);
        assert_eq!(measure(&large, 0, 12.), after + 3.);
        assert_eq!(measure(&large, 0, 12.), after + 4.);
    }

    #[test]
    fn lazy_init_inline_vs_heap_labels_lru_promotion_and_paragraph_reclamation() {
        let count = Rc::new(Cell::new(0));
        let labels = cached(Box::new(Counter(count)));
        assert!(
            labels.cache.borrow().is_none(),
            "cache must remain unallocated before first measure"
        );

        let measure_with = |text: &str, family: u16| {
            let style = ResolvedStyle {
                font_family: family,
                font_size: 13.,
                ..ResolvedStyle::initial()
            };
            labels
                .measure(&Measurement {
                    runs: &[TextRun::new(text, style)],
                    paragraph: Paragraph::initial(style),
                    width: AxisOffer::Definite(200.),
                    height: AxisOffer::MaxContent,
                    atoms: Default::default(),
                    exclusions: &[],
                })
                .width
        };

        let s22 = "é".repeat(INLINE_BYTES / 2);
        let s23 = format!("{s22}b");
        let s256 = "c".repeat(MAX_BYTES);
        for sample in ["", s22.as_str(), s23.as_str(), s256.as_str()] {
            let first = measure_with(sample, 0);
            assert_eq!(
                measure_with(sample, 0),
                first,
                "len={} should hit cache",
                sample.len()
            );
        }

        {
            let guard = labels.cache.borrow();
            let cache = guard.as_ref().unwrap();
            assert_eq!(cache.paragraphs.len(), 1);
            for (i, entry) in cache.slots.iter().enumerate() {
                assert_eq!(matches!(entry.text, LabelText::Inline { .. }), i < 2);
            }
        }

        // The ninth colliding label should evict family 1 after a hit on family 0.
        let base = measure_with("Hot", 0);
        for family in 1..WAYS as u16 {
            let _ = measure_with("Hot", family);
        }
        assert_eq!(
            measure_with("Hot", 0),
            base,
            "family 0 must still be present"
        );
        let _ = measure_with("Hot", WAYS as u16);
        assert_eq!(
            measure_with("Hot", 0),
            base,
            "LRU promotion must retain touched family 0"
        );
        let remeasured_1 = measure_with("Hot", 1);
        assert!(
            remeasured_1 > base + WAYS as f32,
            "untouched family 1 must be evicted"
        );

        // Cycling many distinct Paragraph styles must reuse evicted paragraph slots without leaking.
        for family in 100..260u16 {
            let _ = measure_with("Cycle", family);
        }
        let guard = labels.cache.borrow();
        let cache = guard.as_ref().unwrap();
        let live_refs: usize = cache.paragraphs.iter().map(|p| usize::from(p.refs)).sum();
        assert_eq!(live_refs, cache.slots.len());
        assert!(
            cache.paragraphs.len() <= WAYS + 8,
            "evicted paragraph slots must be reused"
        );
    }
}
