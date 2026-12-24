//! A small core for one object: it reads, asks, and performs one call at a time.
use crate::{Destroyed, World, checks::Finding};
use kermanich_model::{Id, Loss, Object, State, Value};
use kermanich_proto::engine::*;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// Where the controller dies: around the call with this number, counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kill {
    Before(usize),
    After(usize),
    /// Nobody dies, but this call is turned away with "slower" and has no effect.
    Slower(usize),
}
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    Settled,
    Gone,
    Asked(String),
    Failed(String),
    /// Too many rounds.
    Restless(String),
}

#[derive(Clone)]
struct Intent {
    call: Call,
    token: String,
    fresh_name: String,
    /// The controller died around it, so nobody knows what happened.
    unclear: bool,
    /// An earlier try was accepted and still runs. Being turned away now does not undo it.
    accepted: bool,
}

pub struct Run<'a> {
    pub engine: &'a dyn Engine,
    pub world: &'a dyn World,
    pub object: Object,
    pub handle: Option<String>,
    pub done: Vec<DoneStep>,
    pub children: Vec<Object>,
    /// Other objects that the core would show to the engine, by label.
    pub used: BTreeMap<String, Object>,
    pub answers: BTreeMap<String, String>,
    pub operation: Option<String>,
    /// See `Subject::copied_from`.
    pub copied_from: Option<Id>,
    pub reading: Option<Reading>,
    pub next: Option<Next>,
    /// Every call that was performed, repeats included.
    pub calls: Vec<Call>,
    pub kill: Option<Kill>,
    pub findings: Vec<Finding>,
    /// Looks and never writes.
    pub observe: bool,
    intent: Option<Intent>,
    numbers: u64,
}

impl<'a> Run<'a> {
    pub fn new(engine: &'a dyn Engine, world: &'a dyn World, object: Object) -> Run<'a> {
        Run {
            engine,
            world,
            object,
            handle: None,
            done: vec![],
            children: vec![],
            used: BTreeMap::new(),
            answers: BTreeMap::new(),
            operation: None,
            copied_from: None,
            reading: None,
            next: None,
            calls: vec![],
            kill: None,
            findings: vec![],
            observe: false,
            intent: None,
            numbers: 0,
        }
    }
    pub fn subject(&self) -> Subject {
        Subject {
            object: self.object.clone(),
            installation: "conform".into(),
            namespace_path: "/conform".into(),
            handle: self.handle.clone(),
            reading: self.reading.clone(),
            children: self.children.clone(),
            used: self.used.clone(),
            done: self.done.clone(),
            answers: self.answers.clone(),
            operation: self.operation.clone(),
            now: self.world.now(),
            cloud: self.world.cloud(self.observe),
            machine: None,
            copied_from: self.copied_from.clone(),
        }
    }
    pub fn change(&mut self, spec: Value) {
        self.object.spec = spec;
        self.object.spec_version += 1;
        self.done.clear();
    }
    pub fn retire(&mut self) {
        self.object.state = State::Retiring;
    }

    /// Goes on until nothing is left to do.
    pub async fn settle(&mut self) -> End {
        let mut last = String::new();
        for _ in 0..400 {
            match self.step().await {
                Ok(what) => last = what,
                Err(end) => return end,
            }
        }
        End::Restless(last)
    }
    /// One look and what follows from it. `Ok`: there may be more, `Err`: it stops here.
    pub async fn step(&mut self) -> Result<String, End> {
        if let Some(i) = self.intent.take() {
            self.repeat(i).await?;
            return Ok("again".into());
        }
        self.read().await;
        let subject = self.subject();
        let began = Instant::now();
        let next = self.engine.next(&subject);
        let mut took = began.elapsed();
        // A busy machine is no slow engine. It is a function, so it can simply be asked again.
        for _ in 0..3 {
            if took > Duration::from_millis(100) {
                let began = Instant::now();
                let _ = self.engine.next(&subject);
                took = took.min(began.elapsed());
            }
        }
        if took > Duration::from_millis(100) {
            self.finding(8, format!("`next` took {} ms, at most 100 are allowed", took.as_millis()));
        }
        self.object.engine_state = next.engine_state.clone();
        self.object.status = next.status.clone();
        self.answers.clear();
        self.operation = None;
        self.next = Some(next.clone());
        match next.step {
            Step::Call(call) => {
                let last = format!("call `{}`", call.step);
                self.numbers += 1;
                let id = format!("{}-{}", self.object.id.short(), self.numbers);
                let token = format!("{}-{}", self.object.id, self.numbers);
                let i =
                    Intent { call, token, fresh_name: format!("c-{id}"), unclear: false, accepted: false };
                self.perform(i).await;
                Ok(last)
            }
            Step::Children(list) => {
                self.children = self.world.children(&self.object, &list).await;
                Ok("children".into())
            }
            Step::Wait { seconds, why } => {
                tokio::time::sleep(Duration::from_secs(seconds.max(1) as u64)).await;
                Ok(why)
            }
            Step::Settled { .. } => Err(End::Settled),
            Step::Gone => Err(End::Gone),
            Step::Ask { code, .. } => Err(End::Asked(code)),
            Step::Failed(f) => Err(End::Failed(f.to_string())),
        }
    }
    pub(crate) fn finding(&mut self, check: u8, text: String) {
        let f = Finding { check, text };
        if !self.findings.contains(&f) {
            self.findings.push(f);
        }
    }
    fn believed_after(&self) -> Duration {
        let m = self.engine.describe();
        let t = m.types.iter().find(|t| t.kind == self.object.kind);
        let manifest = t.map_or(0, |t| t.longest_call_seconds + t.listing_delay_seconds);
        self.world.settle().unwrap_or(Duration::from_secs(manifest as u64))
    }
    async fn read(&mut self) {
        if self.handle.is_none() {
            self.reading = None;
            return;
        }
        let until = tokio::time::Instant::now() + self.believed_after();
        loop {
            let r = self.engine.read(&self.subject()).await;
            let young = r == Reading::NotFound && tokio::time::Instant::now() < until;
            self.reading = Some(r);
            if !young {
                return;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
    /// After a crash or an unclear answer.
    async fn repeat(&mut self, i: Intent) -> Result<(), End> {
        match i.call.again {
            Again::Never => return Err(End::Asked("Unclear".into())),
            Again::Mark => {
                tokio::time::sleep(self.believed_after()).await;
                match self.engine.find(&self.request(&i)).await {
                    Ok(f) if !f.is_empty() => {
                        self.handle = Some(f[0].handle.clone());
                        self.finished(&i.call);
                        return Ok(());
                    }
                    Ok(_) => {}
                    Err(_) => {
                        self.intent = Some(i);
                        return Ok(());
                    }
                }
            }
            _ => {}
        }
        self.perform(i).await;
        Ok(())
    }
    fn request(&self, i: &Intent) -> Perform {
        Perform {
            subject: self.subject(),
            call: i.call.clone(),
            token: i.token.clone(),
            fresh_name: i.fresh_name.clone(),
            attempt: if i.unclear { 2 } else { 1 },
        }
    }
    fn finished(&mut self, c: &Call) {
        self.done.push(DoneStep { step: c.step.clone(), at: self.subject().now });
    }
    async fn perform(&mut self, mut i: Intent) {
        let number = self.calls.len();
        if self.kill == Some(Kill::Before(number)) {
            self.kill = None;
            i.unclear = true;
            self.intent = Some(i);
            return;
        }
        if self.kill == Some(Kill::Slower(number)) {
            self.kill = None;
            self.intent = ((i.unclear || i.accepted) && i.call.effect == Effect::Create).then_some(i);
            return;
        }
        let before = self.world.destroyed().await;
        let out = self.engine.perform(&self.request(&i)).await;
        self.calls.push(i.call.clone());
        self.compare(&i.call, &before).await;
        if self.kill == Some(Kill::After(number)) {
            self.kill = None;
            i.unclear = true;
            self.intent = Some(i);
            return;
        }
        match out {
            Outcome::Done { handle, .. } => {
                self.handle = handle.or(self.handle.take());
                self.finished(&i.call);
            }
            Outcome::Unclear { .. } => {
                tokio::time::sleep(Duration::from_millis(100)).await;
                i.unclear = true;
                self.intent = Some(i);
            }
            // Accepted and still running: the same call with the same token continues it.
            Outcome::Working { after_seconds, .. } => {
                i.accepted = true;
                tokio::time::sleep(Duration::from_secs(after_seconds as u64)).await;
                self.intent = Some(i);
            }
            Outcome::Throttled { after_seconds } => {
                tokio::time::sleep(Duration::from_secs(after_seconds as u64)).await;
                self.intent = ((i.unclear || i.accepted) && i.call.effect == Effect::Create).then_some(i);
            }
            Outcome::Refused { .. } | Outcome::NeedsReplacement { .. } => {
                tokio::time::sleep(Duration::from_secs(1)).await;
                self.intent = ((i.unclear || i.accepted) && i.call.effect == Effect::Create).then_some(i);
            }
        }
    }
    /// What the backend lost during the call against what the call had declared.
    async fn compare(&mut self, c: &Call, before: &[Destroyed]) {
        for d in self.world.destroyed().await.into_iter().skip(before.len()) {
            if c.effect != Effect::Delete {
                self.finding(
                    5,
                    format!("`{}` destroyed {} but is declared as {:?}", c.step, d.what, c.effect),
                );
            }
            if d.data && c.loss == Loss::Nothing {
                self.finding(5, format!("`{}` destroyed data ({}) and declares no loss", c.step, d.what));
            }
        }
    }
}
