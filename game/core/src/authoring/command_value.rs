//! Command defaults and endpoint payloads share one extent check over canonical bytes.
use super::{Description, Form, Node};
use crate::data::Reader;
use std::fmt;

#[derive(Clone, Copy)]
enum Number {
    Unsigned(u64),
    Signed(i64),
    Real(f64),
    /// An `f32` field, compared with its extent's ends as the field holds them.
    Real32(f32),
}
impl Number {
    fn within(self, lo: f64, hi: f64) -> bool {
        match self {
            Self::Unsigned(v) => {
                (lo <= 0.0 || (lo < 18446744073709551616.0 && v >= lo.ceil() as u64))
                    && (hi >= 18446744073709551616.0 || (hi >= 0.0 && v <= hi.floor() as u64))
            }
            Self::Signed(v) => {
                (lo <= -9223372036854775808.0
                    || (lo < 9223372036854775808.0 && v >= lo.ceil() as i64))
                    && (hi >= 9223372036854775808.0
                        || (hi >= -9223372036854775808.0 && v <= hi.floor() as i64))
            }
            Self::Real(v) => v.is_finite() && v >= lo && v <= hi,
            Self::Real32(v) => v.is_finite() && v >= lo as f32 && v <= hi as f32,
        }
    }
}
impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsigned(v) => v.fmt(f),
            Self::Signed(v) => v.fmt(f),
            Self::Real(v) => v.fmt(f),
            Self::Real32(v) => v.fmt(f),
        }
    }
}

impl Description {
    /// Checks a canonical command payload, including nested and defaulted fields.
    /// Refuses malformed bytes or an extent violation, naming its field and value.
    pub fn check_command_value(&self, node: u32, bytes: &[u8]) -> Result<(), String> {
        let mut reader = Reader::new(bytes);
        self.command_value(node, &mut reader, "value", 0)?;
        reader
            .finish()
            .map_err(|e| format!("{e}; fix: encode one complete command value"))
    }

    fn command_value(
        &self,
        node: u32,
        r: &mut Reader<'_>,
        path: &str,
        depth: usize,
    ) -> Result<Option<Number>, String> {
        let invalid =
            || format!("{path}: invalid command shape; fix: export the description again");
        if depth >= self.nodes.len() {
            return Err(invalid());
        }
        macro_rules! read {
            ($method:ident) => {
                r.$method()
                    .map_err(|e| format!("{path}: {e}; fix: encode the declared value"))?
            };
        }
        let value = match self.nodes.get(node as usize).ok_or_else(invalid)? {
            Node::Leaf(0) => {
                read!(bool);
                None
            }
            Node::Leaf(1) => Some(Number::Unsigned(read!(u8).into())),
            Node::Leaf(2) => Some(Number::Unsigned(read!(u16).into())),
            Node::Leaf(3) => Some(Number::Unsigned(read!(u32).into())),
            Node::Leaf(4) => Some(Number::Unsigned(read!(u64))),
            Node::Leaf(5) => Some(Number::Signed(read!(i8).into())),
            Node::Leaf(6) => Some(Number::Signed(read!(i16).into())),
            Node::Leaf(7) => Some(Number::Signed(read!(i32).into())),
            Node::Leaf(8) => Some(Number::Signed(read!(i64))),
            Node::Leaf(9) => Some(Number::Real32(read!(f32))),
            Node::Leaf(10) => Some(Number::Real(read!(f64))),
            Node::Leaf(_) => return Err(invalid()),
            Node::Str(_) => {
                read!(str);
                None
            }
            Node::Hint { node, extent, .. } => {
                let number = self.command_value(*node, r, path, depth + 1)?;
                if let Some([lo, hi]) = extent {
                    let value = number.ok_or_else(invalid)?;
                    if !value.within(*lo, *hi) {
                        return Err(format!("{path}: {value} is outside extent {lo}..={hi}; fix: write a value from {lo} through {hi}"));
                    }
                }
                number
            }
            Node::Record(_, _, form, members) => {
                let mut value = None;
                for member in members {
                    value = self.command_value(
                        member.node,
                        r,
                        &format!("{path}.{}", member.name),
                        depth + 1,
                    )?;
                }
                if *form == Form::Positional && members.len() == 1 {
                    value
                } else {
                    None
                }
            }
            Node::Enum(_, _, members) => {
                let tag = read!(u32);
                let member = members.iter().find(|m| m.tag == tag).ok_or_else(invalid)?;
                self.command_value(
                    member.node,
                    r,
                    &format!("{path}.{}", member.name),
                    depth + 1,
                )?;
                None
            }
            Node::Option(item) => {
                if read!(bool) {
                    self.command_value(*item, r, path, depth + 1)?;
                }
                None
            }
            Node::Seq { item, .. } | Node::Array { item, .. } => {
                let n = match &self.nodes[node as usize] {
                    Node::Array { n, .. } => *n,
                    _ => read!(u32),
                };
                for index in 0..n {
                    let before = r.position();
                    self.command_value(*item, r, &format!("{path}[{index}]"), depth + 1)?;
                    if r.position() == before {
                        break;
                    }
                }
                None
            }
        };
        Ok(value)
    }
}
