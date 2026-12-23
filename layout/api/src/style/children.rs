use super::*;

type Scan = fn(&mut TextScan, &dyn LayoutTree, NodeKey) -> Option<bool>;
type Walk = Vec<(NodeKey, usize)>;

struct RawOps {
    scan: Scan,
    restart: fn(NodeKey) -> BoxChildren,
}

const RAW: RawOps = RawOps {
    scan: TextScan::step,
    restart: BoxChildren::new,
};

struct RawCursor {
    walk: Walk,
    ops: &'static RawOps,
    text: TextScan,
}

const BEFORE_TEXT: usize = usize::MAX;
const RAW_BEFORE_TEXT: u32 = u32::MAX - 1;
const DONE_INDEX: u32 = u32::MAX;

enum Cursor {
    Measured { parent: NodeKey, index: u32 },
    MeasuredNested(Box<Walk>),
    RawInline { parent: NodeKey, index: u32 },
    Raw(Box<RawCursor>),
}

/// Source-order principal box children for flex and grid item discovery.
/// A node's own text comes before its children: the container's own text and
/// a `display: contents` wrapper's text each yield the owner's anonymous text
/// key (`NodeKey::anonymous_text`), unless the text is collapsible white
/// space only.
pub struct BoxChildren(Cursor);

impl BoxChildren {
    #[inline]
    pub fn new(node: NodeKey) -> Self {
        Self(Cursor::RawInline {
            parent: node,
            index: RAW_BEFORE_TEXT,
        })
    }

    /// For stores that represent every text item as a measured leaf.
    #[inline]
    pub fn measured(node: NodeKey) -> Self {
        Self(Cursor::Measured {
            parent: node,
            index: 0,
        })
    }

    /// Begin another walk with the same text selection.
    pub fn restarted(&self, node: NodeKey) -> Self {
        match &self.0 {
            Cursor::Measured { .. } | Cursor::MeasuredNested(_) => Self::measured(node),
            Cursor::RawInline { .. } => Self::new(node),
            Cursor::Raw(raw) => (raw.ops.restart)(node),
        }
    }

    pub fn has_raw_text(&self, tree: &dyn LayoutTree, node: NodeKey) -> bool {
        matches!(self.0, Cursor::RawInline { .. } | Cursor::Raw(_)) && !tree.text(node).is_empty()
    }

    pub fn scan_text(&mut self, tree: &dyn LayoutTree, node: NodeKey) -> Option<bool> {
        match &mut self.0 {
            Cursor::Measured { .. } | Cursor::MeasuredNested(_) => Some(false),
            Cursor::RawInline { parent, index } => {
                if tree.text(node).is_empty() {
                    return Some(false);
                }
                let p = *parent;
                let at = if *index == RAW_BEFORE_TEXT {
                    BEFORE_TEXT
                } else {
                    *index as usize
                };
                self.0 = Cursor::Raw(Box::new(RawCursor {
                    walk: vec![(p, at)],
                    ops: &RAW,
                    text: TextScan::default(),
                }));
                let Cursor::Raw(raw) = &mut self.0 else {
                    unreachable!()
                };
                (raw.ops.scan)(&mut raw.text, tree, node)
            }
            Cursor::Raw(raw) => (raw.ops.scan)(&mut raw.text, tree, node),
        }
    }

    #[cold]
    #[inline(never)]
    fn upgrade_raw_text(&mut self, tree: &dyn LayoutTree) -> Option<Option<NodeKey>> {
        let Cursor::RawInline { parent, .. } = self.0 else {
            unreachable!()
        };
        self.0 = Cursor::Raw(Box::new(RawCursor {
            walk: vec![(parent, BEFORE_TEXT)],
            ops: &RAW,
            text: TextScan::default(),
        }));
        self.step_slow(tree)
    }

    #[cold]
    #[inline(never)]
    fn upgrade_contents(&mut self, parent: NodeKey, next: usize, child: NodeKey, is_raw: bool) {
        self.0 = if is_raw {
            Cursor::Raw(Box::new(RawCursor {
                walk: vec![(parent, next), (child, BEFORE_TEXT)],
                ops: &RAW,
                text: TextScan::default(),
            }))
        } else {
            Cursor::MeasuredNested(Box::new(vec![(parent, next), (child, 0)]))
        };
    }

    /// Advance over at most one tree edge, including display:contents ancestors.
    #[inline]
    pub fn step(&mut self, tree: &dyn LayoutTree) -> Option<Option<NodeKey>> {
        let (p, index, is_raw) = match &mut self.0 {
            Cursor::Measured { parent, index } => {
                if *index == DONE_INDEX {
                    return None;
                }
                (*parent, index, false)
            }
            Cursor::RawInline { parent, index } => {
                if *index == DONE_INDEX {
                    return None;
                }
                if *index == RAW_BEFORE_TEXT {
                    if !tree.text(*parent).is_empty() {
                        return self.upgrade_raw_text(tree);
                    }
                    *index = 0;
                    return Some(None);
                }
                (*parent, index, true)
            }
            _ => return self.step_slow(tree),
        };
        let i = *index as usize;
        let Some(&child) = tree.children(p).get(i) else {
            *index = DONE_INDEX;
            return Some(None);
        };
        *index += 1;
        match tree.style(child).display {
            Display::None => Some(None),
            Display::Contents => {
                self.upgrade_contents(p, i + 1, child, is_raw);
                Some(None)
            }
            _ => Some(Some(child)),
        }
    }

    #[cold]
    #[inline(never)]
    fn step_slow(&mut self, tree: &dyn LayoutTree) -> Option<Option<NodeKey>> {
        let (walk, scanner) = match &mut self.0 {
            Cursor::Measured { .. } | Cursor::RawInline { .. } => unreachable!(),
            Cursor::MeasuredNested(walk) => (&mut **walk, None),
            Cursor::Raw(raw) => (&mut raw.walk, Some((raw.ops.scan, &mut raw.text))),
        };
        let &(parent, i) = walk.last()?;
        let measured = scanner.is_none();
        if i == BEFORE_TEXT {
            let (scan, text) = scanner.unwrap();
            let Some(renders) = scan(text, tree, parent) else {
                return Some(None);
            };
            walk.last_mut().unwrap().1 = 0;
            return Some(renders.then(|| parent.anonymous_text()));
        }
        let Some(&child) = tree.children(parent).get(i) else {
            walk.pop();
            return Some(None);
        };
        walk.last_mut().unwrap().1 += 1;
        match tree.style(child).display {
            Display::None => Some(None),
            Display::Contents => {
                walk.push((child, if measured { 0 } else { BEFORE_TEXT }));
                Some(None)
            }
            _ => Some(Some(child)),
        }
    }
}

#[test]
fn measured_flex_and_grid_cursors_have_no_text_scan_storage() {
    let root = NodeKey::default();
    let measured = BoxChildren::measured(root);
    assert!(matches!(measured.0, Cursor::Measured { .. }));
    let raw = BoxChildren::new(root);
    assert!(matches!(raw.0, Cursor::RawInline { .. }));
    let size = std::mem::size_of_val(&measured);
    let scan = std::mem::size_of::<RawCursor>();
    // The inline cursor holds a parent, a child index and an enum tag.
    assert!(size <= std::mem::size_of::<(NodeKey, u32, u32)>());
    assert!(size < scan);
    println!("{size} bytes for a measured cursor, {scan} extra bytes allocated by a raw cursor");
}
