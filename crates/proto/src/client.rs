//! What the command line asks the core.
use crate::{
    approval::Approver,
    change::{ClaimKind, Details, RolloutOrder, RunView},
    cluster::{ClusterReply, ClusterRequest},
    node::{SessionEvent, Size},
    secrets::Hidden,
};
use kermanich_model::{Answer, Id, Object, PlanLine, State, Value};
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
    /// Whether one program may connect to another, and what says so. Answered with `Why`.
    Reach {
        namespace: String,
        from: String,
        /// `Service/shop`, or `/other/namespace/Service/shop`.
        to: String,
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
        /// ID of one copy. Without it the core picks one.
        #[serde(default)]
        copy: Option<String>,
        tail: u32,
        follow: bool,
    },
    Exec {
        namespace: String,
        label: String,
        container: Option<String>,
        command: Vec<String>,
        input: Vec<u8>,
        #[serde(default)]
        copy: Option<String>,
        /// Runs on a terminal of this size.
        #[serde(default)]
        terminal: Option<Size>,
        /// `Input` messages follow on the same connection, after `input`.
        #[serde(default)]
        more: bool,
    },
    /// One connection to a port of an object. `Input` messages follow, and it streams `Reply::Session`.
    Connect {
        namespace: String,
        label: String,
        /// Needed only if there are several.
        port: Option<u16>,
        copy: Option<String>,
        /// Only says which port it would be, as `Reply::Text`.
        look: bool,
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
    /// A question in the name of somebody else. Only the web console may do this: it knows who is
    /// signed in there. The audit log says `<person> (ui)`.
    As {
        person: String,
        request: Box<Request>,
    },
    /// The same for somebody who came from the sign-in provider. The core looks up who that is, each time.
    AsSignedIn {
        session: crate::signin::Word,
        request: Box<Request>,
    },
    /// Signing in with the provider, from people who are nobody yet.
    SignIn(crate::signin::Request),
    /// Streams `Reply::Changes`: first every object, then what changes, until the caller leaves.
    /// Reads only, so it costs an idle installation nothing.
    Watch,
    /// The audit log of everything, oldest first: the last `limit` entries before this time (0: now).
    Activity {
        before: u64,
        limit: u32,
    },
    /// Runs of a `Job`, oldest first.
    Runs {
        namespace: String,
        label: String,
    },
    /// What copies and nodes use. Measured by the nodes, kept for an hour in memory only.
    Usage {
        /// Namespace and label. `None`: everything, with the last value only.
        of: Option<(String, String)>,
    },
    /// Files of one target as its repository has them, from the core's own copy.
    Source {
        repository: String,
        folder: String,
        /// Another branch of the same trusted repository, to plan it. Nothing is applied from it.
        #[serde(default)]
        branch: Option<String>,
        /// Fetch first.
        #[serde(default)]
        fresh: bool,
    },
    /// Newest commits that touched this target or a package of it.
    Commits {
        repository: String,
        folder: String,
        limit: u32,
    },
    /// The exact bytes to sign for an operation that waits. Answered with `Reply::Approval`.
    Approval {
        id: String,
    },
    /// A signature over what `Approval` gave: an armoured SSH signature with the namespace
    /// `kermanich-approval`. It counts once.
    Approve {
        content: Vec<u8>,
        signature: String,
    },
    Approvers,
    /// Waits for signatures itself, unless it is the first one.
    AddApprover(Approver),
    RemoveApprover {
        name: String,
    },
    /// Everything that was asked and is not forgotten yet, newest last.
    Operations {
        /// Also those that are over.
        all: bool,
    },
    Claim {
        namespace: String,
        label: String,
        kind: ClaimKind,
        /// For `Scale`: the least number of copies.
        value: u32,
        for_ms: u64,
        reason: String,
    },
    /// Ends a claim, or takes back an operation that has not begun.
    Cancel {
        id: String,
    },
    Rollout {
        namespace: String,
        label: String,
        order: RolloutOrder,
        reason: String,
    },
    StartWorkflow {
        namespace: String,
        name: String,
        inputs: Vec<(String, String)>,
    },
    /// Import, budgets, drift and rights in accounts of a cloud.
    Cloud(crate::cloud::CloudRequest),
    /// Runs of workflows and promotions, newest last.
    WorkflowRuns {
        /// Namespace and label. `None`: all.
        of: Option<(String, String)>,
    },
    /// Nodes, and members of the store.
    Cluster(ClusterRequest),
    /// What pages of the web console show. Reads only.
    Look(crate::look::Question),
    /// Only in installations for tests.
    Env(crate::env::EnvRequest),
}

/// Follows `Request::Exec` with `more`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Input {
    Bytes(Vec<u8>),
    End,
    Size(Size),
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
    Operation(Box<Operation>),
    Session(SessionEvent),
    Changes(Changes),
    Runs(Vec<Value>),
    Usage(Usage),
    Source(Box<Source>),
    Commits(Vec<Commit>),
    Approval(Vec<u8>),
    SignIn(crate::signin::Reply),
    Approvers(Vec<Approver>),
    Operations(Vec<Operation>),
    WorkflowRuns(Vec<RunView>),
    Cloud(crate::cloud::CloudReply),
    Cluster(ClusterReply),
    Look(crate::look::Told),
    Env(crate::env::EnvReply),
}

/// One object in a few words: enough for lists and trees of ten thousand.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Brief {
    pub id: Id,
    pub namespace: String,
    pub kind: String,
    pub name: String,
    pub state: State,
    /// The condition `Ready`.
    pub ready: Answer,
    pub reason: String,
    pub text: String,
    pub since: u64,
    pub owner: Option<Id>,
    /// Also those that several parents share.
    pub children: Vec<Id>,
    /// Labels in the same namespace.
    pub uses: Vec<String>,
    pub target: Option<Id>,
    pub commit: String,
    pub version: String,
    /// Copies that serve, and how many there should be.
    pub copies: Option<(u32, u32)>,
    pub restarts: u32,
    pub created: u64,
    /// Waits for a person.
    pub waits: bool,
}
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Changes {
    pub revision: u64,
    /// Forget everything known before: the complete list begins here.
    pub restart: bool,
    /// The list goes on in the next message.
    pub more: bool,
    pub objects: Vec<Brief>,
    pub gone: Vec<Id>,
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Usage {
    pub nodes: Vec<NodeUsage>,
    pub copies: Vec<CopyUsage>,
    /// Milliseconds between two points.
    pub every: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeUsage {
    pub name: String,
    pub cpu_milli: u64,
    pub memory: u64,
    pub disk: u64,
    pub points: Vec<Point>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CopyUsage {
    pub copy: Id,
    /// Of the object that the copy belongs to.
    pub object: Id,
    pub cpu_max_milli: Option<u64>,
    pub memory_max: Option<u64>,
    pub out_of_memory: u64,
    pub points: Vec<Point>,
}
/// Means since the point before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Point {
    pub at: u64,
    pub cpu_milli: u32,
    pub memory_kib: u32,
    /// Requests through the edge proxy, in thousandths a second. `None`: not counted there.
    pub requests_milli: Option<u32>,
    pub failed_milli: Option<u32>,
    /// Of a node: KiB in use on the disk.
    #[serde(default)]
    pub disk_kib: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub repository: String,
    pub folder: String,
    pub branch: String,
    pub commit: String,
    /// Those of the target and of its packages. Only YAML files have their content here.
    pub files: Files,
    /// Every target in the trusted folders of this repository.
    pub targets: Vec<SourceTarget>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceTarget {
    pub folder: String,
    pub installation: String,
    pub namespace: String,
    /// Folder of each package, and the commit it is pinned to.
    pub packages: Vec<(String, Option<String>)>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Commit {
    pub id: String,
    pub author: String,
    /// Differs from the author when a program made the commit.
    pub committer: String,
    pub at: u64,
    pub subject: String,
    pub files: Vec<String>,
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
    /// Set when this is a question. `kermanich answer` takes one of `answers`.
    #[serde(default)]
    pub question: String,
    #[serde(default)]
    pub answers: Vec<String>,
    #[serde(default)]
    pub details: Details,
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
