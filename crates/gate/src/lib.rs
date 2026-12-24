//! The gate between restic and the place where its files lie: `core/spec16-volume-backup.md`, section 5.
//!
//! restic speaks HTTP over a socket in the file system, as with its own server (`doc/REST_backend.rst` of restic
//! 0.20.0). It gets no login, no address and no network. The gate passes on what `Rights` allow, and nothing else.
mod bucket;
pub mod motion;
pub mod restic;

pub use bucket::{Answer, Bucket, Sender};
use http_body_util::{BodyExt, Full, Limited};
pub use hyper::body::Bytes;
use hyper::{Method, Request, Response, body::Incoming, header, server::conn::http1, service::service_fn};
use hyper_util::rt::TokioIo;
use kermanich_proto::{
    BoxFuture,
    backup::{Ask, File, Kind, Rights},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    convert::Infallible,
    io,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{net::UnixListener, task::JoinSet, time::timeout};

/// restic makes files of 16 MiB, and at most 128 MiB if somebody tells it to.
const LARGEST: usize = 160 << 20;
/// A lock has a few hundred bytes, and one program has one or two.
const LARGEST_LOCK: usize = 64 << 10;
const LOCKS: usize = 16;
/// For one file, also over a slow line.
const ANSWER: Duration = Duration::from_secs(300);
const VERSION: &str = "application/vnd.x.restic.rest.v2";

/// Why there is no answer. "It is not there" is no trouble and has a way of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Trying again does not help.
    No(String),
    /// Nobody knows. restic tries again for some minutes.
    Away(String),
}
pub type Said<'a, T> = BoxFuture<'a, Result<T, Trouble>>;

/// Where the files lie.
pub trait Place: Send + Sync + 'static {
    /// All files of one kind with their sizes. A list that is not complete is an error.
    fn list(&self, kind: Kind) -> Said<'_, Vec<(String, u64)>>;
    /// `None`: the place says that there is no such file.
    fn size(&self, file: File) -> Said<'_, Option<u64>>;
    fn read(&self, file: File, from: u64, to: Option<u64>) -> Said<'_, Option<Bytes>>;
    /// Doing it twice is the same as once.
    fn write(&self, file: File, sha256: String, content: Bytes) -> Said<'_, ()>;
    fn remove(&self, file: File) -> Said<'_, ()>;
}

/// What came through, for the one who started restic: restic itself only hears "not now".
#[derive(Clone, Debug, Default)]
pub struct Seen {
    /// Bytes that the place has taken, and that it has given.
    pub sent: u64,
    pub read: u64,
    /// The last thing that went wrong.
    pub trouble: Option<String>,
    /// Since when the place has not answered. `None`: its last answer was one.
    pub away: Option<Instant>,
    /// Backups that were written.
    pub snapshots: Vec<String>,
}

pub struct Gate<P> {
    place: P,
    rights: Rights,
    /// They keep programs of one repository apart, and the core starts only one at a time. So they need not leave
    /// this machine, and none is left behind when it dies.
    locks: Mutex<BTreeMap<String, Bytes>>,
    seen: Mutex<Seen>,
    answer: Duration,
}
type Reply = Response<Full<Bytes>>;

fn reply(status: u16, body: impl Into<Bytes>) -> Reply {
    let mut r = Response::new(Full::new(body.into()));
    *r.status_mut() = hyper::StatusCode::from_u16(status).unwrap_or(hyper::StatusCode::SERVICE_UNAVAILABLE);
    r
}
fn sized(size: u64) -> Reply {
    let mut r = reply(200, "");
    r.headers_mut().insert(header::CONTENT_LENGTH, size.into());
    r
}
fn listed(files: &[(String, u64)]) -> Reply {
    let l: Vec<_> = files.iter().map(|(n, s)| serde_json::json!({"name": n, "size": s})).collect();
    let mut r = reply(200, serde_json::Value::from(l).to_string());
    r.headers_mut().insert(header::CONTENT_TYPE, header::HeaderValue::from_static(VERSION));
    r
}
/// `bytes=5-` or `bytes=5-9`, whose last byte counts. `None`: something else.
fn range(q: &Request<Incoming>) -> Option<(u64, Option<u64>)> {
    let Some(r) = q.headers().get(header::RANGE) else { return Some((0, None)) };
    let (from, to) = r.to_str().ok()?.strip_prefix("bytes=")?.split_once('-')?;
    let from = from.parse().ok()?;
    match to {
        "" => Some((from, None)),
        t => t.parse::<u64>().ok()?.checked_add(1).filter(|to| from < *to).map(|to| (from, Some(to))),
    }
}
fn hash(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect()
}

impl<P: Place> Gate<P> {
    pub fn new(place: P, rights: Rights) -> Gate<P> {
        Gate { place, rights, locks: Mutex::default(), seen: Mutex::default(), answer: ANSWER }
    }
    /// How long the place may take for one file.
    pub fn patience(mut self, d: Duration) -> Gate<P> {
        self.answer = d;
        self
    }
    pub fn seen(&self) -> Seen {
        self.seen.lock().unwrap().clone()
    }
    /// Until it is dropped, and then every connection ends with it.
    pub async fn serve(self: Arc<Self>, l: UnixListener) -> io::Result<Infallible> {
        let mut open = JoinSet::new();
        loop {
            let (s, _) = l.accept().await?;
            while open.try_join_next().is_some() {}
            let gate = self.clone();
            open.spawn(async move {
                let answer = service_fn(move |q| {
                    let gate = gate.clone();
                    async move { Ok::<_, Infallible>(gate.answer(q).await) }
                });
                let _ = http1::Builder::new().serve_connection(TokioIo::new(s), answer).await;
            });
        }
    }
    async fn answer(&self, mut q: Request<Incoming>) -> Reply {
        let what = format!("{} {}", q.method(), q.uri().path());
        let r = self.pass(&mut q).await;
        // With content that nobody has read the connection would end, and restic would not see the answer.
        let rest = async {
            let mut left = LARGEST;
            while let Some(Ok(f)) = q.body_mut().frame().await {
                let Some(l) = left.checked_sub(f.data_ref().map_or(0, Bytes::len)) else { break };
                left = l;
            }
        };
        let _ = timeout(self.answer, rest).await;
        match r {
            Ok(r) => r,
            Err(t) => {
                // Never 404: to restic that is an empty list, or a repository that does not exist yet.
                let (status, why) = match t {
                    Trouble::No(why) => (403, why),
                    Trouble::Away(why) => (503, why),
                };
                self.seen.lock().unwrap().trouble = Some(format!("{what}: {why}"));
                reply(status, why)
            }
        }
    }
    /// Asks the place, if that is allowed, and does not wait for ever.
    async fn ask<'a, T>(&self, ask: &Ask, work: impl FnOnce() -> Said<'a, T>) -> Result<T, Trouble> {
        if !self.rights.allows(ask) {
            return Err(Trouble::No("this is not allowed here".into()));
        }
        let late = || Trouble::Away(format!("no answer within {} s", self.answer.as_secs()));
        let r = timeout(self.answer, work()).await.unwrap_or_else(|_| Err(late()));
        let mut seen = self.seen.lock().unwrap();
        match &r {
            Err(Trouble::Away(_)) => _ = seen.away.get_or_insert_with(Instant::now),
            _ => seen.away = None,
        }
        r
    }
    async fn pass(&self, q: &mut Request<Incoming>) -> Result<Reply, Trouble> {
        let no = |why: &str| Err(Trouble::No(why.into()));
        let path = q.uri().path().to_owned();
        let method = q.method().clone();
        let words: Vec<&str> = path.split('/').filter(|w| !w.is_empty()).collect();
        let file = match words[..] {
            // Folders need not be made in a bucket.
            [] if method == Method::POST => return Ok(reply(200, "")),
            ["config"] => File::CONFIG,
            ["locks"] if method == Method::GET => {
                let l = self.locks.lock().unwrap();
                return Ok(listed(&l.iter().map(|(n, b)| (n.clone(), b.len() as u64)).collect::<Vec<_>>()));
            }
            ["locks", name] => return self.lock(&method, name.to_owned(), q).await,
            [folder] if method == Method::GET => {
                let Some(kind) = Kind::read(folder) else { return no("there is no such kind of file") };
                let l = self.ask(&Ask::List { kind, after: None }, || self.place.list(kind)).await?;
                return Ok(listed(&l));
            }
            [folder, name] => {
                let Some(kind) = Kind::read(folder) else { return no("there is no such kind of file") };
                File { kind, name: name.into() }
            }
            _ => return no("there is nothing here"),
        };
        match method {
            Method::HEAD => {
                let size = self.ask(&Ask::Size(file.clone()), || self.place.size(file)).await?;
                Ok(size.map_or_else(|| reply(404, ""), sized))
            }
            Method::GET => {
                let Some((from, to)) = range(q) else { return no("this range cannot be understood") };
                let ask = Ask::Read { file: file.clone(), from, to };
                let Some(b) = self.ask(&ask, || self.place.read(file, from, to)).await? else {
                    return Ok(reply(404, ""));
                };
                self.seen.lock().unwrap().read += b.len() as u64;
                Ok(reply(if q.headers().contains_key(header::RANGE) { 206 } else { 200 }, b))
            }
            Method::POST => {
                // Before the content is in memory.
                let sha256 = if file.kind == Kind::Config { "0".repeat(64) } else { file.name.clone() };
                if !self.rights.allows(&Ask::Write { file: file.clone(), sha256 }) {
                    return no("this is not allowed here");
                }
                let content = body(q, LARGEST).await?;
                let (sha256, size) = (hash(&content), content.len() as u64);
                let ask = Ask::Write { file: file.clone(), sha256: sha256.clone() };
                self.ask(&ask, || self.place.write(file.clone(), sha256, content)).await?;
                let mut seen = self.seen.lock().unwrap();
                seen.sent += size;
                // restic repeats a request whose answer was lost.
                if file.kind == Kind::Snapshot && !seen.snapshots.contains(&file.name) {
                    seen.snapshots.push(file.name);
                }
                Ok(reply(200, ""))
            }
            Method::DELETE => {
                self.ask(&Ask::Remove(file.clone()), || self.place.remove(file)).await?;
                Ok(reply(200, ""))
            }
            _ => no("there is no such request"),
        }
    }
    async fn lock(&self, method: &Method, name: String, q: &mut Request<Incoming>) -> Result<Reply, Trouble> {
        let content = if method == Method::POST { body(q, LARGEST_LOCK).await? } else { Bytes::new() };
        let mut l = self.locks.lock().unwrap();
        let gone = || reply(404, "");
        Ok(match *method {
            Method::POST if hash(&content) != name || l.len() >= LOCKS => {
                return Err(Trouble::No("this is no lock of restic".into()));
            }
            Method::POST => {
                l.insert(name, content);
                reply(200, "")
            }
            Method::DELETE => l.remove(&name).map_or_else(gone, |_| reply(200, "")),
            Method::HEAD => l.get(&name).map_or_else(gone, |b| sized(b.len() as u64)),
            Method::GET => l.get(&name).map_or_else(gone, |b| reply(200, b.clone())),
            _ => return Err(Trouble::No("there is no such request".into())),
        })
    }
}
async fn body(q: &mut Request<Incoming>, most: usize) -> Result<Bytes, Trouble> {
    let b = Limited::new(q.body_mut(), most).collect().await;
    b.map(|b| b.to_bytes()).map_err(|e| Trouble::No(format!("the content did not arrive: {e}")))
}
