//! `LayoutJob::accepted_fragment` keeps what it finds until the next operation. What it
//! answers is the same whether or not the boxes were read before that operation.
use exact_layout::*;

/// xorshift64*.
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % n
    }
    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

fn style(rng: &mut Rng) -> BoxStyle {
    use LengthValue::{Auto, Percent, Px};
    let display = match rng.below(12) {
        0..=4 => Display::Block,
        5..=8 => Display::Flex,
        9 | 10 => Display::Grid,
        _ => Display::None,
    };
    let width = [Auto, Auto, Percent(0.5), Px(40.), Px(90.)][rng.below(5)];
    let height = [Auto, Auto, Percent(1.), Px(20.)][rng.below(4)];
    BoxStyle {
        display,
        position: match rng.below(8) {
            0 => Position::Absolute,
            1 | 2 => Position::Relative,
            _ => Position::Static,
        },
        flex_direction: [FlexDirection::Row, FlexDirection::Column][rng.below(2)],
        size: [width, height],
        padding: [LengthValue::Px(rng.below(4) as f32); 4],
        ..Default::default()
    }
}

/// Every box made, with the layout read of it.
type Read = Vec<Option<(FragmentId, LayoutSize)>>;

struct Script {
    job: LayoutSession,
    made: Vec<NodeKey>,
    step: usize,
    /// The only step after which the boxes are read; every one without it.
    only: Option<usize>,
    reads: Vec<Read>,
}

impl Script {
    /// The end of a step.
    fn read(&mut self) {
        if self.only.is_none_or(|only| only == self.step) {
            let job = &self.job;
            let read = |&key: &NodeKey| {
                let id = job.accepted_fragment(key)?;
                Some((id, job.arena().with(id, |f| f.size)))
            };
            // The boxes made last are the deepest.
            self.reads.push(self.made.iter().rev().map(read).collect());
        }
        self.step += 1;
    }

    fn live(&self) -> Vec<NodeKey> {
        let live = |key: &&NodeKey| self.job.tree().contains(**key);
        self.made.iter().filter(live).copied().collect()
    }

    fn insert(&mut self, parent: Option<NodeKey>, style: BoxStyle) {
        let key = self.job.txn_insert(parent, style);
        self.made.push(key);
        self.read();
    }

    fn edit(&mut self, rng: &mut Rng) {
        let live = self.live();
        if live.is_empty() || rng.one_in(9) {
            return self.insert(None, style(rng));
        }
        let key = live[rng.below(live.len())];
        match rng.below(7) {
            0 | 1 => self.insert(Some(key), style(rng)),
            2 | 3 => {
                self.job.txn_set_style(key, style(rng));
                self.read();
            }
            // A root too, which then is one no longer.
            4 | 5 => {
                let to = live[rng.below(live.len())];
                let tree = self.job.tree();
                let above = |&at: &NodeKey| tree.parent(at);
                if std::iter::successors(Some(to), above).all(|at| at != key) {
                    let same = tree.parent(key) == Some(to);
                    let places = tree.children(to).len() + usize::from(!same);
                    self.job.txn_reparent(key, to, rng.below(places));
                    self.read();
                }
            }
            _ => {
                // The job takes no other call until the removal is complete.
                self.job.txn_remove_begin(key);
                while !self.job.txn_remove_step() {}
                self.read();
            }
        }
    }

    fn lay_out(&mut self, rng: &mut Rng) {
        let tree = self.job.tree();
        let space = ConstraintSpace {
            available: [
                Available::Definite(LayoutUnit::from_raw(64 * [200, 300][rng.below(2)])),
                Available::MaxContent,
            ],
            new_formatting_context: true,
            ..Default::default()
        };
        let roots: Vec<_> = (self.live().into_iter())
            .filter(|&key| tree.parent(key).is_none())
            .map(|key| (key, space, tree.style(key).display.child_solver()))
            .collect();
        let slices = LayoutCheckpoints::default();
        let mut task = self.job.txn_revalidate_roots(&roots, &slices);
        slices
            .run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
            .unwrap();
        drop(task);
        self.read();
    }

    fn run(seed: u64, only: Option<usize>) -> Vec<Read> {
        let mut registry =
            SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
        registry.flex = exact_layout_flex::flex_factory;
        exact_layout_grid::register_grid(&mut registry);
        let job = LayoutReleases::default().into_job(1, 1, SimpleTree::default(), registry);
        let mut script = Script {
            job,
            made: vec![],
            step: 0,
            only,
            reads: vec![],
        };
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        for turn in 0..5 {
            script.job.begin_txn();
            script.read();
            for _ in 0..if turn == 0 { 8 } else { rng.below(4) } {
                script.edit(&mut rng);
                if rng.one_in(6) {
                    script.lay_out(&mut rng);
                }
            }
            script.lay_out(&mut rng);
            if turn > 0 && rng.one_in(3) {
                while script.job.rollback_txn(&mut Budget::new(1)).is_none() {
                    script.read();
                }
            } else {
                while !script.job.commit_txn(&mut Budget::new(1)) {
                    script.read();
                }
            }
            script.read();
            if rng.one_in(3) {
                script.job.settle();
                script.read();
            }
        }
        script.reads
    }
}

#[test]
fn a_box_reads_the_same_after_any_operation_whether_or_not_it_was_read_before() {
    for seed in 140..200 {
        for (step, read) in Script::run(seed, None).iter().enumerate() {
            let alone = Script::run(seed, Some(step));
            assert_eq!(&alone[0], read, "seed {seed}, step {step}");
        }
    }
}
