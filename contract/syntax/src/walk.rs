//! The one traversal of a view and of an expression: what is directly under a
//! [`Node`] or an [`Expr`], with the names bound over it. A pass that only
//! descends uses these instead of matching every kind, so a new kind is
//! one edit here. A pass that rebuilds a tree, or that treats a kind
//! differently, keeps its own match.

use crate::ast::{Attr, EnumMatchArm, Expr, Node, TemplatePart, ViewMatchArm};
use crate::stack::Stack;

/// The names a node or an expression binds over one list or operand under
/// it: a `for`'s item and position over its body, a `match`'s `some(x)` or
/// variant pattern over that arm, a view `let`'s name over its body, an
/// arrow's parameters over its body, an expression `let`'s name over its
/// body. Empty everywhere else.
#[derive(Debug, Clone, Copy, Default)]
pub struct Binds<'a> {
    names: &'a [String],
    index: Option<&'a String>,
}

impl<'a> Binds<'a> {
    const NONE: Binds<'static> = Binds {
        names: &[],
        index: None,
    };

    fn one(name: &'a String) -> Self {
        Binds {
            names: std::slice::from_ref(name),
            index: None,
        }
    }

    fn slice(names: &'a [String]) -> Self {
        Binds { names, index: None }
    }

    /// The bound names, in source order.
    pub fn iter(self) -> impl Iterator<Item = &'a str> {
        self.names.iter().chain(self.index).map(String::as_str)
    }

    /// Whether `name` is bound.
    pub fn contains(self, name: &str) -> bool {
        self.iter().any(|bound| bound == name)
    }

    /// Whether nothing is bound.
    pub fn is_empty(self) -> bool {
        self.names.is_empty() && self.index.is_none()
    }
}

/// Zero-allocation iterator over a [`Node`]'s direct child lists with their binders.
pub enum ScopedChildLists<'a> {
    /// Fixed 0..=2 child lists (`Element`, `Use`, `When`, `Each`, `Match`, `Let`, `WithStyle`, `Section`, leaf).
    Fixed {
        /// Slots in source order.
        items: [(&'a [Node], Binds<'a>); 2],
        /// Next front index.
        front: u8,
        /// Exclusive back index.
        back: u8,
    },
    /// Multi-arm match child lists (`Node::MatchArms`).
    Arms(std::slice::Iter<'a, ViewMatchArm>),
}

impl<'a> Iterator for ScopedChildLists<'a> {
    type Item = (&'a [Node], Binds<'a>);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Fixed { items, front, back } => {
                if *front >= *back {
                    return None;
                }
                let item = items[*front as usize];
                *front += 1;
                Some(item)
            }
            Self::Arms(it) => it
                .next()
                .map(|arm| (arm.body.as_slice(), Binds::slice(arm.pattern.bindings()))),
        }
    }
}

impl DoubleEndedIterator for ScopedChildLists<'_> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        match self {
            Self::Fixed { items, front, back } => {
                if *front >= *back {
                    return None;
                }
                *back -= 1;
                Some(items[*back as usize])
            }
            Self::Arms(it) => it
                .next_back()
                .map(|arm| (arm.body.as_slice(), Binds::slice(arm.pattern.bindings()))),
        }
    }
}

/// Zero-allocation mutable iterator over a [`Node`]'s direct child lists with their binders.
pub enum ScopedChildListsMut<'a> {
    /// Fixed 0..=2 mutable child lists.
    Fixed {
        /// First child list.
        first: Option<(&'a mut [Node], Binds<'a>)>,
        /// Second child list.
        second: Option<(&'a mut [Node], Binds<'a>)>,
    },
    /// Multi-arm match mutable child lists.
    Arms(std::slice::IterMut<'a, ViewMatchArm>),
}

impl<'a> Iterator for ScopedChildListsMut<'a> {
    type Item = (&'a mut [Node], Binds<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Fixed { first, second } => first.take().or_else(|| second.take()),
            Self::Arms(it) => it.next().map(|arm| {
                (
                    arm.body.as_mut_slice(),
                    Binds::slice(arm.pattern.bindings()),
                )
            }),
        }
    }
}

impl DoubleEndedIterator for ScopedChildListsMut<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        match self {
            Self::Fixed { first, second } => second.take().or_else(|| first.take()),
            Self::Arms(it) => it.next_back().map(|arm| {
                (
                    arm.body.as_mut_slice(),
                    Binds::slice(arm.pattern.bindings()),
                )
            }),
        }
    }
}

/// Zero-allocation iterator over a [`Node`]'s direct child lists.
pub struct ChildLists<'a>(ScopedChildLists<'a>);

impl<'a> Iterator for ChildLists<'a> {
    type Item = &'a [Node];

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(list, _)| list)
    }
}

impl DoubleEndedIterator for ChildLists<'_> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        self.0.next_back().map(|(list, _)| list)
    }
}

/// Zero-allocation mutable iterator over a [`Node`]'s direct child lists.
pub struct ChildListsMut<'a>(ScopedChildListsMut<'a>);

impl<'a> Iterator for ChildListsMut<'a> {
    type Item = &'a mut [Node];

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(list, _)| list)
    }
}

impl DoubleEndedIterator for ChildListsMut<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.0.next_back().map(|(list, _)| list)
    }
}

impl Node {
    /// The node lists directly under this one, in source order.
    pub fn child_lists(&self) -> ChildLists<'_> {
        ChildLists(self.scoped_child_lists())
    }

    /// [`Node::child_lists`], mutably.
    pub fn child_lists_mut(&mut self) -> ChildListsMut<'_> {
        ChildListsMut(self.scoped_child_lists_mut())
    }

    /// [`Node::child_lists`], each with the names bound over it.
    pub fn scoped_child_lists(&self) -> ScopedChildLists<'_> {
        let pair = |a, b| ScopedChildLists::Fixed {
            items: [a, b],
            front: 0,
            back: 2,
        };
        let empty = (&[][..], Binds::NONE);
        match self {
            Node::Element { children, .. }
            | Node::Use { children, .. }
            | Node::WithStyle { body: children, .. }
            | Node::Section { body: children, .. } => pair((children, Binds::NONE), empty),
            Node::Children { .. } | Node::Empty(_) | Node::Hole(_) | Node::Slot { .. } => {
                pair(empty, empty)
            }
            Node::When {
                then, otherwise, ..
            } => pair((then, Binds::NONE), (otherwise, Binds::NONE)),
            Node::Each {
                var, index, body, ..
            } => pair(
                (
                    body,
                    Binds {
                        names: std::slice::from_ref(var),
                        index: index.as_ref(),
                    },
                ),
                empty,
            ),
            Node::Match { some, none, .. } => {
                pair((&some.1, Binds::one(&some.0)), (none, Binds::NONE))
            }
            Node::Let { name, body, .. } => pair((body, Binds::one(name)), empty),
            Node::MatchArms { arms, .. } => ScopedChildLists::Arms(arms.iter()),
        }
    }

    /// [`Node::scoped_child_lists`], mutably.
    pub fn scoped_child_lists_mut(&mut self) -> ScopedChildListsMut<'_> {
        let one = |a| ScopedChildListsMut::Fixed {
            first: Some(a),
            second: None,
        };
        let two = |a, b| ScopedChildListsMut::Fixed {
            first: Some(a),
            second: Some(b),
        };
        match self {
            Node::Element { children, .. }
            | Node::Use { children, .. }
            | Node::WithStyle { body: children, .. }
            | Node::Section { body: children, .. } => one((children, Binds::NONE)),
            Node::Children { .. } | Node::Empty(_) | Node::Hole(_) | Node::Slot { .. } => {
                ScopedChildListsMut::Fixed {
                    first: None,
                    second: None,
                }
            }
            Node::When {
                then, otherwise, ..
            } => two((then, Binds::NONE), (otherwise, Binds::NONE)),
            Node::Each {
                var, index, body, ..
            } => one((
                body,
                Binds {
                    names: std::slice::from_ref(var),
                    index: index.as_ref(),
                },
            )),
            Node::Match { some, none, .. } => {
                let (name, list) = some;
                two((list, Binds::one(name)), (none, Binds::NONE))
            }
            Node::Let { name, body, .. } => one((body, Binds::one(name))),
            Node::MatchArms { arms, .. } => ScopedChildListsMut::Arms(arms.iter_mut()),
        }
    }

    /// The nodes directly under this one, in source order.
    pub fn children(&self) -> impl Iterator<Item = &Node> {
        self.child_lists().flatten()
    }

    /// The expressions this node holds itself, in source order.
    pub fn exprs(&self) -> impl Iterator<Item = &Expr> {
        let (first, second, positional, attrs): (_, _, &[Expr], &[Attr]) = match self {
            Node::Element {
                positional, attrs, ..
            } => (None, None, positional, attrs),
            Node::Use { args, .. } => (None, None, &[], args),
            Node::WithStyle { attrs, .. } => (None, None, &[], attrs),
            Node::Section { attrs, when, .. } => (when.as_ref(), None, &[], attrs),
            Node::Children { .. } | Node::Empty(_) | Node::Hole(_) | Node::Slot { .. } => {
                (None, None, &[], &[])
            }
            Node::When { cond, .. } => (Some(cond), None, &[], &[]),
            Node::Each { list, key, .. } => (Some(list), Some(key), &[], &[]),
            Node::Match { subject, .. } => (Some(subject), None, &[], &[]),
            Node::MatchArms {
                subject, outcome, ..
            } => (
                Some(subject),
                outcome.as_ref().and_then(|o| o.gate.as_deref()),
                &[],
                &[],
            ),
            Node::Let { value, .. } => (Some(value), None, &[], &[]),
        };
        first
            .into_iter()
            .chain(second)
            .chain(positional)
            .chain(attrs.iter().map(|a| &a.value))
    }

    /// Every node in `nodes` and under them, each before the nodes under it
    /// and in source order otherwise.
    pub fn walk(nodes: &[Node]) -> Walk<'_> {
        Walk {
            stack: Stack::new(nodes),
        }
    }
}

const NODE_WALK_INLINE: usize = 8;
const EXPR_WALK_INLINE: usize = 6;

/// The iterator [`Node::walk`] returns.
pub struct Walk<'a> {
    stack: Stack<&'a [Node], NODE_WALK_INLINE>,
}

impl<'a> Iterator for Walk<'a> {
    type Item = &'a Node;

    #[inline]
    fn next(&mut self) -> Option<&'a Node> {
        let (node, rest) = self.stack.pop()?.split_first()?;
        if !rest.is_empty() {
            self.stack.push(rest);
        }
        for list in node.child_lists().rev() {
            if !list.is_empty() {
                self.stack.push(list);
            }
        }
        Some(node)
    }
}

/// Disjoint mutable children and the names bound over them.
type OperandsMut<'a> = (
    [Option<(&'a mut Expr, Binds<'a>)>; 3],
    &'a mut [Expr],
    &'a mut [TemplatePart],
    &'a mut [EnumMatchArm],
);

impl Expr {
    /// The expressions directly under this one, in source order.
    pub fn operands(&self) -> impl Iterator<Item = &Expr> {
        self.scoped_operands().map(|(e, _)| e)
    }

    /// [`Expr::operands`], each with the names bound over it.
    pub fn scoped_operands(&self) -> impl Iterator<Item = (&Expr, Binds<'_>)> {
        let mut at = 0;
        std::iter::from_fn(move || self.next_operand(&mut at))
    }

    #[inline]
    fn next_operand(&self, at: &mut usize) -> Option<(&Expr, Binds<'_>)> {
        let mut binds = Binds::NONE;
        let operand: &Expr = match self {
            Expr::Number(..)
            | Expr::Str(..)
            | Expr::Bool(..)
            | Expr::None(_)
            | Expr::Hole(_)
            | Expr::Ident(..) => return None,
            Expr::Template(parts, _) => loop {
                match parts.get(*at)? {
                    TemplatePart::Expr(e) => break e,
                    TemplatePart::Text(_) => *at += 1,
                }
            },
            Expr::List(items, _)
            | Expr::Call(_, items, _)
            | Expr::EnumVariant { args: items, .. } => items.get(*at)?,
            Expr::RecordUpdate { base, fields, .. } => match *at {
                0 => base,
                i => fields.get(i - 1)?,
            },
            Expr::Some(a, _)
            | Expr::Member(a, _, _)
            | Expr::NamedArg(_, a, _)
            | Expr::Unary(_, a, _)
            | Expr::Typed(a, _, _)
            | Expr::OutcomeIs { subject: a, .. }
            | Expr::ParseId { expr: a, .. } => (*at == 0).then_some(a)?,
            Expr::Binary(_, a, b, _) => *[a, b].get(*at)?,
            Expr::Ternary(a, b, c, _) => *[a, b, c].get(*at)?,
            Expr::Match {
                subject,
                some,
                none,
                var,
                ..
            } => {
                if *at == 1 {
                    binds = Binds::one(var);
                }
                *[subject, some, none].get(*at)?
            }
            Expr::EnumMatch {
                subject,
                outcome,
                arms,
                ..
            } => {
                let gate = outcome.as_ref().and_then(|o| o.gate.as_deref());
                match (*at, gate) {
                    (0, _) => subject,
                    (1, Some(e)) => e,
                    (i, _) => {
                        let arm = arms.get(i - 1 - usize::from(gate.is_some()))?;
                        binds.names = arm.pattern.bindings();
                        &arm.body
                    }
                }
            }
            Expr::Arrow { params, body, .. } => {
                binds.names = params;
                (*at == 0).then_some(body)?
            }
            Expr::Let {
                name, value, body, ..
            } => {
                if *at == 1 {
                    binds = Binds::one(name);
                }
                *[value, body].get(*at)?
            }
        };
        *at += 1;
        Some((operand, binds))
    }

    /// [`Expr::operands`], mutably.
    pub fn operands_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        self.scoped_operands_mut().map(|(e, _)| e)
    }

    /// [`Expr::scoped_operands`], mutably.
    pub fn scoped_operands_mut(&mut self) -> impl Iterator<Item = (&mut Expr, Binds<'_>)> {
        fn free(e: &mut Expr) -> Option<(&mut Expr, Binds<'static>)> {
            Some((e, Binds::NONE))
        }
        let (fixed, list, parts, arms): OperandsMut<'_> = match self {
            Expr::Number(..)
            | Expr::Str(..)
            | Expr::Bool(..)
            | Expr::None(_)
            | Expr::Hole(_)
            | Expr::Ident(..) => ([None, None, None], &mut [], &mut [], &mut []),
            Expr::Template(parts, _) => ([None, None, None], &mut [], parts, &mut []),
            Expr::List(items, _)
            | Expr::Call(_, items, _)
            | Expr::EnumVariant { args: items, .. } => {
                ([None, None, None], items, &mut [], &mut [])
            }
            Expr::RecordUpdate { base, fields, .. } => {
                ([free(base), None, None], fields, &mut [], &mut [])
            }
            Expr::Some(a, _)
            | Expr::Member(a, _, _)
            | Expr::NamedArg(_, a, _)
            | Expr::Unary(_, a, _)
            | Expr::Typed(a, _, _)
            | Expr::OutcomeIs { subject: a, .. }
            | Expr::ParseId { expr: a, .. } => ([free(a), None, None], &mut [], &mut [], &mut []),
            Expr::Binary(_, a, b, _) => ([free(a), free(b), None], &mut [], &mut [], &mut []),
            Expr::Ternary(a, b, c, _) => ([free(a), free(b), free(c)], &mut [], &mut [], &mut []),
            Expr::Match {
                subject,
                var,
                some,
                none,
                ..
            } => (
                [
                    free(subject),
                    Some((&mut **some, Binds::one(var))),
                    free(none),
                ],
                &mut [],
                &mut [],
                &mut [],
            ),
            Expr::EnumMatch {
                subject,
                outcome,
                arms,
                ..
            } => (
                [
                    free(subject),
                    outcome
                        .as_mut()
                        .and_then(|o| o.gate.as_deref_mut())
                        .and_then(free),
                    None,
                ],
                &mut [],
                &mut [],
                arms,
            ),
            Expr::Arrow { params, body, .. } => (
                [
                    Some((
                        &mut **body,
                        Binds {
                            names: params,
                            index: None,
                        },
                    )),
                    None,
                    None,
                ],
                &mut [],
                &mut [],
                &mut [],
            ),
            Expr::Let {
                name, value, body, ..
            } => (
                [free(value), Some((&mut **body, Binds::one(name))), None],
                &mut [],
                &mut [],
                &mut [],
            ),
        };
        fixed
            .into_iter()
            .flatten()
            .chain(list.iter_mut().map(|e| (e, Binds::NONE)))
            .chain(parts.iter_mut().filter_map(|part| match part {
                TemplatePart::Expr(e) => Some((e, Binds::NONE)),
                TemplatePart::Text(_) => None,
            }))
            .chain(arms.iter_mut().map(|arm| {
                (
                    &mut arm.body,
                    Binds {
                        names: arm.pattern.bindings(),
                        index: None,
                    },
                )
            }))
    }

    /// This expression and every one under it, each before its operands
    /// and in source order otherwise.
    pub fn walk(&self) -> impl Iterator<Item = &Expr> {
        let mut parents = Stack::<_, EXPR_WALK_INLINE>::new((self, 0));
        std::iter::once(self).chain(std::iter::from_fn(move || {
            while let Some((parent, at)) = parents.last_mut() {
                if let Some((child, _)) = parent.next_operand(at) {
                    parents.push((child, 0));
                    return Some(child);
                }
                parents.pop();
            }
            None
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn view(src: &str) -> Vec<Node> {
        let file = parse(src).expect("parses");
        file.components[0].view.clone()
    }

    fn tags(nodes: &[Node]) -> Vec<String> {
        Node::walk(nodes)
            .map(|n| match n {
                Node::Element { tag, .. } => tag.clone(),
                Node::Use { name, .. } => name.clone(),
                Node::Children { .. } => "children".into(),
                Node::When { .. } => "if".into(),
                Node::Each { .. } => "for".into(),
                Node::Match { .. } | Node::MatchArms { .. } => "match".into(),
                Node::Empty(_) => "empty".into(),
                Node::Hole(_) => "?".into(),
                Node::Let { .. } => "let".into(),
                Node::WithStyle { .. } => "with-style".into(),
                Node::Section { name, .. } => format!("@{name}"),
                Node::Slot { name, .. } => format!("@{}", name.as_deref().unwrap_or("slot")),
            })
            .collect()
    }

    #[test]
    fn a_walk_reaches_every_kind_in_source_order() {
        let nodes = view(
            "component App
  state xs: number[] = []
  state o: option<string> = none
  view
    column
      if true
        a
      else
        b
      for x, i in xs key=x
        c
      match o
        case some(s)
          d
        case none
          e
      Card()
        f
",
        );
        assert_eq!(
            tags(&nodes),
            ["column", "if", "a", "b", "for", "c", "match", "d", "e", "Card", "f"]
        );
        let Node::Element { children, .. } = &nodes[0] else {
            panic!("column")
        };
        let binds: Vec<Vec<&str>> = children
            .iter()
            .flat_map(|n| n.scoped_child_lists())
            .map(|(_, b)| b.iter().collect())
            .collect();
        assert_eq!(
            binds,
            [
                vec![],
                vec![],
                vec!["x", "i"],
                vec![],
                vec!["s"],
                vec![],
                vec![],
                vec![]
            ]
        );
    }

    #[test]
    fn an_expression_walk_names_each_operand_once_with_its_binders() {
        let file = parse(
            "component App
  state o: option<number> = none
  state xs: number[] = []
  derive d = `${match o { case some(v) => v + 1, case none => 0 }}` + f(xs.map((x, i) => x * i), -a.b)
",
        )
        .expect("parses");
        let d = &file.components[0].derives[0].expr;
        let idents: Vec<&str> = d
            .walk()
            .filter_map(|e| match e {
                Expr::Ident(name, _) => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(idents, ["o", "v", "xs", "x", "i", "a"]);
        let mut bound = Vec::new();
        fn binders<'a>(e: &'a Expr, out: &mut Vec<&'a str>) {
            for (child, binds) in e.scoped_operands() {
                out.extend(binds.iter());
                binders(child, out);
            }
        }
        binders(d, &mut bound);
        assert_eq!(bound, ["v", "x", "i"]);
    }

    #[test]
    fn deep_node_and_expr_walks_overflow_in_preorder() {
        let mut src = String::from("component App\n  view\n");
        let depth = NODE_WALK_INLINE + 6;
        for d in 0..depth {
            let indent = "  ".repeat(d + 2);
            src.push_str(&format!("{indent}if true\n"));
            src.push_str(&format!("{indent}  box\n"));
        }
        let leaf_indent = "  ".repeat(depth + 2);
        src.push_str(&format!("{leaf_indent}text \"leaf\"\n"));
        for d in (0..depth).rev() {
            let indent = "  ".repeat(d + 2);
            src.push_str(&format!("{indent}else\n"));
            src.push_str(&format!("{indent}  span\n"));
        }
        let file = parse(&src).expect("deep view parses");
        let walked = tags(&file.components[0].view);
        let mut expected = Vec::new();
        fn rec_nodes(nodes: &[Node], out: &mut Vec<String>) {
            for n in nodes {
                match n {
                    Node::Element { tag, .. } => out.push(tag.clone()),
                    Node::When { .. } => out.push("if".into()),
                    _ => {}
                }
                for list in n.child_lists() {
                    rec_nodes(list, out);
                }
            }
        }
        rec_nodes(&file.components[0].view, &mut expected);
        assert_eq!(walked, expected);

        let mut expr = String::from("x0");
        for i in 1..=(EXPR_WALK_INLINE + 8) {
            expr = format!("({expr} + x{i})");
        }
        let expr_file = parse(&format!("component App\n  derive d = {expr}\n")).expect("parses");
        let root = &expr_file.components[0].derives[0].expr;
        let walked_idents: Vec<&str> = root
            .walk()
            .filter_map(|e| match e {
                Expr::Ident(n, _) => Some(n.as_str()),
                _ => None,
            })
            .collect();
        let mut expected_idents = Vec::new();
        fn rec_expr<'a>(e: &'a Expr, out: &mut Vec<&'a str>) {
            if let Expr::Ident(n, _) = e {
                out.push(n.as_str());
            }
            for child in e.operands() {
                rec_expr(child, out);
            }
        }
        rec_expr(root, &mut expected_idents);
        assert_eq!(walked_idents, expected_idents);
    }
}
