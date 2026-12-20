//! Which URLs a named route can construct under LLP 1212.002 D3.
use super::*;
use contract_syntax::{RouteDecl, RoutePathParamDecl, RouteRedirectDecl};
use exact_route::loc::{parts, plain_pattern};

pub(super) struct Pattern<'a> {
    path: &'a str,
    types: &'a [RoutePathParamDecl],
    pages: Option<&'a [String]>,
}

impl<'a> Pattern<'a> {
    pub(super) fn route(row: &'a RouteDecl, pages: Option<&'a [String]>) -> Self {
        Self {
            path: &row.pattern,
            types: &row.path_params,
            pages,
        }
    }

    pub(super) fn redirect(row: &'a RouteRedirectDecl) -> Self {
        Self {
            path: &row.from_pattern,
            types: &row.typed_params,
            pages: None,
        }
    }

    fn admits(&self, segment: &str, value: &str, file: &File) -> bool {
        let Some(name) = segment.strip_prefix(':') else {
            return segment == value;
        };
        self.pages
            .is_none_or(|pages| pages.iter().any(|p| p == value))
            && self
                .types
                .iter()
                .find(|p| p.name == name)
                .is_none_or(|p| validate_typed_param(value, &p.kind, file).is_ok())
    }

    pub(super) fn parts(&self) -> impl Iterator<Item = &str> {
        self.path.split('/').filter(|s| !s.is_empty())
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.parts().count() == other.parts().count()
            && self
                .parts()
                .zip(other.parts())
                .all(|(a, b)| a.starts_with(':') || b.starts_with(':') || a == b)
    }

    // Redirects must be structurally disjoint even when their types exclude
    // all common values. Cite a URL only if both domains admit it.
    pub(super) fn redirect_overlap(&self, other: &Self, file: &File) -> Option<String> {
        self.overlaps(other).then(|| {
            self.example(other, file).map_or_else(
                || "have overlapping patterns".into(),
                |url| format!("both match {url}"),
            )
        })
    }

    fn example(&self, other: &Self, file: &File) -> Option<String> {
        let mut path = String::new();
        for (a, b) in self.parts().zip(other.parts()) {
            let literals = [a, b];
            let enums = file
                .enums
                .iter()
                .flat_map(|e| e.variants.iter().map(|v| v.name.as_str()));
            let pages = [self.pages, other.pages]
                .into_iter()
                .flatten()
                .flatten()
                .map(String::as_str);
            let literal = literals.into_iter().filter(|s| !s.starts_with(':'));
            let value = literal
                .chain(["x", "0", "true", "false"])
                .chain(enums)
                .chain(pages)
                .find(|v| self.admits(a, v, file) && other.admits(b, v, file))?;
            path.push('/');
            if literals.contains(&value) {
                path.push_str(value);
            } else {
                path.push_str(&exact_route::encode_uri_component(value));
            }
        }
        Some(exact_route::canonical(&path))
    }
}

/// Diagnose the first offending pair without changing the row name in the
/// lookup error, which locates the later declaration in the source file.
pub fn conflict(
    file: &File,
    table: &exact_route::Table,
    later: Option<&str>,
    reserved: bool,
) -> Option<String> {
    use exact_route::loc::{check_reserved_path_patterns, PathPattern};
    let rows = &file.routes.as_ref()?.rows;
    // A table-wide refusal with static pages concerns two captures. A
    // literal and a later capture can still share the literal's URL.
    let captures_only = later.is_none() && table.routes.iter().any(|r| r.allowed_values.is_some());
    let nonplain = rows
        .iter()
        .find(|r| !r.notfound && !plain_pattern(&r.pattern));
    let pages = |i: usize| {
        table
            .routes
            .get(i)
            .and_then(|r| r.allowed_values.as_deref())
    };
    for (i, row) in rows.iter().enumerate() {
        if row.notfound || later.is_some_and(|name| name != row.name) {
            continue;
        }
        for (j, first) in rows[..i].iter().enumerate().filter(|(_, r)| !r.notfound) {
            if captures_only && !(first.pattern.contains("/:") && row.pattern.contains("/:")) {
                continue;
            }
            let a_key = exact_route::loc::url::web_path_key(&first.pattern, true)?;
            let b_key = exact_route::loc::url::web_path_key(&row.pattern, true)?;
            let a = Pattern {
                path: &a_key,
                ..Pattern::route(first, pages(j))
            };
            let b = Pattern {
                path: &b_key,
                ..Pattern::route(row, pages(i))
            };
            if !a.overlaps(&b) {
                continue;
            }
            let pair = [first, row].map(|r| PathPattern {
                name: &r.name,
                pattern: &r.pattern,
                params: &[],
            });
            let needs_plain =
                nonplain.filter(|_| first.pattern.contains("/:") && row.pattern.contains("/:"));
            if reserved && needs_plain.is_none() && check_reserved_path_patterns(&pair).is_ok() {
                continue;
            }
            let Some(url) = a.example(&b, file) else {
                continue;
            };
            let fix = if let Some(offender) = needs_plain {
                format!("Overlapping capture routes need plain literal segments throughout the table. Use only ASCII letters, digits, -, ., _ or ~ in {} or choose disjoint patterns.", offender.name)
            } else if reserved {
                "Use disjoint patterns on native targets. On the web, declare the route with the leftmost distinguishing literal first.".into()
            } else {
                "Choose disjoint patterns.".into()
            };
            return Some(format!(
                "{} and {} both match {url}. {fix}",
                first.name, row.name
            ));
        }
    }
    None
}

/// Positional arguments that must all equal their literals to take a path.
pub type Reservation<'a> = Vec<(usize, &'a str)>;

enum Constant {
    Number(f64),
    Text(String),
}

impl Constant {
    fn text(self) -> String {
        match self {
            Self::Number(n) => exact_num::js(n),
            Self::Text(s) => s,
        }
    }
}

fn constant(value: &Expr) -> Option<Constant> {
    use Constant::*;
    match value {
        Expr::Number(n, _) => Some(Number(*n)),
        Expr::Str(s, _) => Some(Text(s.clone())),
        Expr::Bool(b, _) => Some(Text(b.to_string())),
        Expr::Unary(UnOp::Neg, n, _) => match constant(n)? {
            Number(n) => Some(Number(-n)),
            _ => None,
        },
        Expr::Binary(BinOp::Add, a, b, _) => match (constant(a)?, constant(b)?) {
            (Number(a), Number(b)) => Some(Number(a + b)),
            (Text(a), Text(b)) => Some(Text(a + &b)),
            _ => None,
        },
        Expr::Template(parts, _) => parts
            .iter()
            .map(|p| match p {
                TemplatePart::Text(t) => Some(t.clone()),
                TemplatePart::Expr(e) => Some(constant(e)?.text()),
            })
            .collect::<Option<_>>()
            .map(Text),
        Expr::Ternary(test, yes, no, _) => {
            let choose = contract_syntax::class::eval_const_bool(test)?;
            constant(if choose { yes } else { no })
        }
        Expr::Typed(e, ..) => constant(e),
        _ => None,
    }
}

/// Earlier rows that could own this path given the arguments known at build time.
pub fn reservations<'a>(
    table: &'a exact_route::Table,
    args: &[Expr],
    span: Span,
) -> Result<Vec<Reservation<'a>>, TypeError> {
    let [Expr::Str(name, _), values @ ..] = args else {
        return Ok(Vec::new());
    };
    let named = |r: &exact_route::Route| !r.notfound && &r.name == name;
    let Some(index) = table.routes.iter().position(named) else {
        return Ok(Vec::new());
    };
    let pattern = &table.routes[index].pattern;
    let mut result = Vec::new();
    'row: for earlier in &table.routes[..index] {
        if earlier.notfound || parts(&earlier.pattern).count() != parts(pattern).count() {
            continue;
        }
        let mut tests = Vec::new();
        let mut path = String::new();
        let mut input = values.iter().enumerate();
        for (part, other) in parts(pattern).zip(parts(&earlier.pattern)) {
            path.push('/');
            let capture = other.starts_with(':');
            if part.starts_with(':') {
                let Some((i, value)) = input.next() else {
                    continue 'row;
                };
                if let Some(value) = constant(value).map(Constant::text) {
                    if !capture && other != value {
                        continue 'row;
                    }
                    path.push_str(&exact_route::encode_uri_component(&value));
                } else if capture {
                    path.push('x');
                } else {
                    path.push_str(other);
                    tests.push((i, other));
                }
            } else if capture || part == other {
                path.push_str(part);
            } else {
                continue 'row;
            }
        }
        if tests.is_empty() {
            return err(
                "route-unknown",
                format!("path(\"{name}\", ...) opens another destination. {path} is reserved for {}. Choose a different path value.", earlier.name),
                span,
            );
        }
        result.push(tests);
    }
    Ok(result)
}

/// Use the extended path check only when two capture rows can match one URL.
pub fn overlapping_captures(routes: &contract_syntax::RoutesDecl) -> bool {
    let paths = routes
        .rows
        .iter()
        .filter(|r| !r.notfound)
        .map(|r| r.pattern.as_str());
    paths.clone().all(plain_pattern) && exact_route::loc::overlapping_captures(paths)
}
