//! An environment of its own for each test, from a pool of kermanich.
//!
//! ```no_run
//! # fn main() -> Result<(), kermanich_env::Error> {
//! let env = kermanich_env::take("shop")?;
//! env.patch("Service/payments", &[("env.MODE", "test".into())])?;
//! let web = env.address("Service/web")?; // 127.0.0.1:50123
//! // … the test. At the end of `env` everything goes back.
//! # Ok(()) }
//! ```
//!
//! The program `kermanich` has to be there, and signed in to an installation for tests. This library only talks to it:
//! `docs/reference/env-serve.md`. All calls block. In async code, put them into `spawn_blocking`.
use serde_json::{Map, json};
use std::{
    collections::HashMap,
    fmt,
    io::{BufRead, BufReader, Write},
    net::SocketAddr,
    process::{ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard,
        mpsc::{Sender, channel},
    },
    time::Duration,
};

pub use serde_json::Value;

const PROTOCOL: u64 = 1;

/// What went wrong, and what to do. `code` stays the same in all releases and languages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub code: String,
    pub text: String,
    pub fix: String,
}
impl Error {
    fn new(code: &str, text: impl Into<String>, fix: &str) -> Error {
        Error { code: code.into(), text: text.into(), fix: fix.into() }
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.text, self.code)?;
        if self.fix.is_empty() { Ok(()) } else { write!(f, "\n  next: {}", self.fix) }
    }
}
impl std::error::Error for Error {}
type Result<T> = std::result::Result<T, Error>;

/// The program that speaks to the installation. Its input is the claim: it ends with this process, whatever happens.
struct Program {
    to: Mutex<ChildStdin>,
    waiting: Arc<Mutex<Waiting>>,
}
#[derive(Default)]
struct Waiting {
    last: u64,
    all: HashMap<u64, Sender<Value>>,
    gone: bool,
}
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
static ONE: Mutex<Option<Arc<Program>>> = Mutex::new(None);

impl Program {
    /// One for all environments of this process.
    fn get() -> Result<Arc<Program>> {
        let mut one = lock(&ONE);
        if let Some(p) = one.as_ref().filter(|p| !lock(&p.waiting).gone) {
            return Ok(p.clone());
        }
        let p = Arc::new(Program::start()?);
        let hello = p.ask(json!({"call": "hello"}))?;
        if hello["protocol"] != PROTOCOL {
            let text = format!("kermanich {} speaks another version of this protocol", hello["version"]);
            return Err(Error::new("OtherVersion", text, "take a library and a program of the same release"));
        }
        *one = Some(p.clone());
        Ok(p)
    }
    fn start() -> Result<Program> {
        let name = std::env::var_os("KERMANICH_PROGRAM").unwrap_or_else(|| "kermanich".into());
        let mut c = Command::new(&name);
        c.args(["env", "serve"]).stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut c = c.spawn().map_err(|e| {
            let text = format!("{} does not start: {e}", name.display());
            Error::new("NoProgram", text, "install kermanich, or name it in KERMANICH_PROGRAM")
        })?;
        let (to, from) = (c.stdin.take().expect("a pipe"), c.stdout.take().expect("a pipe"));
        let waiting = Arc::new(Mutex::new(Waiting::default()));
        let w = waiting.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(from).lines().map_while(std::result::Result::ok) {
                let Ok(a) = serde_json::from_str::<Value>(&line) else { continue };
                let who = a["id"].as_u64().and_then(|id| lock(&w).all.remove(&id));
                if let Some(who) = who {
                    let _ = who.send(a);
                }
            }
            // Whoever waits hears it, because its end of the channel closes.
            let mut w = lock(&w);
            w.gone = true;
            w.all.clear();
            drop(w);
            let _ = c.wait();
        });
        Ok(Program { to: Mutex::new(to), waiting })
    }
    fn ask(&self, mut q: Value) -> Result<Value> {
        let gone = || Error::new("Gone", "`kermanich env serve` has ended", "see what it wrote above");
        let (to, answer) = channel();
        {
            let mut w = lock(&self.waiting);
            if w.gone {
                return Err(gone());
            }
            w.last += 1;
            q["id"] = w.last.into();
            let id = w.last;
            w.all.insert(id, to);
        }
        writeln!(lock(&self.to), "{q}").map_err(|_| gone())?;
        let mut a = answer.recv().map_err(|_| gone())?;
        let e = &a["error"];
        if e.is_object() {
            let t = |k: &str| e[k].as_str().unwrap_or_default().to_owned();
            return Err(Error { code: t("code"), text: t("text"), fix: t("fix") });
        }
        Ok(a["is"].take())
    }
}
fn seconds(d: Duration) -> String {
    if d.is_zero() { "0".into() } else { format!("{}s", d.as_secs().max(1)) }
}
fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_owned()
}

/// How to take one.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Of the pool. Not needed when its name is unique.
    pub namespace: Option<String>,
    /// How long to wait for a free one, for a patch to serve and for a reset. Default: 10 minutes.
    pub wait: Option<Duration>,
}
/// An environment that belongs to this test alone, until it is dropped.
pub struct Env {
    program: Arc<Program>,
    /// Its namespace, such as `/test/shop-1`. `kermanich logs Service/web --namespace <this>` works from outside.
    pub namespace: String,
    pub name: String,
    /// The commit from which its files come.
    pub commit: String,
    wait: Option<Duration>,
}
/// Takes an environment from this pool, and waits until one is free.
pub fn take(pool: &str) -> Result<Env> {
    take_with(pool, Options::default())
}
pub fn take_with(pool: &str, o: Options) -> Result<Env> {
    let program = Program::get()?;
    let mut q = json!({"call": "take", "pool": pool, "wait": o.wait.map(seconds)});
    if let Some(n) = &o.namespace {
        q["namespace"] = n.as_str().into();
    }
    let is = program.ask(q)?;
    let (namespace, name, commit) = (text(&is, "env"), text(&is, "name"), text(&is, "commit"));
    Ok(Env { program, namespace, name, commit, wait: o.wait })
}
impl Env {
    fn ask(&self, call: &str, more: Value) -> Result<Value> {
        let mut q = more;
        q["call"] = call.into();
        q["env"] = self.namespace.as_str().into();
        self.program.ask(q)
    }
    /// Lays other values over an object, and waits until it serves with them. A path is one of `kermanich patch`, such
    /// as `image` or `env.MODE`. `Value::Null` takes a field away.
    pub fn patch(&self, object: &str, set: &[(&str, Value)]) -> Result<()> {
        let set: Map<String, Value> = set.iter().map(|(p, v)| ((*p).to_owned(), v.clone())).collect();
        self.ask("patch", json!({"object": object, "set": set, "wait": self.wait.map(seconds)})).map(drop)
    }
    /// Where this test reaches a service or a database there.
    pub fn address(&self, object: &str) -> Result<SocketAddr> {
        self.address_of(object, None)
    }
    /// For an object with several ports.
    pub fn address_of(&self, object: &str, port: Option<u16>) -> Result<SocketAddr> {
        let is = self.ask("address", json!({"object": object, "port": port}))?;
        let at = format!("{}:{}", text(&is, "host"), is["port"]);
        at.parse().map_err(|_| Error::new("OtherVersion", format!("`{at}` is no address"), ""))
    }
    /// The value that the programs there get.
    pub fn secret(&self, object: &str, key: &str) -> Result<String> {
        Ok(text(&self.ask("secret", json!({"object": object, "key": key}))?, "value"))
    }
    /// The last lines of its programs, for the report of a test that failed.
    pub fn logs(&self, object: &str) -> Result<String> {
        Ok(text(&self.ask("logs", json!({"object": object}))?, "text"))
    }
    /// As it was when it was taken: disks, files and patches. Between two tests of one file.
    pub fn reset(&self) -> Result<()> {
        self.ask("reset", json!({"wait": self.wait.map(seconds)})).map(drop)
    }
    /// Gives it back and says if that failed. The end of `Env` does the same without a word.
    pub fn give(self) -> Result<()> {
        self.ask("give", json!({})).map(drop)
    }
}
impl Drop for Env {
    fn drop(&mut self) {
        // After `give` it is known to be gone, and once more does no harm.
        let _ = self.ask("give", json!({}));
    }
}
