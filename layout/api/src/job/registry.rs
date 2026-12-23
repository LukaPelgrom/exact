//! The solvers a job builds frames from.
use super::*;

impl SolverRegistry {
    #[inline]
    pub(crate) fn is_default(&self) -> bool {
        self.configured.is_none() || self.configured_active.as_ref().is_some_and(|a| !a())
    }
    #[inline]
    pub(crate) fn has_leaf_factory(&self) -> bool {
        self.leaf.is_some()
    }
    pub fn new(block: SolverFactory) -> Self {
        Self {
            block,
            flex: |_, _| Err(LayoutRefusal::UnlinkedSolver("flex")),
            grid: |_, _| Err(LayoutRefusal::UnlinkedSolver("grid")),
            table: |_, _| Err(LayoutRefusal::UnlinkedSolver("table")),
            sticky: |_, _| Err(LayoutRefusal::UnlinkedSolver("sticky")),
            columns: |_, _| Err(LayoutRefusal::UnlinkedSolver("columns")),
            shapes: |_, _| Err(LayoutRefusal::UnlinkedSolver("shapes")),
            balance: |_, _| Err(LayoutRefusal::UnlinkedSolver("balance")),
            configured: None,
            configured_active: None,
            leaf: None,
        }
    }
    /// Supply per-job options and services for the questions that need them.
    pub fn with_configured_factory(
        mut self,
        factory: impl Fn(&Question) -> Option<Result<Box<dyn SolverFrame>, LayoutRefusal>> + 'static,
    ) -> Self {
        self.configured = Some(Box::new(factory));
        self
    }

    pub fn register_measured_leaves(&mut self) {
        self.leaf = Some(&LeafFactory {
            frame: crate::leaf::frame,
            answer: crate::leaf::answer_inline,
            apply_offer: crate::leaf::apply_block_offer,
        });
    }

    pub(super) fn configured_frame(
        &self,
        q: &Question,
    ) -> Option<Result<Box<dyn SolverFrame>, LayoutRefusal>> {
        self.configured.as_ref().and_then(|factory| factory(q))
    }

    pub(super) fn frame_non_leaf(
        &self,
        q: &Question,
    ) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
        self.configured_frame(q)
            .unwrap_or_else(|| self.factory(q.solver)(q.node, &q.kind))
    }

    /// Public for tests.
    pub fn factory(&self, solver: Solver) -> SolverFactory {
        match solver {
            Solver::Block => self.block,
            Solver::Flex => self.flex,
            Solver::Grid => self.grid,
            Solver::Table => self.table,
            Solver::Sticky => self.sticky,
            Solver::Columns => self.columns,
            Solver::Shapes => self.shapes,
            Solver::Balance => self.balance,
        }
    }
}
