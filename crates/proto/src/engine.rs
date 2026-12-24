//! The contract of an engine. `next` decides and names one outside call; the core checks it at the
//! deletion gate and writes the intent down; only then does `perform` act.
use crate::{
    BoxFuture, Fault,
    cloud::{AdoptRequest, AdoptResult, Bill, Drift, InCloud, Inventory, Look, MissingRight, Price, Quote},
    proof::{Vouch, Vouched},
};
use kermanich_model::{Id, Loss, Maturity, Object, PlanLine, Value};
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
    /// Works in accounts of a cloud: its objects need a target with a place, and calls a credential.
    #[serde(default)]
    pub in_cloud: bool,
    /// An engine that does not say it is of the first release, and no newer format is allowed beside it.
    #[serde(default)]
    pub program: crate::version::Program,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TypeInfo {
    pub kind: String,
    pub classes: Vec<String>,
    /// Longest time an accepted call may still take effect.
    pub longest_call_seconds: u32,
    /// How long a listing or lookup may lag behind.
    pub listing_delay_seconds: u32,
    /// `None` for types that no cloud describes.
    #[serde(default)]
    pub maturity: Option<Maturity>,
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
    /// Only for objects whose target names an account.
    #[serde(default)]
    pub cloud: Option<InCloud>,
    /// Only for the attachment of a disk that belongs to a `Volume`: the machine it is attached to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<Machine>,
    /// Only in a test environment: the object that was captured. The disks here began as copies of its disks, so what an
    /// engine wrote there about that object is about this one. It may take over exactly that without asking a person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied_from: Option<Id>,
}
/// A machine of kermanich that is also one of the cloud. Only a person says that it is, with a label.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Machine {
    /// Its name in kermanich.
    pub name: String,
    /// Its name in the cloud, such as `i-0abc`.
    pub instance: String,
    /// Its agent has said that it no longer uses the disk, and it will not use it again.
    pub released: bool,
    /// Only for an instance that a machine group deletes without a signature: the core found the four
    /// conditions true. The engine looks once more right before the call, and refuses if a disk is attached.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub free: bool,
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
    /// Differences that nobody ordered. The engine only names them; the core decides.
    #[serde(default)]
    pub drift: Vec<Drift>,
    /// While it waits: what a person can do so that it goes on. Empty: nothing, it goes on by itself.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fix: String,
}
impl Next {
    /// A step with nothing else to say.
    pub fn new(step: Step) -> Next {
        Next {
            step,
            engine_state: Value::Null,
            status: Value::Null,
            connection: None,
            drift: vec![],
            fix: String::new(),
        }
    }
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
    /// Accepted, and still running on the other side. The same call with the same token continues it.
    Working {
        why: String,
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

    // Only engines with `Manifest.in_cloud` answer the rest. None of it has side effects.

    /// Everything in one account that carries an owner mark of this installation.
    fn marked<'a>(&'a self, _: &'a Look) -> BoxFuture<'a, Result<Vec<Found>, Fault>> {
        Box::pin(async { Err(not_in_cloud()) })
    }
    /// Everything that exists in one account, whoever made it.
    fn inventory<'a>(&'a self, _: &'a Look) -> BoxFuture<'a, Result<Inventory, Fault>> {
        Box::pin(async { Err(not_in_cloud()) })
    }
    /// Reads one outside object and describes it as a spec.
    fn adopt<'a>(&'a self, _: &'a AdoptRequest) -> BoxFuture<'a, Result<AdoptResult, Fault>> {
        Box::pin(async { Err(not_in_cloud()) })
    }
    /// Rights for these kinds that the lent credential's role lacks.
    fn rights<'a>(&'a self, _: &'a Look) -> BoxFuture<'a, Result<Vec<MissingRight>, Fault>> {
        Box::pin(async { Err(not_in_cloud()) })
    }
    /// What each object costs a month, in the same order. What is not known is said to be unknown.
    fn prices<'a>(&'a self, _: &'a Quote) -> BoxFuture<'a, Result<Vec<Price>, Fault>> {
        Box::pin(async { Err(not_in_cloud()) })
    }
    /// Who has signed this proof of a machine that wants to join, as the cloud says it.
    fn vouch<'a>(&'a self, _: &'a Vouch) -> BoxFuture<'a, Vouched> {
        Box::pin(async { Vouched::Unclear("this engine cannot ask a cloud who a machine is".into()) })
    }
    /// What the account has cost on the last full days.
    fn bill<'a>(&'a self, _: &'a Look, _days: u32) -> BoxFuture<'a, Result<Bill, Fault>> {
        Box::pin(async { Err(not_in_cloud()) })
    }
}
fn not_in_cloud() -> Fault {
    Fault::new("NotInCloud", "this engine does not work in accounts of a cloud")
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
    Marked(Box<Look>),
    Inventory(Box<Look>),
    Adopt(Box<AdoptRequest>),
    Rights(Box<Look>),
    Prices(Box<Quote>),
    Bill(Box<Look>, u32),
    Vouch(Box<Vouch>),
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
    Inventory(Inventory),
    Adopted(Box<AdoptResult>),
    Rights(Vec<MissingRight>),
    Prices(Vec<Price>),
    Bill(Bill),
    Vouched(Vouched),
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
        Request::Marked(l) => Reply::Found(e.marked(&l).await?),
        Request::Inventory(l) => Reply::Inventory(e.inventory(&l).await?),
        Request::Adopt(a) => Reply::Adopted(Box::new(e.adopt(&a).await?)),
        Request::Rights(l) => Reply::Rights(e.rights(&l).await?),
        Request::Prices(q) => Reply::Prices(e.prices(&q).await?),
        Request::Bill(l, days) => Reply::Bill(e.bill(&l, days).await?),
        Request::Vouch(v) => Reply::Vouched(e.vouch(&v).await),
    })
}
