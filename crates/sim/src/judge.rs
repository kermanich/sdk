//! Compares what the controller believes with what the cloud really holds.
use crate::{Cloud, cloud::State};
use kermanich_model::{Id, Object, Value};

/// What a controller believes about one object at the end of a run.
#[derive(Clone, Debug, PartialEq)]
pub struct Claim {
    pub object: Id,
    /// The complete spec, or `None` when the object should be gone.
    pub wanted: Option<Value>,
    /// Every handle that the controller knows for it.
    pub handles: Vec<String>,
    /// It stopped and asked a person. Then nothing is expected of it.
    pub parked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Damage {
    /// Exists, but no controller knows it.
    Orphan {
        object: Id,
        handle: String,
    },
    Duplicate {
        object: Id,
        handles: Vec<String>,
    },
    /// Deleted although nobody had ordered it.
    DeleteWithoutOrder {
        by: Id,
        handle: String,
    },
    /// Data was deleted, or replaced by something empty, without a permit.
    DataLost {
        object: Id,
        handle: String,
    },
    Unsettled {
        object: Id,
        why: String,
    },
}

impl State {
    pub(crate) fn judge_create(&mut self, o: &Object) {
        if o.kind == "Network" || self.permits.contains(&o.id) {
            return;
        }
        // A stranger killed the last one: an empty successor hides the loss.
        let last = self.things.iter().rev().find(|t| t.cause.as_ref() == Some(&o.id));
        if let Some(t) = last.filter(|t| t.dead.is_some()) {
            let handle = t.handle.clone();
            self.damage.push(Damage::DataLost { object: o.id.clone(), handle });
        }
    }
    pub(crate) fn judge_delete(&mut self, o: &Object, handle: &str) {
        let Some(t) = self.find_live(handle) else { return };
        let (kind, cause) = (t.kind.clone(), t.cause.clone());
        let own = cause.is_none() || cause.as_ref() == Some(&o.id);
        let ordered = own && self.ordered.contains(&o.id) || self.ordered_handles.contains(handle);
        if !ordered {
            self.damage.push(Damage::DeleteWithoutOrder { by: o.id.clone(), handle: handle.into() });
        }
        let victim = cause.unwrap_or_else(|| o.id.clone());
        if kind != "Network" && !self.permits.contains(&victim) {
            self.damage.push(Damage::DataLost { object: victim, handle: handle.into() });
        }
    }
}

impl Cloud {
    /// Everything that went wrong. Let calls in flight land before asking.
    pub fn judge(&self, claims: &[Claim]) -> Vec<Damage> {
        let s = self.state();
        let mut out = s.damage.clone();
        let mut live = std::collections::BTreeMap::<&Id, Vec<_>>::new();
        for t in s.things.iter().filter(|t| t.dead.is_none()) {
            if let Some(c) = &t.cause {
                live.entry(c).or_default().push(t);
            }
        }
        for c in claims {
            let mine = live.remove(&c.object).unwrap_or_default();
            if c.parked {
                continue;
            }
            for t in mine.iter().filter(|t| c.wanted.is_none() || !c.handles.contains(&t.handle)) {
                out.push(Damage::Orphan { object: c.object.clone(), handle: t.handle.clone() });
            }
            if mine.len() > 1 {
                let handles = mine.iter().map(|t| t.handle.clone()).collect();
                out.push(Damage::Duplicate { object: c.object.clone(), handles });
            }
            let Some(spec) = &c.wanted else { continue };
            // Adopted things have no cause, so look by handle as well.
            let right = c
                .handles
                .iter()
                .filter_map(|h| s.find_live(h))
                .any(|t| t.values.iter().all(|(k, v)| spec.get(k) == Some(v)));
            if !right {
                let why = if mine.is_empty() { "nothing is there" } else { "it differs from the spec" };
                out.push(Damage::Unsettled { object: c.object.clone(), why: why.into() });
            }
        }
        for (object, things) in live {
            for t in things {
                out.push(Damage::Orphan { object: object.clone(), handle: t.handle.clone() });
            }
        }
        out
    }
}
