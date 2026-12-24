mod driver;
use driver::*;
use kermanich_model::{Id, State, Value};
use kermanich_proto::engine::*;
use kermanich_sim::{Cloud, Damage, Fate, Faults};
use std::{collections::BTreeMap, time::Duration};
use tokio::{task::JoinSet, time::sleep};

const KINDS: [&str; 3] = ["Database", "Shelf", "Network"];
const CHANGES_UNTIL: u64 = 3_000_000;
const CALM_FROM: u64 = 4_000_000;
const END: u64 = 8_000_000;

fn small(v: &Value) -> Value {
    kermanich_types::get("Database").unwrap().without_defaults(v)
}

/// People change, replace, retire and recreate objects, and strangers delete things by hand.
async fn people(cloud: Cloud, store: Store, seed: u64, n: u64, made: std::rc::Rc<dyn Fn(Id)>) {
    let mut dice = fastrand::Rng::with_seed(seed ^ 0xbeef);
    let mut later: BTreeMap<u64, Id> = BTreeMap::new();
    for i in 0..n {
        let id = Id::from_parts(seed, i as u128);
        for _ in 0..3 {
            later.insert(dice.u64(0..CHANGES_UNTIL) * 1000 + i, id.clone());
        }
    }
    let mut next_id = n;
    for (at, id) in later {
        let now = cloud.now();
        sleep(Duration::from_millis((at / 1000).saturating_sub(now))).await;
        let what = dice.f64();
        let mut rows = store.lock().unwrap();
        let row = rows.get_mut(&id).unwrap();
        if row.object.state != State::Wanted || row.parked.is_some() {
            continue;
        }
        let handle = row.handle.clone();
        let mut spec = small(&row.object.spec).as_map().cloned().unwrap();
        match (row.object.kind.as_str(), what) {
            (_, x) if x < 0.1 => {
                handle.map(|h| cloud.stranger_deletes(&h));
                continue;
            }
            (_, x) if x < 0.4 => {
                cloud.order_delete(&id);
                cloud.permit_loss(&id);
                row.permit = true;
                row.object.state = State::Retiring;
                // The same name comes back at once, as another object.
                let (kind, name) = (row.object.kind.clone(), row.object.name.clone());
                drop(rows);
                let new = Id::from_parts(seed, next_id as u128);
                next_id += 1;
                add(&store, object(&kind, new.clone(), &name, Value::map::<&str>([])));
                made(new);
                continue;
            }
            ("Database", x) if x < 0.7 => {
                // A replacement needs a settled object, or the person cannot know what they permit.
                let Some(h) = handle.filter(|_| row.intent.is_none()) else { continue };
                cloud.order_delete_of(&h);
                cloud.permit_loss(&id);
                row.permit = true;
                spec.insert("engine".into(), Value::text(format!("e{at}")));
            }
            ("Database", _) => {
                let size = row.object.spec.get("size").and_then(Value::as_int).unwrap();
                spec.insert("size".into(), Value::Int(size + 1));
                spec.insert("password".into(), Value::text("not a real one"));
            }
            ("Shelf", x) => drop(spec.insert("public".into(), Value::Bool(x < 0.7))),
            (_, _) => drop(spec.insert("label".into(), Value::text(format!("l{at}")))),
        }
        let d = kermanich_types::get(&row.object.kind).unwrap();
        row.object.spec = d.check(&Value::Map(spec)).unwrap();
        row.object.spec_version += 1;
        row.done.clear();
    }
}

#[derive(Debug, Default, PartialEq)]
struct Sum {
    objects: usize,
    calls: usize,
    parked: usize,
    orphans: usize,
    duplicates: usize,
    unordered: usize,
    lost: usize,
    unsettled: usize,
    first: Option<(u64, Damage)>,
}
impl Sum {
    fn add(&mut self, seed: u64, damage: Vec<Damage>) {
        for d in damage {
            *match &d {
                Damage::Orphan { .. } => &mut self.orphans,
                Damage::Duplicate { .. } => &mut self.duplicates,
                Damage::DeleteWithoutOrder { .. } => &mut self.unordered,
                Damage::DataLost { .. } => &mut self.lost,
                Damage::Unsettled { .. } => &mut self.unsettled,
            } += 1;
            self.first.get_or_insert((seed, d));
        }
    }
    fn damage(&self) -> usize {
        self.orphans + self.duplicates + self.unordered + self.lost + self.unsettled
    }
    fn join(&mut self, o: Sum) {
        self.objects += o.objects;
        self.calls += o.calls;
        self.parked += o.parked;
        self.orphans += o.orphans;
        self.duplicates += o.duplicates;
        self.unordered += o.unordered;
        self.lost += o.lost;
        self.unsettled += o.unsettled;
        self.first = self.first.take().or(o.first);
    }
}

fn paused<F: Future>(f: F) -> F::Output {
    let rt = tokio::runtime::Builder::new_current_thread().enable_time().start_paused(true).build().unwrap();
    tokio::task::LocalSet::new().block_on(&rt, f)
}

fn world(rules: Rules, faults: Faults, seed: u64, n: u64) -> (Sum, Vec<kermanich_sim::Entry>) {
    paused(async move {
        let cloud = Cloud::new(seed, faults);
        let store = Store::default();
        let drive = {
            let (cloud, store) = (cloud.clone(), store.clone());
            move |id: Id| {
                // FNV: a weaker hash gave two objects the same dice, and so the same tokens.
                let hash = id
                    .as_str()
                    .bytes()
                    .fold(0xcbf2_9ce4_8422_2325, |h: u64, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
                let dice = fastrand::Rng::with_seed(seed ^ hash);
                let d = Driver { cloud: cloud.clone(), store: store.clone(), rules, id, dice };
                tokio::task::spawn_local(d.run(END));
            }
        };
        for i in 0..n {
            let id = Id::from_parts(seed, i as u128);
            let kind = KINDS[i as usize % 3];
            add(&store, object(kind, id.clone(), &format!("x{i}"), Value::map::<&str>([])));
            drive(id);
        }
        if rules.sweep {
            tokio::task::spawn_local(sweep(cloud.clone(), store.clone(), END));
        }
        tokio::task::spawn_local(people(cloud.clone(), store.clone(), seed, n, std::rc::Rc::new(drive)));
        sleep(Duration::from_millis(CALM_FROM)).await;
        cloud.set_faults(Faults { lag: true, ..Faults::NONE });
        sleep(Duration::from_millis(END - CALM_FROM + 700_000)).await;
        let rows = claims(&store);
        let mut sum = Sum {
            objects: rows.len(),
            calls: cloud.log().len(),
            parked: rows.iter().filter(|c| c.parked).count(),
            ..Sum::default()
        };
        sum.add(seed, cloud.judge(&rows));
        (sum, cloud.log())
    })
}
fn many(rules: Rules, faults: Faults, worlds: u64, n: u64) -> Sum {
    let threads = std::thread::available_parallelism().map_or(4, |x| x.get() as u64);
    let mut all = Sum::default();
    std::thread::scope(|s| {
        let work: Vec<_> = (0..threads)
            .map(|t| {
                s.spawn(move || {
                    let mut sum = Sum::default();
                    (t..worlds)
                        .step_by(threads as usize)
                        .for_each(|w| sum.join(world(rules, faults, w + 1, n).0));
                    sum
                })
            })
            .collect();
        work.into_iter().for_each(|h| all.join(h.join().unwrap()));
    });
    all
}

#[test]
fn a_hundred_thousand_objects_without_damage() {
    let s = many(ALL, Faults::HOSTILE, 500, 200);
    println!("{s:?}");
    assert!(s.objects >= 100_000);
    assert_eq!(s.damage(), 0, "{s:?}");
    assert!(s.parked < s.objects / 5, "parking must not hide everything: {s:?}");
}

#[test]
fn every_missing_protection_is_found() {
    type Found = fn(&Sum) -> bool;
    let cases: [(&str, Rules, Found); 7] = [
        ("intent", Rules { intent: false, ..ALL }, |s| s.duplicates > 0 && s.orphans > 0),
        ("settle time", Rules { settle: false, ..ALL }, |s| s.duplicates > 0),
        // The sweep repairs duplicates, so it has to be off to see them.
        ("token", Rules { same_token: false, sweep: false, ..ALL }, |s| s.duplicates > 0),
        ("unique name", Rules { same_token: false, ..ALL }, |s| s.unordered > 0),
        ("owner sweep", Rules { sweep: false, ..ALL }, |s| s.orphans > 0),
        ("confirm missing", Rules { confirm_missing: false, ..ALL }, |s| s.lost > 0),
        ("parking", Rules { park: false, ..ALL }, |s| s.duplicates > 0),
    ];
    // A cloud that breaks its own time limit now and then: only the sweep helps against that.
    let faults = Faults { very_late: 0.03, ..Faults::HOSTILE };
    let s = many(ALL, faults, 100, 200);
    assert_eq!(s.damage(), 0, "with every protection: {s:?}");
    for (name, rules, found) in cases {
        let s = many(rules, faults, 100, 200);
        println!("without {name}: {s:?}");
        assert!(found(&s), "nothing found without {name}: {s:?}");
    }
}

#[test]
fn one_seed_is_one_history() {
    assert_eq!(world(ALL, Faults::HOSTILE, 42, 60), world(ALL, Faults::HOSTILE, 42, 60));
    assert_ne!(world(ALL, Faults::HOSTILE, 42, 60).1, world(ALL, Faults::HOSTILE, 43, 60).1);
}

fn perform(o: &kermanich_model::Object, call: Call, token: &str) -> Perform {
    let subject = Subject {
        object: o.clone(),
        installation: "test".into(),
        namespace_path: "/".into(),
        handle: None,
        reading: None,
        children: vec![],
        used: BTreeMap::new(),
        done: vec![],
        answers: BTreeMap::new(),
        operation: None,
        now: 0,
        cloud: None,
        machine: None,
        copied_from: None,
    };
    Perform { subject, call, token: token.into(), fresh_name: token.into(), attempt: 1 }
}
fn first_call(c: &Cloud, o: &kermanich_model::Object) -> Call {
    match c.next(&perform(o, some_call(), "").subject).step {
        Step::Call(c) => c,
        x => panic!("{x:?}"),
    }
}
fn some_call() -> Call {
    Call {
        step: String::new(),
        effect: Effect::Run,
        again: Again::Never,
        target: None,
        loss: Default::default(),
        longest_seconds: 0,
        request: Value::Null,
    }
}

#[test]
fn forced_fates() {
    paused(async {
        let c = Cloud::new(1, Faults::NONE);
        let o = object("Database", Id::from_parts(1, 1), "d", Value::map::<&str>([]));
        let p = perform(&o, first_call(&c, &o), "t1");
        c.force([Fate::LostAnswer, Fate::Throttled, Fate::Denied]);
        assert!(matches!(c.perform(&p).await, Outcome::Unclear { .. }));
        assert_eq!(c.things().len(), 1);
        assert!(matches!(c.perform(&p).await, Outcome::Throttled { .. }));
        assert!(matches!(c.perform(&p).await, Outcome::Refused { permanent: false, .. }));
        // The same token gives the same database.
        let Outcome::Done { handle: Some(h), .. } = c.perform(&p).await else { panic!() };
        assert_eq!((c.things().len(), &c.things()[0].handle), (1, &h));

        // A dropped caller does not stop a call that was sent.
        let o = object("Shelf", Id::from_parts(1, 2), "b", Value::map::<&str>([]));
        let p = perform(&o, first_call(&c, &o), "name1");
        c.force([Fate::Late]);
        assert!(tokio::time::timeout(Duration::from_millis(1), c.perform(&p)).await.is_err());
        assert_eq!(c.things().len(), 1);
        sleep(Duration::from_secs(61)).await;
        assert_eq!(c.things().len(), 2);

        // Somebody else's bucket is never taken over.
        let o = object("Shelf", Id::from_parts(1, 3), "b", Value::map::<&str>([]));
        let p = perform(&o, first_call(&c, &o), "name1");
        assert!(matches!(c.perform(&p).await, Outcome::Refused { permanent: true, .. }));
    });
}

#[test]
fn new_things_show_up_late_and_errors_are_not_absence() {
    paused(async {
        let c = Cloud::new(3, Faults { lag: true, ..Faults::NONE });
        let mut set = JoinSet::new();
        for i in 0..50u32 {
            let (c, o) =
                (c.clone(), object("Shelf", Id::from_parts(1, i as u128), "b", Value::map::<&str>([])));
            set.spawn(async move {
                let mut p = perform(&o, first_call(&c, &o), &format!("n{i}"));
                let Outcome::Done { handle, .. } = c.perform(&p).await else { panic!() };
                p.subject.handle = handle;
                let early = c.read(&p.subject).await;
                sleep(Duration::from_secs(30)).await;
                assert!(matches!(c.read(&p.subject).await, Reading::Found { .. }));
                early == Reading::NotFound
            });
        }
        assert!(set.join_all().await.into_iter().filter(|x| *x).count() > 10);
        c.set_faults(Faults { cannot_tell: 1.0, ..Faults::NONE });
        let o = object("Shelf", Id::from_parts(1, 1), "b", Value::map::<&str>([]));
        let s = perform(&o, some_call(), "").subject;
        assert!(matches!(c.read(&s).await, Reading::CannotTell { .. }));
        assert!(c.list("test").await.is_err());
    });
}

/// A late call takes effect when it lands, and not when somebody looks for the first time after that.
#[test]
fn a_late_call_keeps_the_promised_time_though_nobody_looks() {
    paused(async {
        for seed in 0..200 {
            let c = Cloud::new(seed, Faults { lag: true, ..Faults::NONE });
            let o = object("Shelf", Id::from_parts(seed, 1), "a", Value::map::<&str>([]));
            let call = first_call(&c, &o);
            c.force([Fate::Late]);
            let promised = u64::from(kermanich_sim::LONGEST_CALL + kermanich_sim::LISTING_DELAY);
            let p = perform(&o, call, "t");
            // No look in between, not even at the clock of the cloud.
            tokio::join!(c.perform(&p), sleep(Duration::from_secs(promised)));
            assert_eq!(c.list("test").await.unwrap().len(), 1, "seed {seed}");
        }
    });
}
