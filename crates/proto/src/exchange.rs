//! What installations tell each other through the state repository.
//!
//! One branch per installation, written by that installation only, and one per run, written by its
//! home only. No answer means unknown. Nothing here is a heartbeat, a log or a secret.
use crate::{BoxFuture, Fault, change::Phase};
use kermanich_model::Value;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Path and content.
pub type Files = BTreeMap<String, Vec<u8>>;

/// One branch as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    /// Names this state. The next write must give it.
    pub at: String,
    pub files: Files,
    /// Whose key signed it. `None`: nobody whom we know, and then nothing in it counts.
    pub by: Option<String>,
    /// When it was written, as the writer says.
    pub time: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Written {
    Yes {
        at: String,
    },
    /// Somebody else was faster. Read again.
    Refused,
    /// It may have arrived or not. Read again.
    Unclear(String),
}

/// Git today, object storage perhaps later.
pub trait Exchange: Send + Sync {
    /// `Ok(None)`: the branch does not exist, and that is certain.
    fn read<'a>(&'a self, branch: &'a str) -> BoxFuture<'a, Result<Option<Branch>, Fault>>;
    /// Replaces the files of a branch if it is still at `old`; `None`: it must not exist.
    fn write_if_unchanged<'a>(
        &'a self,
        branch: &'a str,
        old: Option<&'a str>,
        files: &'a Files,
        message: &'a str,
    ) -> BoxFuture<'a, Written>;
    /// Every branch with this prefix, and where it is.
    fn changes<'a>(&'a self, prefix: &'a str) -> BoxFuture<'a, Result<BTreeMap<String, String>, Fault>>;
}

pub fn installation_branch(name: &str) -> String {
    format!("installation/{name}")
}
pub fn run_branch(id: &str) -> String {
    format!("run/{id}")
}

/// `status.yaml` on the branch of an installation. Written only when it changes.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Status {
    pub installation: String,
    pub targets: Vec<TargetStatus>,
}
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TargetStatus {
    pub folder: String,
    pub namespace: String,
    /// Last applied commit.
    pub commit: String,
    /// `healthy`, `changing`, `broken` or `detached`.
    pub health: String,
    pub since: u64,
    /// Running version per `Service`.
    pub versions: BTreeMap<String, String>,
    /// Versions that went back by themselves, with the reason.
    pub rejected: BTreeMap<String, String>,
}

/// `run.yaml` on the branch of a run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunFile {
    pub id: String,
    /// `/shop Promotion/shop`
    pub what: String,
    pub definition: Value,
    pub inputs: Value,
    pub home: String,
    /// Rises with every new home.
    pub term: u64,
    pub phase: Phase,
    pub text: String,
    /// Number of the newest request. It only rises.
    pub number: u64,
    pub requests: Vec<RequestFile>,
    pub started: u64,
}
/// What the home asks. Each installation decides itself whether it does it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestFile {
    pub number: u64,
    /// ID of the step.
    pub step: String,
    /// Installations that have to answer.
    pub to: Vec<String>,
    pub ask: Ask,
    pub asked_at: u64,
    /// Without an answer by then the result is unknown.
    pub deadline: u64,
    /// Once the home has decided it.
    pub outcome: Option<Phase>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Ask {
    /// Raise the pin of `package` in these target folders to `commit`.
    RaisePin { repository: String, package: String, commit: String, targets: Vec<String>, policy: String },
    /// Are these targets at `commit`, settled and healthy for so long?
    Healthy { repository: String, package: String, commit: String, targets: Vec<String>, for_ms: u64 },
}
/// `results/<run>/<number>.yaml` on the branch of an installation. Written once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultFile {
    pub run: String,
    /// The request that this answers.
    pub number: u64,
    pub phase: Phase,
    pub text: String,
    pub at: u64,
}
/// `plans/<repository>/<pull request>.yaml` on the branch of an installation: what a pull request
/// would change here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanFile {
    pub installation: String,
    pub commit: String,
    pub targets: Vec<PlannedTarget>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedTarget {
    pub folder: String,
    pub hash: String,
    /// Why there is no plan.
    pub broken: Vec<String>,
    /// In words, those that lose data first.
    pub lines: Vec<String>,
    /// Without names, for repositories that everybody can read.
    pub counts: BTreeMap<String, u32>,
    pub loses: Vec<String>,
    /// Labels of objects that the plan deletes or replaces.
    pub risky: Vec<String>,
    /// After the merge: what really happened.
    pub happened: Vec<String>,
}
