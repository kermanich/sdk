//! The contract of an engine. `next` decides and names one outside call; the core checks it at the
//! deletion gate and writes the intent down; only then does `perform` act.
use crate::{BoxFuture, Fault};
use kermanich_model::{Id, Loss, Object, PlanLine, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub types: Vec<TypeInfo>,
    /// Kinds this engine may create as children.
    pub child_kinds: Vec<String>,
    /// Engines without this get no network.
    pub needs_network: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TypeInfo {
    pub kind: String,
    pub classes: Vec<String>,
    /// Longest time an accepted call may still take effect.
    pub longest_call_seconds: u32,
    /// How long a listing or lookup may lag behind.
    pub listing_delay_seconds: u32,
}

/// Everything an engine gets to know about one object. It keeps nothing itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Subject {
    pub object: Object,
    pub installation: String,
    /// `/shop`
    pub namespace_path: String,
    /// Outside identity from earlier calls.
    pub handle: Option<String>,
    pub reading: Option<Reading>,
    pub children: Vec<Object>,
    /// Objects this one refers to, by reference text such as `Secret/admin`.
    pub used: BTreeMap<String, Object>,
    /// Steps finished since the spec last changed, oldest first.
    pub done: Vec<DoneStep>,
    /// What people chose, by the code of the `Ask`. See `CONTRACT.md` for how long it stays.
    #[serde(default)]
    pub answers: BTreeMap<String, String>,
    /// An operation of the definition that a person started, such as `rotate`.
    #[serde(default)]
    pub operation: Option<String>,
    /// Milliseconds since 1970. Engines never read a clock themselves.
    pub now: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DoneStep {
    pub step: String,
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Reading {
    Found {
        handle: String,
        values: Value,
    },
    NotFound,
    /// Permission errors, timeouts and everything not recognised. Never treated as absent.
    CannotTell {
        why: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    Create,
    Change,
    Delete,
    Run,
}
/// How a repeat of the same call is made safe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Again {
    Token,
    Name,
    Mark,
    Harmless,
    Never,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Call {
    /// Unique within one operation: `create`, `set-password`.
    pub step: String,
    pub effect: Effect,
    pub again: Again,
    /// Outside identity it touches, if it exists already.
    pub target: Option<String>,
    /// `Loss::default()` is data. An engine has to say `Nothing` on purpose.
    #[serde(default)]
    pub loss: Loss,
    pub longest_seconds: u32,
    /// Private to the engine, shown in debug output. Never secret.
    pub request: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Child {
    pub kind: String,
    pub name: String,
    pub spec: Value,
    /// Belongs to the namespace. Every parent that names it shares the one object.
    #[serde(default)]
    pub shared: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Step {
    Call(Call),
    /// The complete list of child objects that should exist.
    Children(Vec<Child>),
    Wait {
        seconds: u32,
        why: String,
    },
    /// Matches the spec. Look again after this many seconds.
    Settled {
        recheck_seconds: u32,
    },
    /// A person must decide.
    Ask {
        code: String,
        question: String,
        answers: Vec<String>,
    },
    /// Cannot work with this spec.
    Failed(Fault),
    /// Only while retiring: nothing is left outside.
    Gone,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Next {
    pub step: Step,
    pub engine_state: Value,
    pub status: Value,
    pub connection: Option<Connection>,
}

/// What users of this object get. Secret parts are references.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Connection {
    /// By role (`app`, `reader`, `owner`), then by key (`host`, `port`, `password`, …).
    pub roles: BTreeMap<String, BTreeMap<String, Value>>,
    pub default_role: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Perform {
    pub subject: Subject,
    pub call: Call,
    /// Both stay the same for every repeat of this call.
    pub token: String,
    pub fresh_name: String,
    pub attempt: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Outcome {
    Done {
        handle: Option<String>,
        reading: Option<Reading>,
    },
    Refused {
        fault: Fault,
        permanent: bool,
    },
    NeedsReplacement {
        why: String,
    },
    Throttled {
        after_seconds: u32,
    },
    /// We do not know whether it took effect.
    Unclear {
        why: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanInput {
    /// The object as it is now, or `None` for a new one.
    pub before: Option<Subject>,
    /// The wanted object, or `None` to delete it.
    pub after: Option<Object>,
    pub namespace_path: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub handle: String,
    /// Object ID from our owner mark, if it has one.
    pub object: Option<Id>,
    pub installation: Option<String>,
    pub summary: String,
}

pub trait Engine: Send + Sync {
    fn describe(&self) -> Manifest;
    /// Checks a spec alone, beyond what the definition can say. No network.
    fn check(&self, object: &Object) -> Vec<Fault>;
    /// No side effects, no network, no clock. Same input, same answer.
    fn next(&self, subject: &Subject) -> Next;
    fn read<'a>(&'a self, subject: &'a Subject) -> BoxFuture<'a, Reading>;
    /// No side effects.
    fn plan<'a>(&'a self, input: &'a PlanInput) -> BoxFuture<'a, Result<Vec<PlanLine>, Fault>>;
    /// The only method that changes anything outside.
    fn perform<'a>(&'a self, p: &'a Perform) -> BoxFuture<'a, Outcome>;
    /// Looks for the effect of an unclear call, by name or owner mark.
    fn find<'a>(&'a self, p: &'a Perform) -> BoxFuture<'a, Result<Vec<Found>, Fault>>;
    /// Everything that carries the owner mark of this installation.
    fn list<'a>(&'a self, installation: &'a str) -> BoxFuture<'a, Result<Vec<Found>, Fault>>;
}

/// The same contract over a socket.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Request {
    Describe,
    Check(Box<Object>),
    Next(Box<Subject>),
    Read(Box<Subject>),
    Plan(Box<PlanInput>),
    Perform(Box<Perform>),
    Find(Box<Perform>),
    List(String),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Reply {
    Manifest(Manifest),
    Faults(Vec<Fault>),
    Next(Box<Next>),
    Reading(Reading),
    Plan(Vec<PlanLine>),
    Outcome(Outcome),
    Found(Vec<Found>),
}

/// Answers one request from an `Engine`.
pub async fn answer(e: &dyn Engine, r: Request) -> Result<Reply, Fault> {
    Ok(match r {
        Request::Describe => Reply::Manifest(e.describe()),
        Request::Check(o) => Reply::Faults(e.check(&o)),
        Request::Next(s) => Reply::Next(Box::new(e.next(&s))),
        Request::Read(s) => Reply::Reading(e.read(&s).await),
        Request::Plan(p) => Reply::Plan(e.plan(&p).await?),
        Request::Perform(p) => Reply::Outcome(e.perform(&p).await),
        Request::Find(p) => Reply::Found(e.find(&p).await?),
        Request::List(i) => Reply::Found(e.list(&i).await?),
    })
}
