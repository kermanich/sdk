//! What exists only in installations for tests: patches over what Git says, and later pools of environments.
//! `core/spec15-test-environments.md`.
use kermanich_model::Value;
use serde::{Deserialize, Serialize};

/// How long a patch lies there if nobody says it, and how long at most. As with claims.
pub const PATCH_MS: u64 = 2 * 3_600_000;
pub const PATCH_MAX_MS: u64 = 7 * 24 * 3_600_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum EnvRequest {
    /// Changes what runs for a while, without Git. Answered with `Reply::Plan`.
    Patch {
        what: PatchOf,
        /// 0: `PATCH_MS`.
        for_ms: u64,
        /// Only show what it would do.
        plan: bool,
    },
    /// Takes patches away and puts back what was there. Answered with `Reply::Plan`.
    DropPatch {
        /// A namespace of the target.
        namespace: String,
        /// `None`: all of them.
        number: Option<u32>,
        plan: bool,
    },
    /// Reads only.
    Patches {
        /// `None`: of everything that the person may see.
        namespace: Option<String>,
    },
    /// Which of these objects of a target do not run yet as asked, with the programs that use them. Reads only.
    Serves {
        /// The folder that a plan names.
        target: String,
        /// Such as `Service/shop`.
        objects: Vec<String>,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PatchOf {
    /// Fields of one object: path, and the new value. `Null` takes a field away.
    Fields { namespace: String, label: String, set: Vec<(Vec<String>, Value)> },
    /// Everything in which these files differ from what runs. Takes the place of an earlier patch from files.
    Files { files: Vec<(String, Vec<u8>)>, target: String },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum EnvReply {
    Patches(Vec<Patched>),
    /// Empty: everything serves as asked.
    Serves(Vec<NotYet>),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NotYet {
    pub namespace: String,
    /// `Service/shop`
    pub object: String,
    pub why: String,
    /// It does not come by itself any more.
    pub ended: bool,
}

/// The patches of one target.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Patched {
    pub namespace: String,
    pub folder: String,
    /// Empty if the target does not come from Git.
    pub repository: String,
    pub owner: String,
    pub patches: Vec<PatchView>,
    /// Why nobody can read them. The target stays as it is until a person drops them.
    #[serde(default)]
    pub unreadable: String,
    /// Why the last one could not end when its time was over.
    #[serde(default)]
    pub stuck: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PatchView {
    pub number: u32,
    pub from_files: bool,
    pub at: u64,
    pub until: u64,
    pub changes: Vec<ChangeView>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChangeView {
    pub namespace: String,
    pub object: String,
    pub what: What,
    /// Path from `spec`, for `Set` and `Unset`.
    pub path: String,
    /// What Git says.
    pub before: Value,
    pub after: Value,
    /// A later patch says something else about the same.
    pub covered: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    Set,
    Unset,
    Add,
    Remove,
}
