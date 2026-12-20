use crate::{Case, End, Kill, Run, World, object};
use kermanich_model::{Action, Certainty, Object, PlanLine, Value, cloud::came_true};
use kermanich_proto::engine::*;
use std::{
    fmt,
    time::{Duration, Instant},
};

/// One broken promise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// Number in `spec1.md`, section 11.
    pub check: u8,
    pub text: String,
}
impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "check {}: {}", self.check, self.text)
    }
}

struct Checks<'a> {
    engine: &'a dyn Engine,
    world: &'a dyn World,
    case: &'a Case,
    out: Vec<Finding>,
    number: usize,
}

/// Runs all checks. An empty list means the engine conforms.
pub async fn check(engine: &dyn Engine, world: &dyn World, case: &Case) -> Result<Vec<Finding>, String> {
    let change = case.change.as_ref().map(|c| object(&case.kind, &case.name, c)).transpose()?;
    let mut c = Checks { engine, world, case, out: vec![], number: 0 };
    c.life(change.as_ref().map(|o| &o.spec)).await?;
    c.kills(change.as_ref().map(|o| &o.spec)).await?;
    c.adoption().await?;
    Ok(c.out)
}

impl<'a> Checks<'a> {
    fn fresh(&mut self) -> Result<Run<'a>, String> {
        self.number += 1;
        let name = format!("{}{}", self.case.name, self.number);
        Ok(Run::new(self.engine, self.world, object(&self.case.kind, &name, &self.case.spec)?))
    }
    fn say(&mut self, check: u8, text: impl Into<String>) {
        let f = Finding { check, text: text.into() };
        if !self.out.contains(&f) {
            self.out.push(f);
        }
    }
    fn take(&mut self, run: &mut Run) {
        for f in std::mem::take(&mut run.findings) {
            self.say(f.check, f.text);
        }
    }

    /// One object from its plan to its end, with checks 1, 2, 4, 5, 6 and 8 on the way.
    async fn life(&mut self, change: Option<&Value>) -> Result<(), String> {
        let mut run = self.fresh()?;
        let input =
            PlanInput { before: None, after: Some(run.object.clone()), namespace_path: "/conform".into() };
        self.looks(&run, &input, "a new object").await;
        let end = run.settle().await;
        self.take(&mut run);
        if end != End::Settled {
            self.say(3, format!("a new object did not settle: {end:?}"));
            return Ok(());
        }
        self.unchanged(&mut run, "creation").await;
        self.errors(&run).await;

        if let Some(spec) = change {
            let before = run.subject();
            run.change(spec.clone());
            let after = Some(run.object.clone());
            let input = PlanInput { before: Some(before), after, namespace_path: "/conform".into() };
            let lines = self.looks(&run, &input, "a changed object").await;
            let calls = run.calls.len();
            let end = run.settle().await;
            self.take(&mut run);
            if end != End::Settled {
                self.say(3, format!("a changed object did not settle: {end:?}"));
                return Ok(());
            }
            self.came_true(&run, &lines, run.calls.len() > calls);
            self.unchanged(&mut run, "a change").await;
        }

        let before = Some(run.subject());
        run.retire();
        let input = PlanInput { before, after: None, namespace_path: "/conform".into() };
        self.looks(&run, &input, "a retiring object").await;
        let end = run.settle().await;
        self.take(&mut run);
        if end != End::Gone {
            self.say(3, format!("a retired object did not go away: {end:?}"));
        } else if self.world.count(&run.object).await != 0 {
            self.say(3, "something is left outside of a retired object");
        }
        if let Some(m) = self.world.memory().await.filter(|m| *m > 64 << 20) {
            self.say(8, format!("the engine uses {} MiB, at most 64 are allowed", m >> 20));
        }
        Ok(())
    }

    /// Check 1: looking changes nothing, and `next` is a function.
    async fn looks(&mut self, run: &Run<'_>, input: &PlanInput, what: &str) -> Vec<PlanLine> {
        let before = self.world.snapshot().await;
        let mut s = run.subject();
        if s.handle.is_some() {
            s.reading = Some(self.engine.read(&s).await);
        }
        if self.engine.next(&s) != self.engine.next(&s) {
            self.say(1, format!("two questions to `next` about {what} gave two answers"));
        }
        let began = Instant::now();
        let lines = match self.engine.plan(input).await {
            Ok(l) => l,
            Err(f) => {
                self.say(4, format!("no plan for {what}: {f}"));
                vec![]
            }
        };
        if began.elapsed() > Duration::from_secs(30) {
            self.say(8, format!("the plan for {what} took more than 30 s"));
        }
        let _ = self.engine.list("conform").await;
        if self.world.snapshot().await != before {
            self.say(1, format!("planning, reading or asking about {what} changed something outside"));
        }
        lines
    }
    /// Check 2.
    async fn unchanged(&mut self, run: &mut Run<'_>, after: &str) {
        let calls = run.calls.len();
        for _ in 0..2 {
            let end = run.settle().await;
            if end != End::Settled {
                self.say(
                    2,
                    format!("nothing changed after {after}, but it is not settled any more: {end:?}"),
                );
            }
        }
        self.take(run);
        if let Some(c) = run.calls.get(calls) {
            self.say(2, format!("nothing changed after {after}, but `{}` was called again", c.step));
        }
    }
    /// Check 4.
    fn came_true(&mut self, run: &Run<'_>, lines: &[PlanLine], acted: bool) {
        if acted && !lines.iter().any(|l| l.action != Action::None) {
            self.say(4, "the plan showed no change, but the engine changed something");
        }
        let Some(Reading::Found { values, .. }) = &run.reading else { return };
        for l in lines.iter().filter(|l| l.certainty == Certainty::Exact && !l.path.is_empty()) {
            let path = l.path.strip_prefix("spec.").unwrap_or(&l.path);
            let cloud = kermanich_types::get(&run.object.kind).filter(|d| d.cloud.is_some());
            let wrong = match cloud {
                Some(d) => came_true(d, path, &l.before, &l.after, values) == Some(false),
                None => values.get(path) != Some(&l.after),
            };
            if wrong {
                self.say(
                    4,
                    format!(
                        "the plan said exactly {path} = {:?}, the reading says {:?}",
                        l.after,
                        values.get(path)
                    ),
                );
            }
        }
    }
    /// Check 6: an error is never absence, and never success.
    async fn errors(&mut self, run: &Run<'_>) {
        let s = run.subject();
        self.world.set_broken(true).await;
        match self.engine.read(&s).await {
            Reading::CannotTell { .. } => {}
            r => self.say(6, format!("the backend failed, but `read` says {r:?}")),
        }
        if let Ok(l) = self.engine.list("conform").await {
            self.say(6, format!("the backend failed, but `list` gives {} things", l.len()));
        }
        let mut gone = s.clone();
        gone.reading = Some(Reading::CannotTell { why: "test".into() });
        if let Step::Call(c) = self.engine.next(&gone).step {
            self.say(6, format!("the reading was an error, but `next` wants to call `{}`", c.step));
        }
        if let Some(call) = run.calls.first() {
            let name = format!("{}-broken", run.object.id.short());
            let p =
                Perform { subject: s, call: call.clone(), token: name.clone(), fresh_name: name, attempt: 1 };
            if let Outcome::Done { .. } = self.engine.perform(&p).await {
                self.say(6, format!("the backend failed, but `{}` says it is done", call.step));
            }
        }
        self.world.set_broken(false).await;
    }

    /// Check 3: dies once at every possible place of a whole life.
    async fn kills(&mut self, change: Option<&Value>) -> Result<(), String> {
        let mut number = 0;
        loop {
            let mut reached = false;
            for kill in [Kill::Before(number), Kill::After(number), Kill::Slower(number)] {
                let mut run = self.fresh()?;
                run.kill = Some(kill);
                let mut end = run.settle().await;
                if end == End::Settled
                    && let Some(spec) = change
                {
                    self.alone(&run.object, kill).await;
                    let before = Some(run.subject());
                    run.change(spec.clone());
                    let after = Some(run.object.clone());
                    let input = PlanInput { before, after, namespace_path: "/conform".into() };
                    let lines = self.engine.plan(&input).await.unwrap_or_default();
                    end = run.settle().await;
                    if end == End::Settled {
                        // An order that got lost on the way also looks settled.
                        self.came_true(&run, &lines, false);
                    }
                }
                reached |= run.kill.is_none();
                match end {
                    End::Settled => self.alone(&run.object, kill).await,
                    // Allowed where a repeat cannot be safe. A person goes on from here.
                    End::Asked(c) if c == "Unclear" => continue,
                    e => self.say(3, format!("killed {kill:?}, it did not settle: {e:?}")),
                }
                run.retire();
                match run.settle().await {
                    End::Gone if self.world.count(&run.object).await == 0 => {}
                    End::Asked(c) if c == "Unclear" => {}
                    e => self.say(3, format!("killed {kill:?}, it did not go away: {e:?}")),
                }
                self.take(&mut run);
                reached |= run.kill.is_none();
            }
            if !reached {
                return Ok(());
            }
            number += 1;
        }
    }
    async fn alone(&mut self, o: &Object, kill: Kill) {
        let n = self.world.count(o).await;
        if n != 1 {
            self.say(3, format!("killed {kill:?}, there are {n} outside objects instead of one"));
        }
    }

    /// Check 7.
    async fn adoption(&mut self) -> Result<(), String> {
        let mut run = self.fresh()?;
        run.handle = self.world.by_hand(&run.object).await;
        if run.handle.is_none() {
            return Ok(());
        }
        // In a cloud an adopted object is only observed until somebody says otherwise.
        run.observe = true;
        let end = run.settle().await;
        self.take(&mut run);
        if end != End::Settled {
            self.say(7, format!("an adopted object did not settle: {end:?}"));
        }
        if let Some(c) = run.calls.first() {
            self.say(7, format!("an adopted object that matches was changed by `{}`", c.step));
        }
        if let Some(d) = run.next.iter().flat_map(|n| &n.drift).next() {
            self.say(7, format!("an adopted object that matches has the difference {}", d.path));
        }
        Ok(())
    }
}
