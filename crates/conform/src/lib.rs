//! Eight checks that every engine must pass (`spec1.md` section 11), over a socket or in process.
mod checks;
mod commands;
mod remote;
mod run;
mod simulated;

pub use checks::{Finding, check};
pub use commands::load;
pub use remote::Remote;
pub use run::{End, Kill, Run};
pub use simulated::Simulated;

use kermanich_model::{Id, Object, Origin, State, Value};
use kermanich_proto::{BoxFuture, engine::Child};
use std::time::Duration;

/// One object to test with.
#[derive(Clone, Debug)]
pub struct Case {
    pub name: String,
    pub kind: String,
    pub spec: Value,
    /// A later spec, for an update.
    pub change: Option<Value>,
}

/// Something that the backend says was destroyed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destroyed {
    pub what: String,
    pub data: bool,
}

/// The outside world of an engine, seen without the engine's help.
pub trait World: Send + Sync {
    /// Any text that differs when something outside differs.
    fn snapshot(&self) -> BoxFuture<'_, String>;
    /// How many outside objects exist for this object.
    fn count<'a>(&'a self, o: &'a Object) -> BoxFuture<'a, usize>;
    /// Everything destroyed so far, from the backend's own log.
    fn destroyed(&self) -> BoxFuture<'_, Vec<Destroyed>>;
    /// Makes the backend fail every request, or heals it.
    fn set_broken(&self, broken: bool) -> BoxFuture<'_, ()>;
    /// Creates a matching thing by hand and gives its handle. `None` when that cannot be tested.
    fn by_hand<'a>(&'a self, o: &'a Object) -> BoxFuture<'a, Option<String>>;
    /// Makes the children exist, as a core would.
    fn children<'a>(&'a self, parent: &'a Object, list: &'a [Child]) -> BoxFuture<'a, Vec<Object>>;
    /// The account, for an engine that works in a cloud. `observe`: only to be looked at.
    fn cloud(&self, observe: bool) -> Option<kermanich_proto::cloud::InCloud> {
        let _ = observe;
        None
    }
    /// Milliseconds since 1970, for worlds with a clock of their own.
    fn now(&self) -> u64 {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        now.map_or(0, |d| d.as_millis() as u64)
    }
    /// How long `NotFound` must last before it is believed. Default: what the manifest says.
    fn settle(&self) -> Option<Duration> {
        None
    }
    /// Resident memory of the engine's process in bytes.
    fn memory(&self) -> BoxFuture<'_, Option<u64>> {
        Box::pin(async { None })
    }
}

/// An object as a core would store it, with defaults filled in.
pub fn object(kind: &str, name: &str, spec: &Value) -> Result<Object, String> {
    let d = kermanich_types::get(kind).ok_or_else(|| format!("there is no definition of {kind}"))?;
    let spec = d.check(spec).map_err(|p| {
        let all: Vec<_> = p.iter().map(ToString::to_string).collect();
        format!("{kind}/{name}: {}", all.join(", "))
    })?;
    Ok(Object {
        id: Id::fresh(),
        kind: kind.into(),
        definition: format!("{}@{}", d.name, d.version),
        namespace: Id::from_parts(1, 1),
        name: name.into(),
        owner: None,
        origin: Origin::default(),
        spec,
        spec_version: 1,
        status: Value::Null,
        engine_state: Value::Null,
        state: State::Wanted,
        conditions: vec![],
        revision: 1,
        created: 0,
    })
}
