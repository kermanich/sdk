use kermanich_conform::{Case, Remote, Simulated, check, load};
use kermanich_model::{Loss, Object, PlanLine, Value};
use kermanich_proto::{BoxFuture, Fault, engine::*, wire};
use kermanich_sim::{Cloud, Faults};
use std::sync::atomic::{AtomicU64, Ordering};

fn case(kind: &str) -> Case {
    let none: Vec<(&str, Value)> = vec![];
    let (spec, change) = match kind {
        "Database" => (none, vec![("size", Value::Int(3)), ("engine", "b".into()), ("password", "p".into())]),
        "Shelf" => (none, vec![("public", Value::Bool(true))]),
        _ => (none, vec![("label", Value::text("y"))]),
    };
    Case { name: "c".into(), kind: kind.into(), spec: Value::map(spec), change: Some(Value::map(change)) }
}

#[tokio::test(start_paused = true)]
async fn simcloud_conforms() {
    for kind in ["Database", "Shelf", "Network"] {
        let cloud = Cloud::new(1, Faults::NONE);
        let found = check(&cloud, &Simulated(cloud.clone()), &case(kind)).await.unwrap();
        assert_eq!(found, [], "{kind}");
        assert!(cloud.log().len() > 10, "{kind}: the checks did something");
    }
}

/// Ways to be a bad engine.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Bad {
    PlanWrites,
    NextIsNoFunction,
    NeverQuiet,
    NewTokenEachTime,
    PlanIsWrong,
    PlanIsSilent,
    HidesLoss,
    HidesDelete,
    ErrorIsAbsence,
    ErrorIsEmptyList,
    ErrorIsDone,
    WritesOnAdoption,
    SlowNext,
}
struct Broken {
    cloud: Cloud,
    bad: Bad,
    count: AtomicU64,
}
impl Broken {
    fn number(&self) -> u64 {
        self.count.fetch_add(1, Ordering::Relaxed)
    }
}
impl Engine for Broken {
    fn describe(&self) -> Manifest {
        self.cloud.describe()
    }
    fn check(&self, o: &Object) -> Vec<Fault> {
        self.cloud.check(o)
    }
    fn next(&self, s: &Subject) -> Next {
        let mut n = self.cloud.next(s);
        let touch = |step: &str| {
            Step::Call(Call {
                step: step.into(),
                effect: Effect::Change,
                again: Again::Harmless,
                target: s.handle.clone(),
                loss: Loss::Nothing,
                longest_seconds: 1,
                request: Value::map::<&str>([]),
            })
        };
        let settled = matches!(n.step, Step::Settled { .. });
        match self.bad {
            Bad::NextIsNoFunction => n.status = Value::Int(self.number() as i64),
            Bad::NeverQuiet if settled && self.number() % 2 == 1 => n.step = touch("again"),
            Bad::WritesOnAdoption if settled && s.done.is_empty() && s.object.spec_version == 1 => {
                n.step = touch("tag")
            }
            Bad::SlowNext => std::thread::sleep(std::time::Duration::from_millis(120)),
            _ => {}
        }
        if let Step::Call(c) = &mut n.step
            && c.effect == Effect::Delete
        {
            match self.bad {
                Bad::HidesLoss => c.loss = Loss::Nothing,
                Bad::HidesDelete => c.effect = Effect::Change,
                _ => {}
            }
        }
        n
    }
    fn read<'a>(&'a self, s: &'a Subject) -> BoxFuture<'a, Reading> {
        Box::pin(async {
            match self.cloud.read(s).await {
                Reading::CannotTell { .. } if self.bad == Bad::ErrorIsAbsence => Reading::NotFound,
                r => r,
            }
        })
    }
    fn plan<'a>(&'a self, i: &'a PlanInput) -> BoxFuture<'a, Result<Vec<PlanLine>, Fault>> {
        Box::pin(async {
            let mut lines = self.cloud.plan(i).await?;
            match self.bad {
                Bad::PlanWrites => drop(self.cloud.stranger_creates("Shelf", Value::Null)),
                Bad::PlanIsWrong => lines.iter_mut().for_each(|l| l.after = Value::Int(77)),
                Bad::PlanIsSilent => lines.clear(),
                _ => {}
            }
            Ok(lines)
        })
    }
    fn perform<'a>(&'a self, p: &'a Perform) -> BoxFuture<'a, Outcome> {
        Box::pin(async {
            let mut p = p.clone();
            if self.bad == Bad::NewTokenEachTime {
                p.token = self.number().to_string();
            }
            if p.call.step.starts_with("delete") {
                p.call.effect = Effect::Delete;
            }
            match self.cloud.perform(&p).await {
                Outcome::Refused { .. } if self.bad == Bad::ErrorIsDone => {
                    Outcome::Done { handle: None, reading: None }
                }
                o => o,
            }
        })
    }
    fn find<'a>(&'a self, p: &'a Perform) -> BoxFuture<'a, Result<Vec<Found>, Fault>> {
        self.cloud.find(p)
    }
    fn list<'a>(&'a self, i: &'a str) -> BoxFuture<'a, Result<Vec<Found>, Fault>> {
        Box::pin(async {
            match self.cloud.list(i).await {
                Err(_) if self.bad == Bad::ErrorIsEmptyList => Ok(vec![]),
                r => r,
            }
        })
    }
}

#[tokio::test(start_paused = true)]
async fn every_bad_engine_is_caught() {
    for (bad, number) in [
        (Bad::PlanWrites, 1),
        (Bad::NextIsNoFunction, 1),
        (Bad::NeverQuiet, 2),
        (Bad::NewTokenEachTime, 3),
        (Bad::PlanIsWrong, 4),
        (Bad::PlanIsSilent, 4),
        (Bad::HidesLoss, 5),
        (Bad::HidesDelete, 5),
        (Bad::ErrorIsAbsence, 6),
        (Bad::ErrorIsEmptyList, 6),
        (Bad::ErrorIsDone, 6),
        (Bad::WritesOnAdoption, 7),
        (Bad::SlowNext, 8),
    ] {
        let cloud = Cloud::new(1, Faults::NONE);
        let engine = Broken { cloud: cloud.clone(), bad, count: AtomicU64::new(0) };
        let found = check(&engine, &Simulated(cloud), &case("Database")).await.unwrap();
        println!("{bad:?}: {}", found.first().map_or("nothing".into(), |f| f.to_string()));
        assert!(found.iter().any(|f| f.check == number), "{bad:?}: {found:?}");
    }
}

/// The program and the socket: a cloud that writes its state to files, looked at by shell commands.
#[tokio::test(flavor = "multi_thread")]
async fn over_a_socket_with_case_files() {
    let dir = std::env::temp_dir().join(format!("kerm-conform-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("cases")).unwrap();
    let socket = dir.join("e.sock");
    let _ = std::fs::remove_file(&socket);
    let cloud = Cloud::new(1, Faults::NONE);
    let l = tokio::net::UnixListener::bind(&socket).unwrap();
    let (c, d) = (cloud.clone(), dir.clone());
    tokio::spawn(wire::serve(l, move |_, r: Request, _| {
        let (c, d) = (c.clone(), d.clone());
        async move {
            let broken = Faults { denied: 1.0, cannot_tell: 1.0, ..Faults::NONE };
            c.set_faults(if d.join("broken").exists() { broken } else { Faults::NONE });
            // `next` is timed, and changes nothing. After a large build Linux makes everybody who writes wait.
            let next = matches!(r, Request::Next(_));
            let out = answer(&c, r).await;
            if next {
                return out;
            }
            let line = |t: &kermanich_sim::Thing| format!("{} {}\n", t.cause.as_ref().unwrap(), t.handle);
            std::fs::write(d.join("things"), c.things().iter().map(line).collect::<String>()).unwrap();
            let gone = c.log().into_iter().filter(|e| e.effect == Effect::Delete && e.changed);
            let gone: String = gone.map(|e| format!("data {}\n", e.handle.unwrap())).collect();
            std::fs::write(d.join("gone"), gone).unwrap();
            out
        }
    }));
    let at = dir.display();
    let text = format!(
        "kind: Shelf\nname: b\nspec: {{}}\nworld:\n  snapshot: cat {at}/things || true\n  \
         count: grep -c $OBJECT {at}/things || true\n  destroyed: cat {at}/gone || true\n  \
         break: touch {at}/broken\n  heal: rm -f {at}/broken\n  settleSeconds: 0\n"
    );
    std::fs::write(dir.join("cases/bucket.yaml"), text).unwrap();
    for (case, world) in load(&dir.join("cases")).unwrap() {
        assert_eq!(check(&Remote(socket.clone()), &*world, &case).await.unwrap(), []);
    }
    let program = tokio::process::Command::new(env!("CARGO_BIN_EXE_kermanich-conform"))
        .arg(&socket)
        .arg("--cases")
        .arg(dir.join("cases"))
        .output();
    let out = program.await.unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("Shelf/b: all checks passed"));
    std::fs::remove_dir_all(dir).unwrap();
}
