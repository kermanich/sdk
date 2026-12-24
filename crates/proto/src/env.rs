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
    /// Holds what the disks of a namespace have at one moment. Answered with `EnvReply::Captures`.
    Capture {
        namespace: String,
        name: String,
        /// Objects whose data is left out.
        without: Vec<String>,
        /// Only show what it would hold and stop.
        plan: bool,
    },
    /// Reads only.
    Captures {
        /// `None`: of everything that the person may see.
        namespace: Option<String>,
    },
    /// Ends a capture that is being made, and deletes one that is there: that waits for a signature.
    DropCapture {
        namespace: String,
        name: String,
    },
    /// Reads only. Answered with `EnvReply::Pools`.
    Pools {
        /// `None`: all that the person may see.
        namespace: Option<String>,
    },
    /// One environment for this person alone. Answered with `EnvReply::Taken`, at once. Whoever has to wait asks again.
    Take {
        namespace: String,
        pool: String,
        /// Made up by the one who asks. The same one again gives the same environment, because an answer can be lost.
        request: String,
        /// 0: an hour, or the longest of the pool if that is less.
        for_ms: u64,
    },
    Renew {
        environment: String,
        for_ms: u64,
    },
    /// As it was when it was taken. With `give` it goes back into the pool.
    Reset {
        environment: String,
        give: bool,
    },
    /// Out of the pool, for ever: from now on it is a namespace as any other.
    Keep {
        environment: String,
        why: String,
    },
    /// One that somebody kept. Its disks wait for a signature.
    DropEnvironment {
        environment: String,
    },
    /// One value of a secret in an environment, for whoever has it. Answered with `EnvReply::Secret`.
    Secret {
        /// The environment, or a namespace in it.
        namespace: String,
        /// Such as `Secret/word`.
        label: String,
        key: String,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PatchOf {
    /// Fields of one object: path, and the new value. `Null` takes a field away.
    Fields { namespace: String, label: String, set: Vec<(Vec<String>, Value)> },
    /// Everything in which these files differ from what runs. Takes the place of an earlier patch from files.
    Files { files: Vec<(String, Vec<u8>)>, target: String },
    /// The same inside an environment. The files are those of the target that its capture was made of.
    Into { files: Vec<(String, Vec<u8>)>, target: String, environment: String },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum EnvReply {
    Patches(Vec<Patched>),
    Captures(Vec<CaptureView>),
    /// Empty: everything serves as asked.
    Serves(Vec<NotYet>),
    Pools(Vec<PoolView>),
    Taken(Taken),
    Secret(crate::secrets::Hidden),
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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Taken {
    /// It can be used as soon as its `stage` is `Ready`.
    Has(EnvView),
    Waits {
        before: u32,
        pool: PoolView,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PoolView {
    pub namespace: String,
    /// Empty: the pool is gone, and these are the environments of it that somebody keeps.
    pub name: String,
    pub of: String,
    pub capture: String,
    pub ready: u32,
    pub most: u32,
    pub environments: Vec<EnvView>,
    pub waiting: Vec<WaitView>,
    /// Why it makes no environments. Empty: it does.
    pub trouble: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnvView {
    pub name: String,
    pub namespace: String,
    pub stage: String,
    pub since: u64,
    pub commit: String,
    /// Empty: nobody has it.
    pub holder: String,
    pub until: u64,
    pub patches: u32,
    pub kept: bool,
    pub why: String,
    /// Who keeps it. Empty: nobody, or the core does not say it yet.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub keeper: String,
    /// The size of its volumes together. Only of a kept one, which takes that room until somebody signs.
    #[serde(default)]
    pub bytes: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WaitView {
    pub who: String,
    pub since: u64,
}

/// How far a capture is. Only `Done` can be used for anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    /// Programs end, those that use something before what they use.
    Stopping,
    /// Every machine says for each disk that nobody has it open.
    Closing,
    /// All disks are closed, and each machine makes its copies.
    Copying,
    Done,
    /// It did not work. Nothing uses what is there of it.
    GivenUp,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CaptureView {
    pub namespace: String,
    pub name: String,
    /// `None`: only a plan.
    pub stage: Option<Stage>,
    pub by: String,
    pub began: u64,
    /// When all copies were there, or when it was given up.
    pub ended: u64,
    pub commit: String,
    pub disks: Vec<CapturedDisk>,
    /// What stops for it, in the order in which it stops.
    pub stops: Vec<String>,
    pub without: Vec<String>,
    /// Programs that did not end by themselves: for their data it is as after a power cut.
    pub killed: Vec<String>,
    /// What it waits for, or why it was given up.
    pub why: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CapturedDisk {
    pub label: String,
    pub machine: String,
    pub bytes: u64,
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
