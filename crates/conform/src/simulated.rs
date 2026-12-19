use crate::{Destroyed, World};
use kermanich_model::{Object, Value};
use kermanich_proto::{
    BoxFuture,
    engine::{Child, Effect},
};
use kermanich_sim::{Cloud, Faults};

/// The simulated cloud as a backend that can be looked at.
pub struct Simulated(pub Cloud);

impl World for Simulated {
    fn snapshot(&self) -> BoxFuture<'_, String> {
        Box::pin(async { format!("{:?}", self.0.things()) })
    }
    fn count<'a>(&'a self, o: &'a Object) -> BoxFuture<'a, usize> {
        Box::pin(async { self.0.things().iter().filter(|t| t.cause.as_ref() == Some(&o.id)).count() })
    }
    fn destroyed(&self) -> BoxFuture<'_, Vec<Destroyed>> {
        Box::pin(async {
            let log = self.0.log();
            log.into_iter()
                .filter(|e| e.effect == Effect::Delete && e.changed)
                .map(|e| e.handle.unwrap_or_default())
                .map(|what| Destroyed { data: !what.starts_with("network"), what })
                .collect()
        })
    }
    fn set_broken(&self, broken: bool) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let all = Faults { denied: 1.0, cannot_tell: 1.0, ..Faults::NONE };
            self.0.set_faults(if broken { all } else { Faults::NONE });
        })
    }
    fn by_hand<'a>(&'a self, o: &'a Object) -> BoxFuture<'a, Option<String>> {
        Box::pin(async {
            let mut values = o.spec.as_map().cloned().unwrap_or_default();
            values.remove("password");
            Some(self.0.stranger_creates(&o.kind, Value::Map(values)))
        })
    }
    fn children<'a>(&'a self, _: &'a Object, _: &'a [Child]) -> BoxFuture<'a, Vec<Object>> {
        Box::pin(async { vec![] })
    }
}
