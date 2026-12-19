use crate::{Loss, Value};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    None,
    Create,
    Change,
    Restart,
    Replace,
    Delete,
    Move,
    /// Its target left Git. Nothing is deleted.
    Detach,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Certainty {
    Exact,
    Estimated,
    UnknownUntil(String),
    CannotCheck(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanLine {
    /// `Service/shop`
    pub object: String,
    pub action: Action,
    /// Dotted path for a changed field, empty for the whole object.
    pub path: String,
    pub before: Value,
    pub after: Value,
    pub certainty: Certainty,
    pub why: String,
    pub downtime_seconds: u32,
    pub loss: Loss,
}

impl PlanLine {
    pub fn new(object: impl Into<String>, action: Action) -> PlanLine {
        PlanLine {
            object: object.into(),
            action,
            path: String::new(),
            before: Value::Null,
            after: Value::Null,
            certainty: Certainty::Exact,
            why: String::new(),
            downtime_seconds: 0,
            loss: Loss::Nothing,
        }
    }
}
