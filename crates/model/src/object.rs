use crate::{Id, Value};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Wanted,
    /// A delete was ordered and passed the gate, or waits for it.
    Retiring,
    /// Its whole target left Git. Remembered, never deleted.
    Detached,
    Gone,
}

/// Where the present spec came from.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Origin {
    /// ID of the target, if the object comes from Git.
    pub target: Option<Id>,
    pub commit: String,
    pub file: String,
    pub line: u32,
    /// A person or controller, if it does not come from Git.
    pub by: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    Yes,
    No,
    /// Never treated as yes.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Condition {
    pub name: String,
    pub answer: Answer,
    /// Fixed code, such as `ImageNotFound`.
    pub reason: String,
    pub text: String,
    /// What to do about it, when we know.
    pub fix: String,
    /// Milliseconds since 1970.
    pub since: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Object {
    pub id: Id,
    /// `Service`
    pub kind: String,
    /// `core/Service@1.0.0`
    pub definition: String,
    pub namespace: Id,
    pub name: String,
    pub owner: Option<Id>,
    pub origin: Origin,
    /// Complete, with defaults.
    pub spec: Value,
    /// Rises with every change of the spec.
    pub spec_version: u64,
    pub status: Value,
    /// Private to the controller, at most 64 KiB, never secret.
    pub engine_state: Value,
    pub state: State,
    pub conditions: Vec<Condition>,
    /// Number of the store revision that last wrote this object.
    pub revision: u64,
    pub created: u64,
}

impl Object {
    pub fn label(&self) -> String {
        format!("{}/{}", self.kind, self.name)
    }
    pub fn condition(&self, name: &str) -> Option<&Condition> {
        self.conditions.iter().find(|c| c.name == name)
    }
    /// Sets a condition. `since` changes only together with the answer or the reason.
    pub fn set_condition(&mut self, mut c: Condition) {
        match self.conditions.iter_mut().find(|o| o.name == c.name) {
            Some(o) => {
                if o.answer == c.answer && o.reason == c.reason {
                    c.since = o.since;
                }
                *o = c;
            }
            None => self.conditions.push(c),
        }
    }
    pub fn is_ready(&self) -> bool {
        self.state == State::Wanted && self.condition("Ready").is_some_and(|c| c.answer == Answer::Yes)
    }
}
