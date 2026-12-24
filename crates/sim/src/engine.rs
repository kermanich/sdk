//! The engine for `sim/Database`, `sim/Shelf` and `sim/Network`.
use crate::Cloud;
use kermanich_model::{Action, Certainty, Loss, Object, OnChange, PlanLine, State, Value, value::Map};
use kermanich_proto::{
    BoxFuture, Fault,
    engine::{
        Again, Call, Effect, Engine, Found, Manifest, Next, Outcome, Perform, PlanInput, Reading, Step,
        Subject, TypeInfo,
    },
};

/// Seconds.
pub const LONGEST_CALL: u32 = 60;
pub const LISTING_DELAY: u32 = 30;
const KINDS: [&str; 3] = ["Database", "Shelf", "Network"];

/// Fields of a kind that the cloud shows.
fn fields(kind: &str) -> &'static [&'static str] {
    match kind {
        "Database" => &["size", "engine"],
        "Shelf" => &["public"],
        _ => &["label"],
    }
}
fn wanted(o: &Object) -> Map {
    fields(&o.kind).iter().filter_map(|f| Some((f.to_string(), o.spec.get(f)?.clone()))).collect()
}
fn loss(kind: &str, handle: &str) -> Loss {
    if kind == "Network" { Loss::Nothing } else { Loss::Named(format!("the content of {handle}")) }
}
fn call(step: impl Into<String>, effect: Effect, again: Again, target: Option<&str>, request: Map) -> Call {
    Call {
        step: step.into(),
        effect,
        again,
        target: target.map(str::to_owned),
        loss: Loss::Nothing,
        longest_seconds: LONGEST_CALL,
        request: Value::Map(request),
    }
}
fn create(o: &Object) -> Step {
    let again = match o.kind.as_str() {
        "Database" => Again::Token,
        "Shelf" => Again::Name,
        _ => Again::Never,
    };
    Step::Call(call("create", Effect::Create, again, None, wanted(o)))
}
fn delete(o: &Object, handle: &str) -> Step {
    let mut c = call(format!("delete {handle}"), Effect::Delete, Again::Harmless, Some(handle), Map::new());
    c.loss = loss(&o.kind, handle);
    Step::Call(c)
}

/// Private state: `old` is a handle to delete after a replacement, `again` one that vanished and that
/// a person agreed to replace by an empty one.
fn decide(s: &Subject, state: &mut Map) -> Step {
    let o = &s.object;
    let finished = |step: &str| s.done.iter().any(|d| d.step == step);
    let get = |state: &Map, k: &str| state.get(k).and_then(Value::as_text).map(str::to_owned);
    if let Some(old) = get(state, "old").filter(|old| s.handle.as_deref() != Some(old)) {
        if !finished(&format!("delete {old}")) {
            return delete(o, &old);
        }
        state.remove("old");
    }
    let retiring = o.state != State::Wanted;
    let Some(handle) = s.handle.as_deref() else {
        return if retiring { Step::Gone } else { create(o) };
    };
    let values = match &s.reading {
        None => return Step::Wait { seconds: 1, why: "it was not read yet".into() },
        Some(Reading::CannotTell { why }) => return Step::Wait { seconds: 10, why: why.clone() },
        Some(Reading::NotFound) if retiring => return Step::Gone,
        Some(Reading::NotFound) => {
            let agreed = s.answers.get("Missing").is_some_and(|a| a == "recreate");
            if agreed {
                state.insert("again".into(), Value::text(handle));
            }
            return if o.kind == "Network" || get(state, "again").as_deref() == Some(handle) {
                create(o)
            } else {
                Step::Ask {
                    code: "Missing".into(),
                    question: format!("{handle} has vanished with its content. Create an empty one?"),
                    answers: vec!["recreate".into(), "wait".into()],
                }
            };
        }
        Some(Reading::Found { values, .. }) => values,
    };
    if retiring {
        return delete(o, handle);
    }
    state.remove("again");
    let want = wanted(o);
    if o.kind == "Database" && values.get("engine") != want.get("engine") {
        state.insert("old".into(), Value::text(handle));
        return create(o);
    }
    if want.iter().any(|(k, v)| values.get(k) != Some(v)) {
        return Step::Call(call("update", Effect::Change, Again::Harmless, Some(handle), want));
    }
    let password = o.spec.get("password").is_some_and(|p| *p != Value::Null);
    // The name holds the handle, because a recreated database needs it again.
    let step = format!("set-password {handle}");
    if password && !finished(&step) {
        return Step::Call(call(step, Effect::Change, Again::Harmless, Some(handle), Map::new()));
    }
    Step::Settled { recheck_seconds: 300 }
}

impl Engine for Cloud {
    fn describe(&self) -> Manifest {
        Manifest {
            name: "simcloud".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            types: KINDS
                .map(|k| TypeInfo {
                    kind: k.into(),
                    classes: vec![],
                    longest_call_seconds: LONGEST_CALL,
                    listing_delay_seconds: LISTING_DELAY,
                    maturity: None,
                })
                .into(),
            child_kinds: vec![],
            needs_network: false,
            in_cloud: false,
            program: kermanich_proto::version::Program::this(),
        }
    }
    fn check(&self, o: &Object) -> Vec<Fault> {
        if KINDS.contains(&o.kind.as_str()) {
            return vec![];
        }
        vec![Fault::new("UnknownKind", format!("simcloud has no {}", o.kind))]
    }
    fn next(&self, s: &Subject) -> Next {
        let mut state = s.object.engine_state.as_map().cloned().unwrap_or_default();
        let step = decide(s, &mut state);
        let status = s.handle.iter().map(|h| ("handle", Value::text(h)));
        Next {
            step,
            engine_state: Value::Map(state),
            status: Value::map(status),
            connection: None,
            drift: vec![],
        }
    }
    fn read<'a>(&'a self, s: &'a Subject) -> BoxFuture<'a, Reading> {
        Box::pin(async move {
            if !self.look(&s.object.id).await {
                return Reading::CannotTell { why: "the cloud refused to answer".into() };
            }
            let Some(handle) = s.handle.clone() else { return Reading::NotFound };
            match self.state().view(&handle) {
                Some(values) => Reading::Found { handle, values: Value::Map(values) },
                None => Reading::NotFound,
            }
        })
    }
    fn plan<'a>(&'a self, i: &'a PlanInput) -> BoxFuture<'a, Result<Vec<PlanLine>, Fault>> {
        Box::pin(async move {
            let Some(after) = &i.after else {
                let Some(b) = &i.before else { return Ok(vec![]) };
                let mut l = PlanLine::new(b.object.label(), Action::Delete);
                l.loss = loss(&b.object.kind, b.handle.as_deref().unwrap_or("it"));
                return Ok(vec![l]);
            };
            let Some(before) = &i.before else {
                return Ok(vec![PlanLine::new(after.label(), Action::Create)]);
            };
            let d = kermanich_types::get(&after.kind)
                .ok_or_else(|| Fault::new("UnknownKind", format!("no definition of {}", after.kind)))?;
            Ok(d.changes(&before.object.spec, &after.spec)
                .into_iter()
                .map(|c| {
                    let replace = c.on_change == OnChange::Replace;
                    let mut l =
                        PlanLine::new(after.label(), if replace { Action::Replace } else { Action::Change });
                    l.loss = if replace {
                        loss(&after.kind, before.handle.as_deref().unwrap_or("it"))
                    } else {
                        c.loss
                    };
                    if c.readable {
                        (l.before, l.after) = (c.before, c.after);
                    } else {
                        l.certainty = Certainty::CannotCheck("the cloud never shows it".into());
                    }
                    l.path = c.path;
                    l
                })
                .collect())
        })
    }
    fn perform<'a>(&'a self, p: &'a Perform) -> BoxFuture<'a, Outcome> {
        Box::pin(self.send(p))
    }
    fn find<'a>(&'a self, p: &'a Perform) -> BoxFuture<'a, Result<Vec<Found>, Fault>> {
        Box::pin(async move {
            let o = &p.subject.object;
            if o.kind == "Network" {
                return Err(Fault::new("CannotFind", "networks carry no owner mark"));
            }
            let mut all = self.list(&p.subject.installation).await?;
            all.retain(|f| f.object.as_ref() == Some(&o.id) && Some(&f.handle) != p.subject.handle.as_ref());
            Ok(all)
        })
    }
    fn list<'a>(&'a self, installation: &'a str) -> BoxFuture<'a, Result<Vec<Found>, Fault>> {
        Box::pin(async move {
            if !self.look(&kermanich_model::Id::from_parts(0, 0)).await {
                return Err(Fault::new("AccessDenied", "the cloud refused to list"));
            }
            Ok(self
                .state()
                .listed(installation)
                .map(|t| Found {
                    handle: t.handle.clone(),
                    object: t.mark.as_ref().map(|m| m.1.clone()),
                    installation: t.mark.as_ref().map(|m| m.0.clone()),
                    summary: t.kind.clone(),
                })
                .collect())
        })
    }
}
