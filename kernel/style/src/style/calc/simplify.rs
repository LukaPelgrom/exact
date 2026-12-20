//! CSS Values 4 §10.10.1, "simplify a calculation tree", with the
//! information a specified value has: absolute lengths are px already, and
//! percentages, viewport units and `env()` wait for layout. Sums and products
//! hold their children in §10.13's order ([`sort`]), so equal values are
//! equal trees.

use super::{pick, Node, Unit};

/// The tree `root` simplified, every NaN the one NaN: CSS writes a NaN as
/// `NaN`, whatever its sign or payload (§10.13), so the tree holds no other.
pub(super) fn simplify(root: Node) -> Node {
    let mut node = fold(root);
    canonical_in_place(&mut node);
    node
}

fn canonical_in_place(n: &mut Node) {
    match n {
        Node::Value(v, _) => {
            if v.is_nan() {
                *v = f64::NAN;
            }
        }
        Node::Env(..) => {}
        Node::Sum(c) | Node::Product(c) | Node::Min(c) | Node::Max(c) => {
            for child in c {
                canonical_in_place(child);
            }
        }
        Node::Negate(c) | Node::Invert(c) => canonical_in_place(c),
        Node::Clamp(c) => {
            for arg in c.iter_mut().flatten() {
                canonical_in_place(arg);
            }
        }
    }
}

fn fold_children(children: &mut [Node]) {
    for child in children {
        let taken = std::mem::replace(child, Node::Value(0.0, Unit::Number));
        *child = fold(taken);
    }
}

fn fold(root: Node) -> Node {
    match root {
        Node::Value(..) | Node::Env(..) => root,
        Node::Min(mut c) => {
            fold_children(&mut c);
            min_max(c, false)
        }
        Node::Max(mut c) => {
            fold_children(&mut c);
            min_max(c, true)
        }
        Node::Clamp(mut c) => {
            for arg in c.iter_mut().flatten() {
                let taken = std::mem::replace(arg, Node::Value(0.0, Unit::Number));
                *arg = fold(taken);
            }
            clamp(c)
        }
        Node::Negate(c) => negate(fold(*c)),
        Node::Invert(c) => match fold(*c) {
            // The reciprocal of a number; dividing by zero is an infinity
            Node::Value(v, Unit::Number) => Node::Value(1.0 / v, Unit::Number),
            Node::Invert(c) => *c,
            c => Node::Invert(Box::new(c)),
        },
        Node::Sum(mut c) => {
            fold_children(&mut c);
            sum(c)
        }
        Node::Product(mut c) => {
            fold_children(&mut c);
            product(c)
        }
    }
}

/// A numeric value that compares with another of its unit: a percentage
/// does not, since its basis might be negative.
fn comparable(n: &Node) -> Option<(f64, Unit)> {
    match n {
        Node::Value(v, unit) if *unit != Unit::Percent => Some((*v, *unit)),
        _ => None,
    }
}

/// A Min or Max node: its children of one comparable unit combined into the
/// first of them; one child left is the node.
fn min_max(mut children: Vec<Node>, max: bool) -> Node {
    let mut write = 0usize;
    for read in 0..children.len() {
        if let Some((v, unit)) = comparable(&children[read]) {
            if let Some(Node::Value(w, _)) = children[..write]
                .iter_mut()
                .find(|o| comparable(o).is_some_and(|(_, u)| u == unit))
            {
                *w = pick(*w, v, max);
                continue;
            }
        }
        if write != read {
            children.swap(write, read);
        }
        write += 1;
    }
    children.truncate(write);
    if children.len() == 1 {
        return children.pop().expect("one child");
    }
    if max {
        Node::Max(children)
    } else {
        Node::Min(children)
    }
}

/// A Clamp node: its result where its children are values of one
/// comparable unit (`none` taking no part), else the node.
fn clamp(c: Box<[Option<Node>; 3]>) -> Node {
    let [lo, mid, hi] = &*c;
    if let Some((mut x, unit)) = mid.as_ref().and_then(comparable) {
        if [lo, hi]
            .into_iter()
            .flatten()
            .any(|n| !matches!(n, Node::Value(_, u) if *u == unit))
        {
            return Node::Clamp(c);
        }
        if let Some((h, _)) = hi.as_ref().and_then(comparable) {
            x = pick(x, h, false);
        }
        if let Some((l, _)) = lo.as_ref().and_then(comparable) {
            x = pick(l, x, true);
        }
        return Node::Value(x, unit);
    }
    Node::Clamp(c)
}

/// A Negate node: a value negated, a negation cancelled, a sum's children
/// each negated; else the node.
pub(super) fn negate(child: Node) -> Node {
    match child {
        Node::Value(v, unit) => Node::Value(-v, unit),
        Node::Negate(c) => *c,
        Node::Sum(mut c) => {
            for item in &mut c {
                let taken = std::mem::replace(item, Node::Value(0.0, Unit::Number));
                *item = negate(taken);
            }
            sum(c)
        }
        c => Node::Negate(Box::new(c)),
    }
}

/// A Sum node: its sums' children taken in, its values of one unit added
/// into one (a zero kept: it is never simply removed), one child left the
/// child.
fn sum(mut children: Vec<Node>) -> Node {
    if children.iter().any(|c| matches!(c, Node::Sum(_))) {
        let mut flat = Vec::with_capacity(children.len());
        for child in children {
            match child {
                Node::Sum(c) => flat.extend(c),
                c => flat.push(c),
            }
        }
        children = flat;
    }
    let mut write = 0;
    for read in 0..children.len() {
        if let Node::Value(v, unit) = children[read] {
            if let Some(Node::Value(w, _)) = children[..write]
                .iter_mut()
                .find(|o| matches!(o, Node::Value(_, u) if *u == unit))
            {
                *w += v;
                continue;
            }
        }
        if write != read {
            children.swap(write, read);
        }
        write += 1;
    }
    children.truncate(write);
    if children.len() == 1 {
        return children.pop().expect("one child");
    }
    Node::Sum(sort(children))
}

/// A Product node: its products' children taken in and its numbers
/// multiplied into one; a number times a sum of values spread over it;
/// values alone multiplied out; one child left the child.
fn product(children: Vec<Node>) -> Node {
    let mut rest = if children.iter().any(|c| matches!(c, Node::Product(_))) {
        let mut flat = Vec::with_capacity(children.len());
        for child in children {
            match child {
                Node::Product(c) => flat.extend(c),
                c => flat.push(c),
            }
        }
        flat
    } else {
        children
    };
    let mut number: Option<f64> = None;
    rest.retain(|child| {
        if let Node::Value(v, Unit::Number) = child {
            number = Some(number.unwrap_or(1.0) * v);
            false
        } else {
            true
        }
    });
    match (number, &rest[..]) {
        (Some(k), []) => return Node::Value(k, Unit::Number),
        // A number times a sum whose children are all values
        (Some(k), [Node::Sum(c)]) if c.iter().all(|n| matches!(n, Node::Value(..))) => {
            let Some(Node::Sum(mut c)) = rest.pop() else {
                unreachable!("matched a sum");
            };
            for item in &mut c {
                if let Node::Value(v, _) = item {
                    *v *= k;
                }
            }
            return sum(c);
        }
        // Values alone: the type check leaves one unit at most among them
        (k, [Node::Value(v, unit)]) => return Node::Value(k.unwrap_or(1.0) * v, *unit),
        (None, [_]) => return rest.pop().expect("one child"),
        _ => {}
    }
    if let Some(k) = number {
        rest.push(Node::Value(k, Unit::Number));
    }
    Node::Product(sort(rest))
}

#[inline]
fn cmp_ascii_ci(a: &str, b: &str) -> std::cmp::Ordering {
    if a == b {
        return std::cmp::Ordering::Equal;
    }
    a.bytes()
        .map(|x| x.to_ascii_lowercase())
        .cmp(b.bytes().map(|x| x.to_ascii_lowercase()))
}

/// §10.13's order: the number, the percentage, the dimensions by unit
/// (ASCII, case-insensitively), then every other child as it was.
pub(super) fn sort(mut children: Vec<Node>) -> Vec<Node> {
    let rank = |n: &Node| match n {
        Node::Value(_, Unit::Number) => 0,
        Node::Value(_, Unit::Percent) => 1,
        Node::Value(..) => 2,
        _ => 3,
    };
    let unit = |n: &Node| match n {
        Node::Value(_, u) => u.name(),
        _ => "",
    };
    // A stable sort keeps the others in their order
    children.sort_by(|a, b| {
        rank(a)
            .cmp(&rank(b))
            .then_with(|| cmp_ascii_ci(unit(a), unit(b)))
    });
    children
}
