//! The requests that restic 0.20.0 makes, in their order, against a place in memory.
use kermanich_gate::{Bytes, Gate, Place, Said, Trouble};
use kermanich_proto::backup::{File, Kind, Rights};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, atomic::*},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
};

#[derive(Clone, Default)]
struct Memory {
    files: Arc<Mutex<BTreeMap<File, Bytes>>>,
    /// It does not answer any more.
    hangs: Arc<AtomicBool>,
    away: Arc<AtomicBool>,
}
impl Memory {
    fn does<T: Send + 'static>(&self, f: impl FnOnce(&mut BTreeMap<File, Bytes>) -> T) -> Said<'_, T> {
        let r = f(&mut self.files.lock().unwrap());
        let (hangs, away) = (self.hangs.load(Ordering::Relaxed), self.away.load(Ordering::Relaxed));
        Box::pin(async move {
            if hangs {
                std::future::pending::<()>().await;
            }
            if away { Err(Trouble::Away("the line is cut".into())) } else { Ok(r) }
        })
    }
}
impl Place for Memory {
    fn list(&self, kind: Kind) -> Said<'_, Vec<(String, u64)>> {
        self.does(|m| {
            m.iter().filter(|f| f.0.kind == kind).map(|(f, b)| (f.name.clone(), b.len() as u64)).collect()
        })
    }
    fn size(&self, file: File) -> Said<'_, Option<u64>> {
        self.does(|m| m.get(&file).map(|b| b.len() as u64))
    }
    fn read(&self, file: File, from: u64, to: Option<u64>) -> Said<'_, Option<Bytes>> {
        self.does(|m| m.get(&file).map(|b| b.slice(from as usize..to.map_or(b.len(), |t| t as usize))))
    }
    fn write(&self, file: File, _: String, content: Bytes) -> Said<'_, ()> {
        self.does(|m| _ = m.insert(file, content))
    }
    fn remove(&self, file: File) -> Said<'_, ()> {
        self.does(|m| _ = m.remove(&file))
    }
}

struct Open {
    gate: Arc<Gate<Memory>>,
    socket: PathBuf,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Open {
    fn drop(&mut self) {
        self.task.abort();
        let _ = std::fs::remove_file(&self.socket);
    }
}
static NUMBER: AtomicU32 = AtomicU32::new(0);
fn open(place: &Memory, rights: Rights) -> Open {
    let n = NUMBER.fetch_add(1, Ordering::Relaxed);
    let socket = std::env::temp_dir().join(format!("kg-{}-{n}", std::process::id()));
    let _ = std::fs::remove_file(&socket);
    let l = UnixListener::bind(&socket).unwrap();
    let gate = Arc::new(Gate::new(place.clone(), rights).patience(Duration::from_millis(300)));
    let serving = gate.clone();
    Open { gate, socket, task: tokio::spawn(async move { drop(serving.serve(l).await) }) }
}
impl Open {
    async fn ask(&self, method: &str, path: &str, more: &str, body: &[u8]) -> (u16, String, Vec<u8>) {
        let mut s = UnixStream::connect(&self.socket).await.unwrap();
        let n = body.len();
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: {n}\r\n{more}\r\n"
        );
        s.write_all(head.as_bytes()).await.unwrap();
        // It may have refused already.
        let _ = s.write_all(body).await;
        let mut all = vec![];
        s.read_to_end(&mut all).await.unwrap();
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8(all[..end].to_vec()).unwrap().to_lowercase();
        (head[9..12].parse().unwrap(), head, all[end + 4..].to_vec())
    }
    async fn status(&self, method: &str, path: &str, body: &[u8]) -> u16 {
        self.ask(method, path, "", body).await.0
    }
}
fn name(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect()
}
fn at(folder: &str, b: &[u8]) -> String {
    format!("/{folder}/{}", name(b))
}

#[tokio::test]
async fn a_backup_from_the_beginning_to_the_clean_up() {
    let m = Memory::default();
    let g = open(&m, Rights::Begin);
    assert_eq!(g.status("HEAD", "/config", b"").await, 404);
    assert_eq!(g.status("POST", "/?create=true", b"").await, 200);
    assert_eq!(g.status("POST", &at("keys", b"key"), b"key").await, 200);
    assert_eq!(g.status("POST", "/config", b"config").await, 200);

    let g = open(&m, Rights::Backup);
    let (status, head, _) = g.ask("HEAD", "/config", "", b"").await;
    assert!(status == 200 && head.contains("content-length: 6"), "{head}");
    let (_, head, l) = g.ask("GET", "/keys/", "", b"").await;
    assert!(head.contains("application/vnd.x.restic.rest.v2"), "{head}");
    let l: serde_json::Value = serde_json::from_slice(&l).unwrap();
    assert_eq!(l, serde_json::json!([{"name": name(b"key"), "size": 3}]));
    assert_eq!(g.ask("GET", &at("keys", b"key"), "", b"").await.2, b"key");

    // The lock stays here.
    assert_eq!(g.status("POST", &at("locks", b"lock"), b"lock").await, 200);
    assert!(g.ask("GET", "/locks/", "", b"").await.2.len() > 60);
    assert_eq!(g.ask("GET", &at("locks", b"lock"), "", b"").await.2, b"lock");
    assert_eq!(m.files.lock().unwrap().len(), 2);

    for (folder, b) in
        [("data", b"files of today"), ("index", b"where they are"), ("snapshots", b"backup nr. one")]
    {
        assert_eq!(g.status("POST", &at(folder, b), b).await, 200, "{folder}");
    }
    // The answer was lost, and restic says it once more.
    assert_eq!(g.status("POST", &at("snapshots", b"backup nr. one"), b"backup nr. one").await, 200);
    let seen = g.gate.seen();
    assert_eq!((seen.snapshots, seen.trouble), (vec![name(b"backup nr. one")], None));
    assert_eq!(seen.sent, 4 * 14);
    assert_eq!(g.status("DELETE", &at("locks", b"lock"), b"").await, 200);
    assert_eq!(g.ask("GET", "/locks/", "", b"").await.2, b"[]");

    let g = open(&m, Rights::Read);
    let (status, _, b) = g.ask("GET", &at("data", b"files of today"), "Range: bytes=9-13\r\n", b"").await;
    assert_eq!((status, &b[..]), (206, &b"today"[..]));
    let (status, _, b) = g.ask("GET", &at("data", b"files of today"), "Range: bytes=9-\r\n", b"").await;
    assert_eq!((status, &b[..]), (206, &b"today"[..]));

    let g = open(&m, Rights::Tidy { snapshots: [name(b"backup nr. one")].into() });
    for (folder, b) in
        [("snapshots", b"backup nr. one"), ("index", b"where they are"), ("data", b"files of today")]
    {
        assert_eq!(g.status("DELETE", &at(folder, b), b"").await, 200, "{folder}");
    }
    assert_eq!(m.files.lock().unwrap().len(), 2, "key and config stay");
}

#[tokio::test]
async fn what_a_stolen_machine_tries() {
    let m = Memory::default();
    let old = File { kind: Kind::Snapshot, name: name(b"old") };
    m.files.lock().unwrap().extend([(old, "old".into()), (File::CONFIG, "config".into())]);
    let before = m.files.lock().unwrap().clone();
    let g = open(&m, Rights::Backup);
    for (method, path, body) in [
        ("DELETE", at("snapshots", b"old"), &b""[..]),
        ("DELETE", "/config".into(), b""),
        ("DELETE", "/".into(), b""),
        ("POST", at("snapshots", b"old"), b"other content"),
        ("POST", "/config".into(), b"other"),
        ("POST", at("keys", b"mine"), b"mine"),
        ("POST", at("locks", b"x"), b"no lock"),
        ("POST", "/data/../config".into(), b"x"),
        ("POST", "/data/x".into(), b"x"),
        ("GET", "/data/%2e%2e".into(), b""),
        ("GET", "/other/".into(), b""),
        ("PUT", at("data", b"x"), b"x"),
    ] {
        assert_eq!(g.status(method, &path, body).await, 403, "{method} {path}");
    }
    let locks = 0..40u8;
    let mut taken = 0;
    for n in locks {
        taken += u32::from(g.status("POST", &at("locks", &[n]), &[n]).await == 200);
    }
    assert_eq!(taken, 16);
    assert_eq!(*m.files.lock().unwrap(), before);
    assert!(g.gate.seen().trouble.is_some());

    let g = open(&m, Rights::Read);
    assert_eq!(g.status("POST", &at("data", b"new"), b"new").await, 403);
    let g = open(&m, Rights::Tidy { snapshots: [name(b"another")].into() });
    assert_eq!(g.status("DELETE", &at("snapshots", b"old"), b"").await, 403);
}

/// To restic 404 means "empty". A place that does not answer must not look like that.
#[tokio::test]
async fn a_place_that_is_away_is_not_empty() {
    let m = Memory::default();
    m.files.lock().unwrap().insert(File::CONFIG, "config".into());
    let g = open(&m, Rights::Backup);
    for trouble in [&m.away, &m.hangs] {
        trouble.store(true, Ordering::Relaxed);
        for path in ["/snapshots/", "/index/", "/keys/", &at("data", b"x"), "/config"] {
            assert_eq!(g.status("GET", path, b"").await, 503, "{path}");
        }
        assert_eq!(g.status("HEAD", "/config", b"").await, 503);
        assert_eq!(g.status("POST", &at("snapshots", b"new"), b"new").await, 503);
        let seen = g.gate.seen();
        assert!(seen.away.is_some() && seen.snapshots.is_empty() && seen.sent == 0, "{seen:?}");
        trouble.store(false, Ordering::Relaxed);
        assert_eq!(g.status("HEAD", "/config", b"").await, 200);
        assert_eq!(g.gate.seen().away, None);
    }
}
