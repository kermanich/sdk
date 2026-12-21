//! Questions of the web console that no command asks in this form. They read and change nothing.
use crate::{
    change::ClaimKind,
    health::{Answer, Judgement, Measure},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Question {
    /// Namespace and label of one service. `None`: every service with a rollout that runs, stopped,
    /// or went back.
    Rollouts { of: Option<(String, String)> },
    /// Who may call an object, and whom it may call.
    Network { namespace: String, label: String },
    /// Which version each installation says that it runs.
    Versions,
    /// Copies on one node.
    Machine { name: String },
    /// Open pull requests and those merged lately, with the plans of this installation.
    Pulls,
    /// May whoever asks deploy into all of these? Refused like any other request if not. For the console,
    /// which commits with its own credentials.
    MayDeploy { namespaces: Vec<String> },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Told {
    Rollouts(Vec<RolloutView>),
    Network(NetworkView),
    Versions(Versions),
    Machine(Vec<OnMachine>),
    Pulls(Vec<PullView>),
    /// The answer to `MayDeploy`.
    Allowed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PullView {
    /// `owner/name`
    pub repository: String,
    pub number: u64,
    /// The commit that was planned.
    pub head: String,
    pub branch: String,
    pub planned_at: u64,
    pub targets: Vec<crate::exchange::PlannedTarget>,
    /// The commit that the merge made.
    pub merged: Option<String>,
    pub merged_at: u64,
}

/// One copy on a node.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnMachine {
    pub namespace: String,
    pub object: String,
    pub copy: String,
    pub state: String,
    pub ready: bool,
    pub created: u64,
    /// Volumes that it uses. Their data is on this node, so the copy cannot move.
    pub volumes: Vec<String>,
}

// ---- rollouts ----

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RolloutView {
    pub namespace: String,
    pub object: String,
    pub now: u64,
    pub run: Option<RolloutRun>,
    pub rules: RolloutRules,
    /// What happens now or is waited for, in the words of the rollout.
    pub says: String,
    /// Set when only a person can go on.
    pub fix: String,
    pub wanted_copies: u32,
    /// Versions that have copies or traffic, the new one first.
    pub versions: Vec<VersionView>,
    pub stable: Option<String>,
    /// For a way back by hand.
    pub previous: Option<String>,
    pub rejected: Vec<RejectedView>,
    /// Version that could not be tested, how often that was tried, and when it is tried again.
    pub untested: Option<(String, u32, u64)>,
    pub last: String,
    pub claims: Vec<ClaimView>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RolloutRun {
    pub id: String,
    pub to: String,
    pub from: Option<String>,
    /// `Before`, `Begin`, `First`, `Prepare`, `Move`, `Hold`, `Batch`, `Watch`, `After` or `Back`.
    pub stage: String,
    /// Index into the steps, or of the job.
    pub step: u32,
    pub since: u64,
    pub started: u64,
    /// Since when nobody can tell whether to go on, and why.
    pub stuck: Option<(String, u64)>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RolloutRules {
    /// Percent of the traffic.
    pub steps: Vec<u32>,
    pub first_ms: u64,
    pub hold_ms: u64,
    pub watch_ms: u64,
    pub deadline_ms: u64,
    pub goes_back: bool,
    /// Two versions never run at once, so nothing is tried out beside the old one.
    pub one_only: bool,
    /// Jobs, and how their run for this rollout ended so far.
    pub before: Vec<(String, Option<String>)>,
    pub after: Vec<(String, Option<String>)>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VersionView {
    pub version: String,
    /// Percent of the traffic. `None`: the same for every copy that serves.
    pub weight: Option<u32>,
    pub live: u32,
    pub ready: u32,
    /// Why a copy of it is not ready.
    pub trouble: String,
    pub checks: Vec<CheckView>,
}
/// One limit, and what is known about it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckView {
    pub measure: Measure,
    pub limit: u64,
    /// Nodes that should report.
    pub reporters: u32,
    /// Since the stage began.
    pub answer: Answer,
    pub judgement: Judgement,
    /// Of the last minute. It can fail a version early, and never pass it.
    pub early: Answer,
    /// Everything reports, and there were only too few requests.
    pub quiet: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RejectedView {
    pub version: String,
    pub why: String,
    pub at: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimView {
    pub id: String,
    pub kind: ClaimKind,
    pub value: u32,
    pub until: u64,
    pub by: String,
    pub reason: String,
}

// ---- network ----

#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NetworkView {
    /// False: nothing closes its namespace, so everything may connect to it.
    pub enforced: bool,
    /// It is closed because this installation began closed, not because of a policy.
    #[serde(default)]
    pub by_default: bool,
    /// Labels and namespaces of the policies that exist.
    pub policies: Vec<(String, String)>,
    pub callers: Vec<Way>,
    pub callees: Vec<Way>,
}
/// One permission, seen from one of its ends.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Way {
    /// Namespace and label of the program at the other end.
    pub who: Option<(String, String)>,
    /// The other end in words if it is no program of ours.
    pub what: String,
    /// `None`: all.
    pub port: Option<u16>,
    pub udp: bool,
    pub because: Because,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub struct Because {
    pub namespace: String,
    pub object: String,
    /// `spec.uses.0`, or why without any line.
    pub path: String,
    /// Where the object is written. Empty for objects that a controller made.
    pub file: String,
    pub line: u32,
}

// ---- versions ----

#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Versions {
    pub installation: String,
    pub installations: Vec<InstallationView>,
    pub promotions: Vec<PromotionView>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallationView {
    pub name: String,
    /// When it wrote this. It writes only when something changes.
    pub told: u64,
    pub targets: Vec<crate::exchange::TargetStatus>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromotionView {
    pub namespace: String,
    pub object: String,
    pub package: String,
    /// Commit that the last run brings.
    pub newest: String,
    pub groups: Vec<GroupView>,
    /// Why the groups could not be read.
    pub trouble: String,
    /// Commit of the package that each folder asks for. A folder that is missing has not said it.
    pub pins: BTreeMap<String, String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupView {
    pub name: String,
    pub policy: String,
    /// Folder and installation.
    pub targets: BTreeMap<String, String>,
}
