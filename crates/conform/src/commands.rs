//! Case files for the program. The outside world is looked at with shell commands.
use crate::{Case, Destroyed, World, object};
use kermanich_model::{Object, State, Value};
use kermanich_proto::{BoxFuture, engine::Child};
use std::{path::Path, sync::Mutex, time::Duration};
use tokio::process::Command;

/// ```yaml
/// kind: Postgres
/// name: orders
/// spec: {}
/// change: {extensions: [pg_trgm]}
/// children: {Service: {address: 127.0.0.1}, Secret: {version: 1}}   # status by kind
/// world:                # each runs in `sh -c` with $OBJECT and $NAME
///   snapshot: …         # prints the state
///   count: …            # prints a number
///   destroyed: …        # prints one line each, `data <what>` or `other <what>`
///   break: …
///   heal: …
///   byHand: …           # prints a handle
///   settleSeconds: 2
///   pid: 1234
/// ```
struct Commands {
    world: Value,
    children: Value,
    made: Mutex<Vec<Object>>,
}

pub type Cases = Vec<(Case, Box<dyn World>)>;

/// Every case in a folder, in order of file names.
pub fn load(folder: &Path) -> Result<Cases, String> {
    let say = |e: &dyn std::fmt::Display| format!("{}: {e}", folder.display());
    let mut files = std::fs::read_dir(folder)
        .and_then(|d| d.map(|f| f.map(|f| f.path())).collect::<Result<Vec<_>, _>>())
        .map_err(|e| say(&e))?;
    files.retain(|f| f.extension().is_some_and(|e| e == "yaml"));
    files.sort();
    let mut out: Cases = vec![];
    for f in files {
        let name = f.display().to_string();
        let bytes = std::fs::read(&f).map_err(|e| format!("{name}: {e}"))?;
        for doc in kermanich_file::parse(&name, &bytes).map_err(|e| e.to_string())? {
            let v = doc.value;
            let text = |k: &str| {
                let t = v.get(k).and_then(Value::as_text).map(str::to_owned);
                t.ok_or_else(|| format!("{name}: `{k}` is missing"))
            };
            let part = |k: &str| v.get(k).cloned().unwrap_or(Value::map::<&str>([]));
            let case = Case {
                name: text("name")?,
                kind: text("kind")?,
                spec: part("spec"),
                change: v.get("change").cloned(),
            };
            for k in ["snapshot", "count", "destroyed", "break", "heal"] {
                text(&format!("world.{k}"))?;
            }
            let world = Commands { world: part("world"), children: part("children"), made: Mutex::default() };
            out.push((case, Box::new(world)));
        }
    }
    if out.is_empty() { Err(say(&"there are no cases")) } else { Ok(out) }
}

impl Commands {
    async fn run(&self, what: &str, o: Option<&Object>) -> String {
        let Some(c) = self.world.get(what).and_then(Value::as_text) else { return String::new() };
        let (id, name) = o.map_or(("", ""), |o| (o.id.as_str(), o.name.as_str()));
        let out = Command::new("sh").args(["-c", c]).env("OBJECT", id).env("NAME", name).output().await;
        match out {
            Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_owned(),
            // A check must never pass because the test's own command failed.
            Ok(o) => panic!("`{what}` failed: {}", String::from_utf8_lossy(&o.stderr)),
            Err(e) => panic!("`{what}` cannot start: {e}"),
        }
    }
}
impl World for Commands {
    fn snapshot(&self) -> BoxFuture<'_, String> {
        Box::pin(self.run("snapshot", None))
    }
    fn count<'a>(&'a self, o: &'a Object) -> BoxFuture<'a, usize> {
        Box::pin(async { self.run("count", Some(o)).await.parse().expect("`count` prints a number") })
    }
    fn destroyed(&self) -> BoxFuture<'_, Vec<Destroyed>> {
        Box::pin(async {
            let all = self.run("destroyed", None).await;
            let split = all.lines().filter_map(|l| l.split_once(' '));
            split.map(|(k, w)| Destroyed { what: w.into(), data: k == "data" }).collect()
        })
    }
    fn set_broken(&self, broken: bool) -> BoxFuture<'_, ()> {
        Box::pin(async move { drop(self.run(if broken { "break" } else { "heal" }, None).await) })
    }
    fn by_hand<'a>(&'a self, o: &'a Object) -> BoxFuture<'a, Option<String>> {
        Box::pin(async { Some(self.run("byHand", Some(o)).await).filter(|h| !h.is_empty()) })
    }
    fn children<'a>(&'a self, parent: &'a Object, list: &'a [Child]) -> BoxFuture<'a, Vec<Object>> {
        Box::pin(async {
            let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
            list.iter()
                .map(|c| {
                    if let Some(o) = made.iter().find(|o| (&o.kind, &o.name) == (&c.kind, &c.name)) {
                        return o.clone();
                    }
                    let mut o =
                        object(&c.kind, &c.name, &c.spec).unwrap_or_else(|e| panic!("bad child: {e}"));
                    o.owner = (!c.shared).then(|| parent.id.clone());
                    o.status = self.children.get(&c.kind).cloned().unwrap_or_default();
                    o.state = State::Wanted;
                    o.set_condition(ready());
                    made.push(o.clone());
                    o
                })
                .collect()
        })
    }
    fn settle(&self) -> Option<Duration> {
        self.world.get("settleSeconds").and_then(Value::as_int).map(|s| Duration::from_secs(s as u64))
    }
    fn memory(&self) -> BoxFuture<'_, Option<u64>> {
        Box::pin(async {
            let pid = self.world.get("pid").and_then(Value::as_int)?.to_string();
            let out = Command::new("ps").args(["-o", "rss=", "-p", &pid]).output().await.ok()?;
            String::from_utf8_lossy(&out.stdout).trim().parse::<u64>().ok().map(|k| k << 10)
        })
    }
}
fn ready() -> kermanich_model::Condition {
    kermanich_model::Condition {
        name: "Ready".into(),
        answer: kermanich_model::Answer::Yes,
        reason: "Ready".into(),
        text: String::new(),
        fix: String::new(),
        since: 0,
    }
}
