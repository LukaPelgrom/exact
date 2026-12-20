//! Optional relational response predicates for `LLP 1172.008` E12 module and actor
//! schemas (`LLP 1196` D4). Evaluated in the equality/linear fragment over
//! `request.<field>` and `reply.<field>`.
#![forbid(unsafe_code)]

use crate::ModuleSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::collections::BTreeMap;

/// Comparison operator admitted in relational response predicates (D3b equality/linear fragment).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PredicateOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// Operand of a relational response predicate referencing `request`, `reply`, or a literal.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum PredicateTerm {
    RequestField { field: String },
    ReplyField { field: String },
    IntLit { value: i64 },
    StrLit { value: String },
    BoolLit { value: bool },
}

/// One optional relational response predicate attached to a module/actor operation (`LLP 1196` D4).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ResponsePredicate {
    pub name: String,
    pub operation: String,
    pub lhs: PredicateTerm,
    pub op: PredicateOp,
    pub rhs: PredicateTerm,
    /// When true, enforced fail-closed at `deliver` (`protocol.violation`) in both dev and release.
    #[serde(default)]
    pub admission: bool,
}

/// Module schema paired with optional relational `response_predicates` (`LLP 1196` D4).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProtocolSchema {
    #[serde(flatten)]
    pub schema: ModuleSchema,
    #[serde(default)]
    pub response_predicates: Vec<ResponsePredicate>,
}

impl ProtocolSchema {
    pub fn from_toml(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| format!("protocol schema parse error: {e}"))
    }

    pub fn predicates_for(&self, operation: &str) -> Vec<&ResponsePredicate> {
        self.response_predicates
            .iter()
            .filter(|p| p.operation == operation)
            .collect()
    }

    /// Validate that every response predicate references a declared operation,
    /// declared request/reply fields, and numeric types for ordered comparisons.
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        for pred in &self.response_predicates {
            let Some(op) = self
                .schema
                .operations
                .iter()
                .find(|o| o.name == pred.operation)
            else {
                errors.push(format!(
                    "predicate `{}` references unknown operation `{}`",
                    pred.name, pred.operation
                ));
                continue;
            };
            let ordered = matches!(
                pred.op,
                PredicateOp::Lt | PredicateOp::Le | PredicateOp::Gt | PredicateOp::Ge
            );
            for (side, term) in [("lhs", &pred.lhs), ("rhs", &pred.rhs)] {
                match term {
                    PredicateTerm::RequestField { field } => {
                        match op.args.iter().find(|a| a.name == *field) {
                            None => errors.push(format!(
                                "predicate `{}` {side} references unknown request field `{}` on `{}`",
                                pred.name, field, pred.operation
                            )),
                            Some(arg) if ordered && !is_numeric_type(&arg.ty) => {
                                errors.push(format!(
                                    "predicate `{}` {side} uses ordered comparison on non-numeric request field `{}`",
                                    pred.name, field
                                ))
                            }
                            Some(_) => {}
                        }
                    }
                    PredicateTerm::ReplyField { field } => {
                        if let crate::TypeRef::Named { name } = &op.result {
                            if let Some(shape) = self.schema.shapes.iter().find(|s| s.name == *name)
                            {
                                match shape.fields.iter().find(|f| f.name == *field) {
                                    None => errors.push(format!(
                                        "predicate `{}` {side} references unknown reply field `{}` on shape `{name}`",
                                        pred.name, field
                                    )),
                                    Some(f) if ordered && !is_numeric_type(&f.ty) => {
                                        errors.push(format!(
                                            "predicate `{}` {side} uses ordered comparison on non-numeric reply field `{}`",
                                            pred.name, field
                                        ))
                                    }
                                    Some(_) => {}
                                }
                            }
                        }
                    }
                    PredicateTerm::StrLit { .. } | PredicateTerm::BoolLit { .. } if ordered => {
                        errors.push(format!(
                            "predicate `{}` {side} uses ordered comparison on non-numeric literal",
                            pred.name
                        ));
                    }
                    PredicateTerm::IntLit { .. }
                    | PredicateTerm::StrLit { .. }
                    | PredicateTerm::BoolLit { .. } => {}
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

fn is_numeric_type(ty: &crate::TypeRef) -> bool {
    matches!(
        ty,
        crate::TypeRef::Int { .. } | crate::TypeRef::Float { .. }
    )
}

enum ResolvedTerm<'a> {
    Json(&'a Json),
    Int(i64),
    Str(&'a str),
    Bool(bool),
}

impl ResolvedTerm<'_> {
    fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Json(v) => v.as_f64(),
            Self::Int(n) => Some(*n as f64),
            Self::Str(_) | Self::Bool(_) => None,
        }
    }

    fn equals(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Json(a), Self::Json(b)) => a == b,
            (Self::Int(a), Self::Int(b)) => a == b,
            (Self::Str(a), Self::Str(b)) => a == b,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Json(j), Self::Int(n)) | (Self::Int(n), Self::Json(j)) => {
                matches!(j, Json::Number(num) if *num == serde_json::Number::from(*n))
            }
            (Self::Json(j), Self::Str(s)) | (Self::Str(s), Self::Json(j)) => j.as_str() == Some(*s),
            (Self::Json(j), Self::Bool(b)) | (Self::Bool(b), Self::Json(j)) => {
                j.as_bool() == Some(*b)
            }
            _ => false,
        }
    }
}

fn resolve_term<'a>(
    term: &'a PredicateTerm,
    request: &'a BTreeMap<String, Json>,
    reply: &'a Json,
) -> Option<ResolvedTerm<'a>> {
    match term {
        PredicateTerm::RequestField { field } => request.get(field).map(ResolvedTerm::Json),
        PredicateTerm::ReplyField { field } => {
            reply.as_object()?.get(field).map(ResolvedTerm::Json)
        }
        PredicateTerm::IntLit { value } => Some(ResolvedTerm::Int(*value)),
        PredicateTerm::StrLit { value } => Some(ResolvedTerm::Str(value.as_str())),
        PredicateTerm::BoolLit { value } => Some(ResolvedTerm::Bool(*value)),
    }
}

/// Evaluate a relational response predicate against `(request_args, reply_json)`.
/// Missing or non-numeric ordered fields fail closed (`false`).
pub fn evaluate_response_predicate(
    pred: &ResponsePredicate,
    request: &BTreeMap<String, Json>,
    reply: &Json,
) -> bool {
    let (Some(lhs), Some(rhs)) = (
        resolve_term(&pred.lhs, request, reply),
        resolve_term(&pred.rhs, request, reply),
    ) else {
        return false;
    };
    match pred.op {
        PredicateOp::Eq => lhs.equals(&rhs),
        PredicateOp::Ne => !lhs.equals(&rhs),
        PredicateOp::Lt | PredicateOp::Le | PredicateOp::Gt | PredicateOp::Ge => {
            let (Some(a), Some(b)) = (lhs.as_f64(), rhs.as_f64()) else {
                return false;
            };
            if !a.is_finite() || !b.is_finite() {
                return false;
            }
            match pred.op {
                PredicateOp::Lt => a < b,
                PredicateOp::Le => a <= b,
                PredicateOp::Gt => a > b,
                PredicateOp::Ge => a >= b,
                _ => unreachable!(),
            }
        }
    }
}
