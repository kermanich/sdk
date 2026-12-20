//! What is asked of an installation and takes time: operations, claims and workflow runs.
use crate::approval::Lost;
use kermanich_model::Value;
use serde::{Deserialize, Serialize};

/// Who wants it, and why.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Asked {
    pub by: String,
    pub from: AskedFrom,
    pub reason: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AskedFrom {
    Person,
    Commit,
    Run,
    #[default]
    Controller,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Phase {
    #[default]
    Planned,
    /// For a signature or an answer.
    WaitsForPerson,
    Running,
    Done,
    Failed,
    /// Nobody can find out whether it happened. Stays visible until a person decides.
    Unknown,
    Cancelled,
}
impl Phase {
    pub fn is_over(self) -> bool {
        matches!(self, Phase::Done | Phase::Failed | Phase::Cancelled)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    pub phase: Phase,
    pub started: u64,
    pub ended: u64,
    pub text: String,
}

/// Something that a person holds on an object for a time. It blocks nothing else, and everything
/// respects it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ClaimKind {
    /// A rollout or run stays at its step. It still goes back when the version is bad.
    Pause,
    /// No new version and no other planned change. What runs is kept running.
    Freeze,
    /// Nothing of it is deleted.
    Hold,
    /// At least `value` copies.
    Scale,
}
impl ClaimKind {
    pub const ALL: [(&'static str, ClaimKind); 4] = [
        ("pause", ClaimKind::Pause),
        ("freeze", ClaimKind::Freeze),
        ("hold", ClaimKind::Hold),
        ("scale", ClaimKind::Scale),
    ];
    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|x| x.1 == self).map_or("", |x| x.0)
    }
}
pub const CLAIM_MS: u64 = 24 * 3_600_000;
pub const CLAIM_MAX_MS: u64 = 7 * CLAIM_MS;

/// `op-7f3a`: one thing that was asked of one object, stored with everything that became of it.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Details {
    pub name: String,
    pub input: Value,
    pub asked: Asked,
    pub phase: Phase,
    pub steps: Vec<Step>,
    pub result: String,
    /// For claims: when it ends by itself.
    pub expires: Option<u64>,
    pub created: u64,
    pub ended: u64,
    /// With identities, as it would be signed.
    pub lost: Vec<Lost>,
    /// Who signed, and whether a security key showed that somebody touched it.
    pub signed_by: Vec<String>,
}

/// What a person does about a rollout, with a reason that is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RolloutOrder {
    /// To the version before, now.
    Back,
    /// Try a rejected version again.
    Retry,
    /// Go on although the numbers are unknown or bad.
    Skip,
}

/// A run of a `Workflow` or a `Promotion`, for lists.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunView {
    pub id: String,
    pub namespace: String,
    /// `Workflow/release-shop`
    pub object: String,
    pub phase: Phase,
    pub inputs: Value,
    pub steps: Vec<Step>,
    pub text: String,
    pub started: u64,
    pub ended: u64,
    pub asked: Asked,
    /// For a run over several installations: the one that decides.
    pub home: String,
    /// Installations whose answer is missing.
    pub waits_for: Vec<String>,
}
