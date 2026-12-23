use kermanich_model::{Id, Value, value::Map};
use kermanich_proto::{
    Fault,
    engine::{Effect, Outcome, Perform},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use tokio::time::Instant;

use crate::engine::{LISTING_DELAY, LONGEST_CALL};

/// Chances between 0 and 1 for each call or read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Faults {
    /// The request never arrives.
    pub lost_request: f64,
    /// It took effect, but nobody heard so.
    pub lost_answer: f64,
    /// The caller gives up, and the call lands later, within `LONGEST_CALL`.
    pub late: f64,
    /// Lands after `LONGEST_CALL`: the cloud breaks its own promise.
    pub very_late: f64,
    pub throttled: f64,
    pub denied: f64,
    /// An update is refused for now.
    pub refused: f64,
    /// A read, listing or lookup fails.
    pub cannot_tell: f64,
    /// New, changed and deleted things show up in reads and listings only after a while.
    pub lag: bool,
}
impl Faults {
    pub const NONE: Faults = Faults {
        lost_request: 0.0,
        lost_answer: 0.0,
        late: 0.0,
        very_late: 0.0,
        throttled: 0.0,
        denied: 0.0,
        refused: 0.0,
        cannot_tell: 0.0,
        lag: false,
    };
    pub const HOSTILE: Faults = Faults {
        lost_request: 0.03,
        lost_answer: 0.05,
        late: 0.05,
        very_late: 0.002,
        throttled: 0.05,
        denied: 0.02,
        refused: 0.05,
        cannot_tell: 0.05,
        lag: true,
    };
}

/// What happens to one call. Tests can force it with `Cloud::force`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Normal,
    LostRequest,
    LostAnswer,
    Late,
    VeryLate,
    Throttled,
    Denied,
    Refused,
    NeedsReplacement,
}

/// One object in the cloud.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub handle: String,
    pub kind: String,
    /// The owner mark. Networks cannot carry one.
    pub mark: Option<(String, Id)>,
    /// Who really caused it. Only the judge may look.
    pub cause: Option<Id>,
    pub values: Map,
    pub born: u64,
    pub dead: Option<u64>,
    /// Passwords and the like: set, but never shown.
    pub hidden: bool,
    pub(crate) before: Map,
    pub(crate) seen_from: u64,
    pub(crate) listed_from: u64,
    pub(crate) change_seen_from: u64,
    pub(crate) gone_from: u64,
}

/// One call that took effect or was turned down, in the cloud's own log.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub at: u64,
    pub by: Id,
    pub step: String,
    pub effect: Effect,
    pub handle: Option<String>,
    /// False for a repeat that changed nothing.
    pub changed: bool,
}

pub(crate) struct State {
    seed: u64,
    start: Instant,
    pub faults: Faults,
    forced: VecDeque<Fate>,
    dice: BTreeMap<Id, fastrand::Rng>,
    /// Everything that ever existed, oldest first.
    pub things: Vec<Thing>,
    live: BTreeMap<String, usize>,
    tokens: BTreeMap<String, String>,
    flying: BTreeMap<(u64, u64), Perform>,
    /// While a call lands: when it did. We look only when somebody asks, which may be much later.
    landing: Option<u64>,
    results: BTreeMap<u64, Outcome>,
    calls: u64,
    names: u64,
    pub log: Vec<Entry>,
    pub ordered: BTreeSet<Id>,
    pub ordered_handles: BTreeSet<String>,
    pub permits: BTreeSet<Id>,
    pub damage: Vec<crate::Damage>,
}

#[derive(Clone)]
pub struct Cloud(Arc<Mutex<State>>);

impl Cloud {
    pub fn new(seed: u64, faults: Faults) -> Cloud {
        Cloud(Arc::new(Mutex::new(State {
            seed,
            start: Instant::now(),
            faults,
            forced: VecDeque::new(),
            dice: BTreeMap::new(),
            things: vec![],
            live: BTreeMap::new(),
            tokens: BTreeMap::new(),
            flying: BTreeMap::new(),
            landing: None,
            results: BTreeMap::new(),
            calls: 0,
            names: 0,
            log: vec![],
            ordered: BTreeSet::new(),
            ordered_handles: BTreeSet::new(),
            permits: BTreeSet::new(),
            damage: vec![],
        })))
    }
    /// Lets everything land that is due, then gives the state.
    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        s.land();
        s
    }
    pub fn set_faults(&self, f: Faults) {
        self.state().faults = f;
    }
    /// The next calls meet these fates, in this order, before chance decides again.
    pub fn force(&self, fates: impl IntoIterator<Item = Fate>) {
        self.state().forced.extend(fates);
    }
    /// Milliseconds since this cloud was made.
    pub fn now(&self) -> u64 {
        self.state().now()
    }
    pub fn things(&self) -> Vec<Thing> {
        self.state().things.iter().filter(|t| t.dead.is_none()).cloned().collect()
    }
    pub fn log(&self) -> Vec<Entry> {
        self.state().log.clone()
    }

    /// The judge counts a delete of this object's things as ordered from now on.
    pub fn order_delete(&self, object: &Id) {
        self.state().ordered.insert(object.clone());
    }
    /// The same for one thing only, as in a replacement.
    pub fn order_delete_of(&self, handle: &str) {
        self.state().ordered_handles.insert(handle.into());
    }
    /// A person agreed that this object's data may be lost.
    pub fn permit_loss(&self, object: &Id) {
        self.state().permits.insert(object.clone());
    }

    pub fn stranger_creates(&self, kind: &str, values: Value) -> String {
        let mut s = self.state();
        let handle = s.fresh_handle(kind);
        s.create(kind, handle.clone(), values.as_map().cloned().unwrap_or_default(), None, None);
        handle
    }
    /// False when there is no such thing.
    pub fn stranger_deletes(&self, handle: &str) -> bool {
        self.state().kill(handle).is_some()
    }
    pub fn stranger_changes(&self, handle: &str, field: &str, value: Value) -> bool {
        self.state().change(handle, Map::from([(field.to_owned(), value)]), false)
    }

    /// Sends a call. It lands whether or not the caller waits for the answer.
    pub(crate) async fn send(&self, p: &Perform) -> Outcome {
        let (ticket, answer_at, fate) = self.state().launch(p);
        let start = self.state().start;
        tokio::time::sleep_until(start + Duration::from_millis(answer_at)).await;
        match fate {
            Fate::Throttled => Outcome::Throttled { after_seconds: 5 },
            Fate::Denied => refused("AccessDenied", "the account may not do this", false),
            Fate::Refused => refused("NotNow", "the object is busy", false),
            Fate::NeedsReplacement => {
                Outcome::NeedsReplacement { why: "this change needs a new object".into() }
            }
            Fate::Normal => self.state().results.remove(&ticket).unwrap_or_else(unclear),
            _ => unclear(),
        }
    }
    /// Waits as long as a read takes. False when the answer is an error.
    pub(crate) async fn look(&self, by: &Id) -> bool {
        let (wait, ok) = {
            let mut s = self.state();
            let chance = s.faults.cannot_tell;
            let dice = s.dice(by);
            (dice.u64(5..200), dice.f64() >= chance)
        };
        tokio::time::sleep(Duration::from_millis(wait)).await;
        ok
    }
}
fn unclear() -> Outcome {
    Outcome::Unclear { why: "no answer in time".into() }
}
fn refused(code: &str, text: &str, permanent: bool) -> Outcome {
    Outcome::Refused { fault: Fault::new(code, text), permanent }
}

impl State {
    pub fn now(&self) -> u64 {
        self.landing.unwrap_or_else(|| Instant::now().duration_since(self.start).as_millis() as u64)
    }
    /// Chance is drawn per object, so one object's history does not depend on the others.
    fn dice(&mut self, by: &Id) -> &mut fastrand::Rng {
        let seed = self.seed;
        self.dice.entry(by.clone()).or_insert_with(|| {
            let h = by
                .as_str()
                .bytes()
                .fold(0xcbf2_9ce4_8422_2325, |h: u64, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
            fastrand::Rng::with_seed(h ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15))
        })
    }
    fn fate(&mut self, p: &Perform) -> Fate {
        if let Some(f) = self.forced.pop_front() {
            return f;
        }
        let f = self.faults;
        let x = self.dice(&p.subject.object.id).f64();
        let refused = if p.call.effect == Effect::Change { f.refused } else { 0.0 };
        let mut sum = 0.0;
        for (chance, fate) in [
            (f.lost_request, Fate::LostRequest),
            (f.lost_answer, Fate::LostAnswer),
            (f.late, Fate::Late),
            (f.very_late, Fate::VeryLate),
            (f.throttled, Fate::Throttled),
            (f.denied, Fate::Denied),
            (refused, Fate::Refused),
        ] {
            sum += chance;
            if x < sum {
                return fate;
            }
        }
        Fate::Normal
    }
    /// Gives the ticket, the time of the answer, and what happens.
    fn launch(&mut self, p: &Perform) -> (u64, u64, Fate) {
        let fate = self.fate(p);
        let now = self.now();
        let longest = LONGEST_CALL as u64 * 1000;
        let dice = self.dice(&p.subject.object.id);
        let quick = dice.u64(20..2_000);
        let patience = dice.u64(5_000..30_000);
        let (lands, answers) = match fate {
            Fate::Normal => (Some(quick), quick + dice.u64(1..200)),
            Fate::LostAnswer => (Some(quick), patience),
            Fate::Late => (Some(dice.u64(patience..longest)), patience),
            Fate::VeryLate => (Some(dice.u64(longest..longest * 10)), patience),
            Fate::LostRequest => (None, patience),
            _ => (None, quick),
        };
        self.calls += 1;
        if let Some(after) = lands {
            self.flying.insert((now + after, self.calls), p.clone());
        }
        (self.calls, now + answers, fate)
    }
    fn land(&mut self) {
        let now = self.now();
        while let Some(first) = self.flying.first_entry().filter(|e| e.key().0 <= now) {
            let ((at, ticket), p) = first.remove_entry();
            self.landing = Some(at);
            let out = self.act(at, &p);
            self.landing = None;
            self.results.insert(ticket, out);
        }
    }

    /// The call takes effect now.
    fn act(&mut self, at: u64, p: &Perform) -> Outcome {
        let o = &p.subject.object;
        let values = p.call.request.as_map().cloned().unwrap_or_default();
        let (handle, changed) = match p.call.effect {
            Effect::Create => {
                let known = match o.kind.as_str() {
                    "Database" => self.tokens.get(&p.token).cloned(),
                    "Shelf" => self.live.get(&p.fresh_name).map(|_| p.fresh_name.clone()),
                    _ => None,
                };
                match known {
                    Some(h) if o.kind == "Shelf" && self.owner(&h) != Some(&o.id) => {
                        return refused("NameTaken", "a bucket of this name belongs to somebody else", true);
                    }
                    Some(h) => (Some(h), false),
                    None => {
                        let h = match o.kind.as_str() {
                            "Shelf" => p.fresh_name.clone(),
                            k => self.fresh_handle(k),
                        };
                        let mark =
                            (o.kind != "Network").then(|| (p.subject.installation.clone(), o.id.clone()));
                        // An older attempt of the same call that lands after a stranger's delete is
                        // nobody's decision.
                        if !self.tokens.contains_key(&p.token) {
                            self.judge_create(o);
                        }
                        self.create(&o.kind, h.clone(), values, mark, Some(o.id.clone()));
                        self.tokens.insert(p.token.clone(), h.clone());
                        (Some(h), true)
                    }
                }
            }
            Effect::Change | Effect::Run => {
                let Some(h) = p.call.target.clone().filter(|h| self.live.contains_key(h)) else {
                    return refused("NoSuchObject", "there is no such object", false);
                };
                if self.shrinks(&h, &values) {
                    return refused("CannotShrink", "a database can only grow", true);
                }
                let hidden = p.call.step.starts_with("set-password");
                let changed = self.change(&h, values, hidden);
                (Some(h), changed)
            }
            Effect::Delete => {
                let target = p.call.target.clone().unwrap_or_default();
                self.judge_delete(o, &target);
                let changed = self.kill(&target).is_some();
                (None, changed)
            }
        };
        self.log.push(Entry {
            at,
            by: o.id.clone(),
            step: p.call.step.clone(),
            effect: p.call.effect,
            handle: handle.clone().or_else(|| p.call.target.clone()),
            changed,
        });
        Outcome::Done { handle, reading: None }
    }

    pub fn find_live(&self, handle: &str) -> Option<&Thing> {
        self.live.get(handle).map(|i| &self.things[*i])
    }
    fn owner(&self, handle: &str) -> Option<&Id> {
        self.find_live(handle)?.mark.as_ref().map(|m| &m.1)
    }
    fn shrinks(&self, handle: &str, new: &Map) -> bool {
        let size = |m: &Map| m.get("size").and_then(Value::as_int);
        self.find_live(handle).is_some_and(|t| size(new) < size(&t.values) && size(new).is_some())
    }
    fn fresh_handle(&mut self, kind: &str) -> String {
        self.names += 1;
        format!("{}-{:06}", kind.to_lowercase(), self.names)
    }
    /// When a change becomes visible to reads and to listings.
    fn lag(&mut self, by: Option<&Id>) -> (u64, u64) {
        let now = self.now();
        if !self.faults.lag {
            return (now, now);
        }
        let nobody = Id::from_parts(0, 0);
        let longest = LISTING_DELAY as u64 * 1000;
        let dice = self.dice(by.unwrap_or(&nobody));
        (now + dice.u64(0..longest / 6), now + dice.u64(0..longest))
    }
    fn create(
        &mut self,
        kind: &str,
        handle: String,
        values: Map,
        mark: Option<(String, Id)>,
        cause: Option<Id>,
    ) {
        let born = self.now();
        let (seen_from, listed_from) = self.lag(cause.as_ref());
        self.live.insert(handle.clone(), self.things.len());
        self.things.push(Thing {
            handle,
            kind: kind.into(),
            mark,
            cause,
            before: values.clone(),
            values,
            born,
            dead: None,
            hidden: false,
            seen_from,
            listed_from,
            change_seen_from: born,
            gone_from: 0,
        });
    }
    fn change(&mut self, handle: &str, values: Map, hidden: bool) -> bool {
        let Some(&i) = self.live.get(handle) else { return false };
        let cause = self.things[i].cause.clone();
        let (seen, _) = self.lag(cause.as_ref());
        let t = &mut self.things[i];
        t.hidden |= hidden;
        let mut after = t.values.clone();
        after.extend(values);
        let changed = hidden || after != t.values;
        t.before = std::mem::replace(&mut t.values, after);
        t.change_seen_from = seen;
        changed
    }
    fn kill(&mut self, handle: &str) -> Option<usize> {
        let i = self.live.remove(handle)?;
        let cause = self.things[i].cause.clone();
        let (seen, _) = self.lag(cause.as_ref());
        let now = self.now();
        let t = &mut self.things[i];
        t.dead = Some(now);
        t.gone_from = seen;
        Some(i)
    }
    /// What a read sees, which may be behind the truth.
    pub fn view(&self, handle: &str) -> Option<Map> {
        let now = self.now();
        let t = self.things.iter().rev().find(|t| t.handle == handle)?;
        if now < t.seen_from || t.dead.is_some() && now >= t.gone_from {
            return None;
        }
        Some(if now < t.change_seen_from { t.before.clone() } else { t.values.clone() })
    }
    /// Marked things that a listing shows now.
    pub fn listed<'a>(&'a self, installation: &'a str) -> impl Iterator<Item = &'a Thing> {
        let now = self.now();
        self.things.iter().filter(move |t| {
            t.mark.as_ref().is_some_and(|m| m.0 == installation)
                && now >= t.listed_from
                && (t.dead.is_none() || now < t.gone_from)
        })
    }
}
