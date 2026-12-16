//! Manual chapter edits.
//!
//! Format: "chapters" is an array of objects. Each names a target by "at"
//! (0-based index shown by the report) or "text" (exact paragraph text) and an
//! "op": add, remove, rename, level, split, join or delete.
use super::{Error, Result, outline::label};
use serde_json::Value;

pub(super) enum Target {
    At(usize),
    Text(String),
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Op {
    Add,
    Remove,
    Rename,
    Level,
    Split,
    Join,
    Delete,
}
pub(super) struct Edit {
    pub op: Op,
    pub target: Target,
    pub title: Option<String>,
    pub level: Option<u8>,
}

#[derive(Clone)]
pub(super) struct Heading {
    pub level: u8,
    pub label: String,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Brk {
    Auto,
    Force,
    Never,
}
#[derive(Clone)]
pub(super) struct Para {
    pub text: String,
    pub heading: Option<Heading>,
    pub brk: Brk,
}

pub(super) fn parse(value: &Value) -> Result<Vec<Edit>> {
    let list = match value {
        Value::Null => return Ok(Vec::new()),
        Value::Array(list) if list.len() <= 10_000 => list,
        _ => return Err(Error::Invalid),
    };
    list.iter()
        .map(|item| {
            let m = item.as_object().ok_or(Error::Invalid)?;
            let op = match m.get("op").and_then(Value::as_str) {
                Some("add") => Op::Add,
                Some("remove") => Op::Remove,
                Some("rename") => Op::Rename,
                Some("level") => Op::Level,
                Some("split") => Op::Split,
                Some("join") => Op::Join,
                Some("delete") => Op::Delete,
                _ => return Err(Error::Invalid),
            };
            let target = match (m.get("at"), m.get("text")) {
                (Some(at), None) => Target::At(
                    usize::try_from(at.as_u64().ok_or(Error::Invalid)?)
                        .map_err(|_| Error::Invalid)?,
                ),
                (None, Some(Value::String(s))) if !s.trim().is_empty() => Target::Text(s.clone()),
                _ => return Err(Error::Invalid),
            };
            let title = match m.get("title") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) if s.chars().count() <= 500 && !s.trim().is_empty() => {
                    Some(label(s))
                }
                _ => return Err(Error::Invalid),
            };
            let level = match m.get("level") {
                None | Some(Value::Null) => None,
                Some(v) => Some(
                    v.as_u64()
                        .filter(|n| (1..=6).contains(n))
                        .ok_or(Error::Invalid)? as u8,
                ),
            };
            if (op == Op::Rename && title.is_none()) || (op == Op::Level && level.is_none()) {
                return Err(Error::Invalid);
            }
            Ok(Edit {
                op,
                target,
                title,
                level,
            })
        })
        .collect()
}

/// Edits are resolved against the paragraph list as detected, so deleting or
/// adding one never shifts the index used by another.
pub(super) fn apply(mut paras: Vec<Para>, edits: &[Edit]) -> Result<Vec<Para>> {
    let keys = edits
        .iter()
        .any(|e| matches!(e.target, Target::Text(_)))
        .then(|| paras.iter().map(|p| label(&p.text)).collect::<Vec<_>>());
    let mut deleted = vec![false; paras.len()];
    for edit in edits {
        let at = match &edit.target {
            Target::At(i) if *i < paras.len() => *i,
            Target::Text(s) => keys
                .as_ref()
                .and_then(|k| k.iter().position(|p| *p == label(s)))
                .ok_or(Error::Invalid)?,
            _ => return Err(Error::Invalid),
        };
        let para = &mut paras[at];
        match edit.op {
            Op::Add => {
                para.heading = Some(Heading {
                    level: edit.level.unwrap_or(2),
                    label: edit.title.clone().unwrap_or_else(|| label(&para.text)),
                })
            }
            Op::Remove => para.heading = None,
            Op::Rename => {
                let title = edit.title.clone().ok_or(Error::Invalid)?;
                let heading = para.heading.as_mut().ok_or(Error::Invalid)?;
                heading.label = title.clone();
                para.text = title;
            }
            Op::Level => {
                para.heading.as_mut().ok_or(Error::Invalid)?.level = edit.level.unwrap_or(2)
            }
            Op::Split => para.brk = Brk::Force,
            Op::Join => para.brk = Brk::Never,
            Op::Delete => deleted[at] = true,
        }
    }
    let mut keep = deleted.into_iter();
    paras.retain(|_| !keep.next().unwrap_or(false));
    if paras.is_empty() {
        return Err(Error::Text);
    }
    Ok(paras)
}
