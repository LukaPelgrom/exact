//! A row item whose flex base size is its max-content contribution asks for its
//! automatic minimum only when its line shrinks (LLP 1186, "Few questions").
use exact_layout::*;
use exact_layout_block::{block_factory, block_factory_without_inline};
use std::cell::Cell;
use std::rc::Rc;

fn px(v: i32) -> LayoutUnit {
    LayoutUnit::from_raw(v * 64)
}

/// Words of `word` px laid on lines 16 px tall. Counts the min-content questions.
struct Text {
    natural: i32,
    word: i32,
    unwrapped: bool,
    minimums: Rc<Cell<usize>>,
}

impl MeasureLeaf for Text {
    fn natural_block_is_final(&self) -> bool {
        true
    }
    fn unwrapped_text(&self) -> Result<Option<[LayoutUnit; 3]>, LeafFailure> {
        Ok(self.unwrapped.then(|| [px(self.natural), px(16), px(12)]))
    }
    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        let Some(w) = known[0] else {
            self.minimums.set(self.minimums.get() + 1);
            let mut m = LeafMetrics::fixed([px(self.natural), px(16)]);
            m.contributions[0].min_content = px(self.word);
            m.baseline = Some(px(12));
            return Ok(m);
        };
        let fit = self.word.max(w.raw() / 64 / self.word * self.word);
        let lines = (self.natural + fit - 1) / fit;
        let mut m = LeafMetrics::fixed([w, px(16 * lines.max(1))]);
        m.size[1] = known[1].unwrap_or(m.size[1]);
        m.baseline = Some(px(12));
        Ok(m)
    }
}

fn registry(block: SolverFactory) -> SolverRegistry {
    let mut r = SolverRegistry::new(block);
    exact_layout_block::register_block(&mut r);
    exact_layout_flex::register_flex(&mut r);
    r.register_measured_leaves();
    r
}

fn row(width: Option<i32>) -> BoxStyle {
    BoxStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Row,
        size: [
            width.map_or(LengthValue::Auto, |w| LengthValue::Px(w as f32)),
            LengthValue::Auto,
        ],
        ..Default::default()
    }
}

fn text() -> BoxStyle {
    BoxStyle {
        display: Display::Block,
        leaf_sizing: LeafSizing::BlockText,
        ..Default::default()
    }
}

/// `root` holding three texts, the first two in a nested row when `nested`, laid out
/// once in `width` px. Returns each box's offset and size in its parent, and the
/// minimums asked.
fn lay_out(
    block: SolverFactory,
    [root, text]: [BoxStyle; 2],
    width: i32,
    nested: bool,
    unwrapped: bool,
) -> (Vec<[LayoutUnit; 4]>, usize) {
    let minimums = Rc::new(Cell::new(0));
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, root);
    let inner = if nested {
        tree.insert(Some(root), row(None))
    } else {
        root
    };
    for (parent, natural) in [(inner, 120), (inner, 90), (root, 150)] {
        let node = tree.insert(Some(parent), text.clone());
        let source = Rc::new(Text {
            natural,
            word: 30,
            unwrapped,
            minimums: minimums.clone(),
        });
        tree.set_measured_leaf(node, tree.epoch(node), Some(source))
            .unwrap();
    }
    let releases = LayoutReleases::default();
    let mut job = releases.job(1, 1, tree, registry(block));
    let space = ConstraintSpace::root(
        [Available::Definite(px(width)), Available::MaxContent],
        EnvRevision(0),
    );
    job.start(root, space, Solver::Flex).unwrap();
    let Poll::Done(answer) = job.step(&mut Budget::new(u32::MAX)) else {
        panic!("expected a layout")
    };
    let mut boxes = vec![];
    let mut stack = vec![answer.root];
    while let Some(id) = stack.pop() {
        job.arena().with(id, |f| {
            for c in f.children.iter() {
                job.arena().with(c.fragment, |child| {
                    boxes.push([c.offset.x, c.offset.y, child.size.width, child.size.height]);
                });
                stack.push(c.fragment);
            }
        });
    }
    (boxes, minimums.get())
}

#[test]
fn a_row_that_fits_asks_no_minimum_and_one_that_shrinks_honours_it() {
    // The items' max-content widths sum to 360 px. Their minimums are 30 px each.
    for (width, nested) in [400, 360, 200, 60]
        .into_iter()
        .flat_map(|w| [(w, false), (w, true)])
    {
        let (deferred, asked) = lay_out(
            block_factory,
            [row(Some(width)), text()],
            width,
            nested,
            true,
        );
        let (eager, _) = lay_out(
            block_factory,
            [row(Some(width)), text()],
            width,
            nested,
            false,
        );
        let tree = if nested { "nested" } else { "flat" };
        assert_eq!(
            deferred, eager,
            "a deferred minimum moved a box in the {tree} row at {width} px"
        );
        if width >= 360 {
            assert_eq!(
                asked, 0,
                "the {tree} row asked for a minimum at {width} px, where it fits"
            );
        } else {
            assert!(
                asked > 0,
                "the {tree} row read no minimum at {width} px, where it shrinks"
            );
        }
    }
}

/// The least height of a text is that of its lines, not its narrowest width. The boxes
/// are Chromium's.
#[test]
fn a_column_that_shrinks_keeps_the_height_of_its_texts() {
    let column = |align_items| BoxStyle {
        flex_direction: FlexDirection::Column,
        align_items,
        size: [100., 40.].map(LengthValue::Px),
        ..row(None)
    };
    let center = || column(AlignItems::Center);
    let (mut margin, mut max, mut ratio) = (text(), text(), text());
    margin.margin[1] = LengthValue::Auto;
    max.max_size[0] = LengthValue::Px(60.);
    ratio.aspect_ratio = Some(AspectRatio::new(2., 1.));
    let wide = |x| [[0, 0, 100, 32], [x, 32, 90, 16], [0, 48, 100, 32]];
    let limited = [[20, 0, 60, 32], [20, 32, 60, 32], [20, 64, 60, 48]];
    let halved = [[0, 0, 100, 50], [5, 50, 90, 45], [0, 95, 100, 50]];
    for (case, styles, boxes) in [
        ("center", [center(), text()], wide(5)),
        ("end", [column(AlignItems::End), text()], wide(10)),
        (
            "auto margin",
            [column(AlignItems::Stretch), margin],
            wide(0),
        ),
        ("max-width", [center(), max], limited),
        ("ratio", [center(), ratio], halved),
    ] {
        for block in [block_factory as SolverFactory, block_factory_without_inline] {
            for unwrapped in [true, false] {
                let (laid_out, _) = lay_out(block, styles.clone(), 100, false, unwrapped);
                assert_eq!(laid_out, boxes.map(|b| b.map(px)), "{case}, {unwrapped}");
            }
        }
    }
}
