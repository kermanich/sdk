//! What the command line asks the core.
use crate::{node::SessionEvent, secrets::Hidden};
use kermanich_model::{Id, Object, PlanLine, Value};
use serde::{Deserialize, Serialize};

/// File name and content, relative to the target's repository.
pub type Files = Vec<(String, Vec<u8>)>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Request {
    Status,
    /// Plans local files for a target folder. Changes nothing.
    Plan {
        files: Files,
        target: String,
    },
    /// Applies local files. `expect` is the hash of a plan somebody has seen.
    Apply {
        files: Files,
        target: String,
        expect: Option<String>,
    },
    Sync {
        target: Option<String>,
    },
    /// `namespace` is a path such as `/shop`; `None` means all.
    List {
        kind: Option<String>,
        namespace: Option<String>,
    },
    Get {
        namespace: String,
        label: String,
    },
    Copies {
        namespace: String,
        label: String,
    },
    Why {
        namespace: String,
        label: String,
    },
    History {
        namespace: String,
        label: String,
        limit: u32,
    },
    Explain {
        path: String,
    },
    Run {
        namespace: String,
        job: String,
        parameters: Vec<(String, String)>,
    },
    SetSecret {
        namespace: String,
        name: String,
        keys: Vec<(String, Hidden)>,
    },
    /// What `Allow` would permit, in words.
    Operation {
        id: String,
    },
    Allow {
        id: String,
        plan_hash: String,
    },
    Answer {
        question: String,
        choice: String,
    },
    AcceptHistory {
        target: String,
        commit: String,
    },
    /// Streams `Reply::Session`.
    Logs {
        namespace: String,
        label: String,
        container: Option<String>,
        tail: u32,
        follow: bool,
    },
    Exec {
        namespace: String,
        label: String,
        container: Option<String>,
        command: Vec<String>,
        input: Vec<u8>,
    },
    Undelete {
        namespace: String,
        label: String,
    },
    /// Starts an operation of the definition, such as `rotate` of a `Postgres`.
    Operate {
        namespace: String,
        label: String,
        operation: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Reply {
    Done(String),
    Status(Value),
    Plan(Plan),
    Objects { revision: u64, objects: Vec<Listed> },
    Copies(Vec<Value>),
    Why(Vec<WhyLine>),
    History(Vec<AuditEntry>),
    Text(String),
    Operation(Operation),
    Session(SessionEvent),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub hash: String,
    pub target: String,
    pub lines: Vec<PlanLine>,
    /// Things a person has to permit, with the ID for `kermanich allow`.
    pub waits_for: Vec<Operation>,
    pub notes: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Operation {
    pub id: String,
    pub object: String,
    pub step: String,
    pub plan_hash: String,
    /// Exactly what will be lost.
    pub loses: Vec<String>,
    pub state: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    pub namespace: String,
    pub object: Object,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhyLine {
    pub what: String,
    pub cause: String,
    pub next: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub number: u64,
    pub at: u64,
    pub who: String,
    pub object: Option<Id>,
    pub label: String,
    pub what: String,
    pub detail: Value,
}
