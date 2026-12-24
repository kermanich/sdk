//! A small reference controller that follows the rules, with a switch for each of them.
use kermanich_model::{Id, Object, Origin, State, Value};
use kermanich_proto::engine::*;
use kermanich_sim::{Claim, Cloud, LISTING_DELAY, LONGEST_CALL};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::{sleep, timeout};

#[derive(Clone, Copy, Debug)]
pub struct Rules {
    /// Write the intent down before the call.
    pub intent: bool,
    /// Wait before believing `NotFound`.
    pub settle: bool,
    /// Keep token and fresh name for repeats, and never reuse a name.
    pub same_token: bool,
    /// Look for strays by owner mark.
    pub sweep: bool,
    /// Ask before replacing vanished data.
    pub confirm_missing: bool,
    /// Stop when a call that cannot be repeated is unclear.
    pub park: bool,
    /// Chance to die at each point where that hurts.
    pub crash: f64,
}
pub const ALL: Rules = Rules {
    intent: true,
    settle: true,
    same_token: true,
    sweep: true,
    confirm_missing: true,
    park: true,
    crash: 0.03,
};
pub const SETTLE: u64 = (LONGEST_CALL + LISTING_DELAY) as u64 * 1000;

#[derive(Clone, Debug)]
pub struct Intent {
    call: Call,
    token: String,
    fresh: String,
}
/// What the store keeps about one object.
#[derive(Clone, Debug)]
pub struct Row {
    pub object: Object,
    pub handle: Option<String>,
    pub done: Vec<DoneStep>,
    pub intent: Option<Intent>,
    pub missing_since: Option<u64>,
    pub parked: Option<String>,
    /// Strays that the sweep found, still to be deleted.
    pub strays: Vec<String>,
    pub permit: bool,
}
pub type Store = Arc<Mutex<BTreeMap<Id, Row>>>;

pub fn object(kind: &str, id: Id, name: &str, spec: Value) -> Object {
    let spec = kermanich_types::get(kind).unwrap().check(&spec).unwrap();
    Object {
        id,
        kind: kind.into(),
        definition: format!("sim/{kind}@1.0.0"),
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
        revision: 0,
        created: 0,
    }
}
pub fn add(store: &Store, o: Object) {
    let row = Row {
        object: o.clone(),
        handle: None,
        done: vec![],
        intent: None,
        missing_since: None,
        parked: None,
        strays: vec![],
        permit: false,
    };
    store.lock().unwrap().insert(o.id, row);
}

struct Crash;
pub struct Driver {
    pub cloud: Cloud,
    pub store: Store,
    pub rules: Rules,
    pub id: Id,
    pub dice: fastrand::Rng,
}
impl Driver {
    fn row(&self) -> Row {
        self.store.lock().unwrap()[&self.id].clone()
    }
    fn save(&self, f: impl FnOnce(&mut Row)) {
        f(self.store.lock().unwrap().get_mut(&self.id).unwrap())
    }
    fn maybe_crash(&mut self) -> Result<(), Crash> {
        if self.dice.f64() < self.rules.crash { Err(Crash) } else { Ok(()) }
    }
    fn subject(&self, row: &Row, reading: Option<Reading>) -> Subject {
        Subject {
            object: row.object.clone(),
            installation: "test".into(),
            namespace_path: "/shop".into(),
            handle: row.handle.clone(),
            reading,
            children: vec![],
            used: BTreeMap::new(),
            done: row.done.clone(),
            answers: BTreeMap::new(),
            operation: None,
            now: self.cloud.now(),
            cloud: None,
            machine: None,
            copied_from: None,
        }
    }
    /// Runs until `end`, starting again after every crash with what the store remembers.
    pub async fn run(mut self, end: u64) {
        while self.cloud.now() < end {
            match self.round().await {
                Ok(pause) => sleep(Duration::from_millis(pause)).await,
                Err(Crash) => sleep(Duration::from_millis(self.dice.u64(100..20_000))).await,
            }
        }
    }
    async fn round(&mut self) -> Result<u64, Crash> {
        let row = self.row();
        if row.parked.is_some() {
            return Ok(60_000);
        }
        if let Some(i) = row.intent.clone() {
            // The last attempt ended unclear, or we died while it was open.
            if i.call.again == Again::Never && self.rules.park {
                self.save(|r| r.parked = Some(format!("unclear: {}", i.call.step)));
                return Ok(0);
            }
            return self.perform(&row, i).await;
        }
        if let Some(stray) = row.strays.first().cloned() {
            return self.remove_stray(row, stray).await;
        }
        let reading = self.read(&row).await;
        let Some(mut s) = reading.map(|r| self.subject(&row, r)) else { return Ok(5_000) };
        let mut n = self.cloud.next(&s);
        if let Step::Ask { code, .. } = &n.step
            && !self.rules.confirm_missing
        {
            s.answers.insert(code.clone(), "recreate".into());
            n = self.cloud.next(&s);
        }
        // Somebody may have changed the spec while we were reading.
        if self.row().object.spec_version != row.object.spec_version {
            return Ok(0);
        }
        self.save(|r| r.object.engine_state = n.engine_state.clone());
        match n.step {
            Step::Call(c) => {
                if c.loss.is_loss() && !row.permit {
                    return Ok(30_000);
                }
                let i = self.intent(&row, c);
                if self.rules.intent {
                    self.save(|r| r.intent = Some(i.clone()));
                }
                self.maybe_crash()?;
                self.perform(&row, i).await
            }
            Step::Wait { seconds, .. } => Ok(seconds as u64 * 1000),
            Step::Settled { recheck_seconds } => Ok(recheck_seconds as u64 * 1000),
            Step::Gone => {
                self.save(|r| {
                    r.handle = None;
                    r.object.state = State::Gone;
                });
                Ok(60_000)
            }
            Step::Ask { code, .. } => {
                self.save(|r| r.parked = Some(code));
                Ok(0)
            }
            x => panic!("{x:?}"),
        }
    }
    fn intent(&mut self, row: &Row, call: Call) -> Intent {
        let fresh = if self.rules.same_token {
            format!("{}-{:08x}", row.object.name, self.dice.u32(..))
        } else {
            row.object.name.clone()
        };
        Intent { call, token: format!("{:016x}", self.dice.u64(..)), fresh }
    }
    /// `None` while a `NotFound` is too young to be believed.
    async fn read(&mut self, row: &Row) -> Option<Option<Reading>> {
        if row.handle.is_none() {
            return Some(None);
        }
        let r = self.cloud.read(&self.subject(row, None)).await;
        let now = self.cloud.now();
        if r == Reading::NotFound && self.rules.settle {
            let since = row.missing_since.unwrap_or(now);
            self.save(|r| r.missing_since = Some(since));
            return (now >= since + SETTLE).then_some(Some(r));
        }
        if !matches!(r, Reading::CannotTell { .. }) {
            self.save(|r| r.missing_since = None);
        }
        Some(Some(r))
    }
    async fn perform(&mut self, row: &Row, mut i: Intent) -> Result<u64, Crash> {
        if !self.rules.same_token {
            i.token = format!("{:016x}", self.dice.u64(..));
        }
        let p = Perform {
            subject: self.subject(row, None),
            call: i.call.clone(),
            token: i.token,
            fresh_name: i.fresh,
            attempt: 1,
        };
        // Dying in the middle of a call drops the future. The call lands anyway.
        let out = if self.dice.f64() < self.rules.crash {
            let d = Duration::from_millis(self.dice.u64(0..5_000));
            timeout(d, self.cloud.perform(&p)).await.map_err(|_| Crash)?
        } else {
            self.cloud.perform(&p).await
        };
        self.maybe_crash()?;
        let at = self.cloud.now();
        Ok(match out {
            Outcome::Done { handle, .. } => {
                self.save(|r| {
                    r.intent = None;
                    r.missing_since = None;
                    r.handle = handle.or(r.handle.take());
                    if r.object.spec_version == row.object.spec_version {
                        r.done.push(DoneStep { step: i.call.step, at });
                    }
                });
                0
            }
            Outcome::Working { .. } => unreachable!("this cloud answers at once"),
            Outcome::Refused { permanent: true, fault } => {
                self.save(|r| {
                    r.intent = None;
                    r.parked = Some(fault.code);
                });
                0
            }
            Outcome::NeedsReplacement { why } => {
                self.save(|r| {
                    r.intent = None;
                    r.parked = Some(why);
                });
                0
            }
            // This attempt did not happen, but an earlier one may still land. So a create keeps its
            // token and name until it is clear, and anything else is decided afresh.
            Outcome::Refused { .. } | Outcome::Throttled { .. } => {
                if i.call.effect != Effect::Create || i.call.again == Again::Never {
                    self.save(|r| r.intent = None);
                }
                5_000
            }
            Outcome::Unclear { .. } => 1_000,
        })
    }
    async fn remove_stray(&mut self, mut row: Row, stray: String) -> Result<u64, Crash> {
        row.object.state = State::Retiring;
        row.object.engine_state = Value::Null;
        row.handle = Some(stray.clone());
        let mut s = self.subject(&row, None);
        s.reading = Some(self.cloud.read(&s).await);
        if let Step::Call(call) = self.cloud.next(&s).step {
            let i = self.intent(&row, call);
            let p = Perform { subject: s, call: i.call, token: i.token, fresh_name: i.fresh, attempt: 1 };
            let out = self.cloud.perform(&p).await;
            if !matches!(out, Outcome::Done { .. }) {
                return Ok(2_000);
            }
        }
        self.save(|r| r.strays.retain(|x| *x != stray));
        Ok(0)
    }
}

/// Finds things with our owner mark that no row knows. Absence from the list means nothing.
pub async fn sweep(cloud: Cloud, store: Store, end: u64) {
    let mut seen = BTreeMap::<String, u64>::new();
    while cloud.now() < end {
        sleep(Duration::from_secs(120)).await;
        let Ok(found) = cloud.list("test").await else { continue };
        let now = cloud.now();
        let mut rows = store.lock().unwrap();
        for f in found {
            let Some(row) = f.object.as_ref().and_then(|o| rows.get_mut(o)) else { continue };
            let old = row.object.engine_state.get("old").and_then(Value::as_text) == Some(&f.handle);
            let known = row.handle.as_ref() == Some(&f.handle) || old || row.strays.contains(&f.handle);
            if known || row.intent.is_some() || row.parked.is_some() {
                seen.remove(&f.handle);
            } else if now >= *seen.entry(f.handle.clone()).or_insert(now) + SETTLE {
                cloud.order_delete_of(&f.handle);
                cloud.permit_loss(&row.object.id);
                row.strays.push(f.handle);
            }
        }
    }
}

pub fn claims(store: &Store) -> Vec<Claim> {
    let rows = store.lock().unwrap();
    rows.values()
        .map(|r| Claim {
            object: r.object.id.clone(),
            wanted: (r.object.state == State::Wanted).then(|| r.object.spec.clone()),
            handles: r.handle.iter().cloned().collect(),
            parked: r.parked.is_some(),
        })
        .collect()
}
