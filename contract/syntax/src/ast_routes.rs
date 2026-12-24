//! Declarative typed `routes` AST nodes (`LLP 1038` D2, `LLP 1209` D2).

use crate::ast::{Attr, Expr};
use crate::Span;

/// Declared type of a route path or query parameter (`LLP 1209` D1/D2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteParamKindAst {
    /// Unbounded string (`string`).
    Text,
    /// Binary64-safe unsigned integer (`uint`, `0..=2^53-1`).
    SafeUint,
    /// Binary64-safe signed integer (`int`, `-(2^53-1)..=2^53-1`).
    SafeInt,
    /// Boolean (`bool`, `"true" | "false"`).
    Bool,
    /// Named closed enum declared in the same file.
    Enum(String),
}

/// As a `routes` row writes it: `uint`, or the enum's name.
impl std::fmt::Display for RouteParamKindAst {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Text => "string",
            Self::SafeUint => "uint",
            Self::SafeInt => "int",
            Self::Bool => "bool",
            Self::Enum(name) => name,
        })
    }
}

/// One typed path parameter extracted from a route pattern (e.g. `:id: uint`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutePathParamDecl {
    /// Parameter name without leading `:`.
    pub name: String,
    /// Declared parameter type.
    pub kind: RouteParamKindAst,
    /// Where.
    pub span: Span,
}

/// One route-scoped typed query parameter (e.g. `?edit: bool = false`, `?tab: string identity`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteQueryParamDecl {
    /// Query key name.
    pub name: String,
    /// Declared parameter type.
    pub kind: RouteParamKindAst,
    /// Optional literal default spelling (when omitted, parameter is optional).
    pub default_value: Option<String>,
    /// Whether changing this query parameter on `replace` mints a fresh `VisitId`.
    pub identity: bool,
    /// Where.
    pub span: Span,
}

/// One static single-hop redirect row (`redirect "/n/:id: uint" -> note`, `LLP 1209` D1/D2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteRedirectDecl {
    /// Normalized source pattern (without inline `: type` annotations).
    pub from_pattern: String,
    /// Typed path captures extracted from `from_pattern`.
    pub typed_params: Vec<RoutePathParamDecl>,
    /// Target route name.
    pub to_route: String,
    /// HTTP redirect status (`301`, `302`, `307`, or `308`; default `302`).
    pub status: u32,
    /// Where.
    pub span: Span,
}

/// One synchronous two-state guard (`when <cond> else redirect <target>`, `LLP 1209` D1/D2).
#[derive(Debug, Clone, PartialEq)]
pub struct RouteGuardDecl {
    /// Pure synchronous boolean predicate expression.
    pub condition: Expr,
    /// Target route name when `condition` evaluates to `false`.
    pub redirect_to: String,
    /// Where.
    pub span: Span,
}

/// `routes <slot>` with rows and static redirects in declaration order. @ref LLP 1038 D2, LLP 1209 D2.
#[derive(Debug, Clone, PartialEq)]
pub struct RoutesDecl {
    /// The root slot filled at launch.
    pub slot: String,
    /// Optional header fields (`back="back"`, `shell=ShopShell`).
    pub fields: Vec<Attr>,
    /// The table, flattened from indentation.
    pub rows: Vec<RouteDecl>,
    /// Static acyclic single-hop redirects declared inside `routes`.
    pub redirects: Vec<RouteRedirectDecl>,
    /// Where.
    pub span: Span,
}

impl RoutesDecl {
    /// Components the outlet can draw, with the route or field that names each one.
    pub fn components(&self) -> impl Iterator<Item = (&str, Span)> {
        let screens = self
            .rows
            .iter()
            .filter_map(|r| Some((r.component.as_deref()?, r.span)));
        let fields = self
            .fields
            .iter()
            .chain(self.rows.iter().flat_map(|r| &r.fields))
            .filter(|f| matches!(f.name.as_str(), "shell" | "pending" | "empty"))
            .filter_map(|f| match &f.value {
                Expr::Ident(name, _) => Some((name.as_str(), f.span)),
                _ => None,
            });
        screens.chain(fields)
    }
}

/// One route line. Parent indices refer to earlier rows of the same table.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteDecl {
    /// Route name, or `notfound` for the fallback.
    pub name: String,
    /// Normalized absolute pattern (without inline `: type` annotations); empty for `notfound`.
    pub pattern: String,
    /// Enclosing route, if any.
    pub parent: Option<usize>,
    /// A tab root.
    pub tab: bool,
    /// The bare fallback line.
    pub notfound: bool,
    /// Adaptive multi-pane split modifier on a parent route (`LLP 1212.000` D2).
    pub split: bool,
    /// Optional presentation keyword (`modal`, `fullscreen`, or `modal-on-compact`).
    pub presentation: Option<String>,
    /// Optional screen component bound to this route (LLP 1209 D2).
    pub component: Option<String>,
    /// Typed path parameters parsed from `:name: type` segments in the pattern.
    pub path_params: Vec<RoutePathParamDecl>,
    /// Route-scoped typed query parameters (`?edit: bool = false & sort: string = "relevance"`).
    pub query_params: Vec<RouteQueryParamDecl>,
    /// Optional synchronous two-state guard (`when <pred> else redirect <target>`).
    pub guard: Option<RouteGuardDecl>,
    /// Policy and route fields after the pattern (`render=build`, `activate=idle`,
    /// `paint=settled`, `pages=source()`, `scroll="id"`, `detents="medium,large"`).
    pub fields: Vec<Attr>,
    /// Where.
    pub span: Span,
}

/// The path or query parameter a route passes to one prop of its component.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteParam<'a> {
    /// Declared type; an untyped path parameter is `string`.
    pub kind: &'a RouteParamKindAst,
    /// A query parameter's default, as written.
    pub default_value: Option<&'a str>,
    /// Whether the value comes from the query.
    pub is_query: bool,
    /// Where.
    pub span: Span,
}

impl RouteDecl {
    /// The parameter called `name`. The path is read before the query.
    pub fn param(&self, name: &str) -> Option<RouteParam<'_>> {
        let captured = |part: &str| part.strip_prefix(':') == Some(name);
        if self.pattern.split('/').any(captured) {
            let typed = self.path_params.iter().find(|p| p.name == name);
            return Some(RouteParam {
                kind: typed.map_or(&RouteParamKindAst::Text, |p| &p.kind),
                default_value: None,
                is_query: false,
                span: typed.map_or(self.span, |p| p.span),
            });
        }
        let query = self.query_params.iter().find(|q| q.name == name)?;
        Some(RouteParam {
            kind: &query.kind,
            default_value: query.default_value.as_deref(),
            is_query: true,
            span: query.span,
        })
    }
}
