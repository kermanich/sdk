//! Around restic: what it hears, what is believed of it, and when it is ended. A small program stands in for it here.
//! The last test is with the real one: `KERM_RESTIC=<program> cargo test -p kermanich-gate -- --ignored`. With its unit
//! around it, it runs in `core/e2e/volume-backup`.
mod common;

use common::Memory;
use kermanich_gate::{
    Gate,
    motion::Watch,
    restic::{self, Restic, Work},
};
use kermanich_proto::{
    backup::{File, Kind, Moves, Rights},
    secrets::Hidden,
};
use std::{
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};
use tokio::sync::watch;

/// The SHA-256 of `one`.
const ONE: &str = "7692c3ad3540bb803c020b3aee66cd8887123234ea0c6e7143c0add73ff431ed";
/// It reads the password as restic does, and sends a backup with the content `one`.
const SENDS: &str = r#"
read -r password
[ "$password" = marker ] || { echo '{"message_type":"exit_error","code":12,"message":"Fatal: wrong password"}' >&2; exit 12; }
case "$*" in *marker*) echo "the password is in the arguments" >&2; exit 1 ;; esac
socket=${3#rest:http+unix://}; socket=${socket%:/}
curl -q -sf --unix-socket "$socket" -d one "http://x/snapshots/$NAME" || exit 1
echo '{"message_type":"status","percent_done":1}'
echo "{\"message_type\":\"summary\",\"snapshot_id\":\"$NAME\",\"total_files_processed\":2,\"total_bytes_processed\":3}"
"#;

struct Fake {
    dir: PathBuf,
    restic: Restic,
    place: Memory,
    gate: Arc<Gate<Memory>>,
}
impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
fn fake(name: &str, program: &str) -> Fake {
    // Short, because the name of a socket has at most 104 bytes on a Mac.
    let dir = std::env::temp_dir().join(format!("kr-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("restic");
    // Another process writes it. A test beside this one that starts a program would hold our open file for a moment,
    // and Linux runs no file that somebody writes to.
    let made = std::process::Command::new("sh")
        .args(["-c", "printf %s \"$1\" > \"$0\" && chmod 755 \"$0\""])
        .args([file.as_os_str(), format!("#!/bin/sh\nNAME={ONE}\n{program}").as_ref()])
        .status();
    assert!(made.unwrap().success());
    let place = Memory::default();
    let gate = Arc::new(Gate::new(place.clone(), Rights::Backup).patience(Duration::from_millis(300)));
    let restic = Restic { program: file, run: dir.join("run"), unit: None, watch: Watch::default() };
    Fake { dir, restic, place, gate }
}
impl Fake {
    async fn backup(&self, password: &str) -> Result<kermanich_proto::backup::Made, String> {
        let (_keep, mut stop) = watch::channel(false);
        let password = Hidden::new(password.into());
        let r = restic::backup(&self.restic, &self.gate, &password, &self.dir, false, "", &mut stop).await;
        r.map_err(|e| e.why)
    }
}

#[tokio::test]
async fn a_backup_goes_through_the_gate() {
    let f = fake("good", SENDS);
    let m = f.backup("marker").await.unwrap();
    assert_eq!((m.snapshot.as_str(), m.files, m.bytes, m.sent), (ONE, 2, 3, 3));
    let file = File { kind: Kind::Snapshot, name: ONE.into() };
    assert_eq!(f.place.files.lock().unwrap().keys().collect::<Vec<_>>(), [&file]);
    assert!(!f.dir.join("run/gate.sock").exists());
    // Nobody but root gets to the socket, though its own mode lets everybody in.
    assert_eq!(std::fs::metadata(f.dir.join("run")).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(
        f.backup("other").await.unwrap_err(),
        "the password does not open the repository; wrong password"
    );
}
#[tokio::test]
async fn what_never_went_to_the_place_is_no_backup() {
    let f = fake("liar", &SENDS.replace("curl", "true curl"));
    let why = f.backup("marker").await.unwrap_err();
    assert_eq!(why, "restic names a backup that never went to the place");
}
#[tokio::test]
async fn a_backup_with_files_that_could_not_be_read_is_not_good() {
    let f = fake("three", &format!("{SENDS}exit 3\n"));
    assert!(f.backup("marker").await.unwrap_err().starts_with("some files could not be read"));
}
#[tokio::test]
async fn the_trouble_with_the_place_is_named() {
    let f = fake("away", SENDS);
    f.place.away.store(true, Ordering::Relaxed);
    let why = f.backup("marker").await.unwrap_err();
    assert!(why.contains("the last trouble with the place") && why.contains("the line is cut"), "{why}");
}
#[tokio::test]
async fn it_ends_when_it_is_told_to() {
    let f = fake("stop", "exec sleep 60\n");
    let (tell, mut stop) = watch::channel(false);
    let at = Instant::now();
    let password = Hidden::new(b"marker".to_vec());
    let run = f.restic.run(&f.gate, &password, &Work::Prune, &mut stop);
    let later = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        tell.send(true).unwrap();
    };
    let (r, ()) = tokio::join!(run, later);
    assert_eq!(r.unwrap_err().why, "it was told to stop");
    assert!(at.elapsed() < Duration::from_secs(20));
}

/// A program that says how far it is, and then hangs.
#[tokio::test]
async fn one_that_hangs_ends_and_says_where_it_was() {
    let line =
        r#"{"message_type":"status","total_files":9,"files_done":4,"total_bytes":100,"bytes_done":20}"#;
    let mut f = fake("hangs", &format!("echo '{line}'\nexec sleep 60\n"));
    let heard = Arc::new(Mutex::new(vec![]));
    let h = heard.clone();
    f.restic.watch = Watch {
        tell: Some(Arc::new(move |m: Moves| h.lock().unwrap().push(m.files))),
        still: Duration::from_secs(3),
        every: Duration::from_secs(1),
    };
    let at = Instant::now();
    let why = f.backup("marker").await.unwrap_err();
    assert!(
        why.contains("nothing has moved") && why.contains("at 4 of 9 files and 20 % of the bytes"),
        "{why}"
    );
    assert!(at.elapsed() < Duration::from_secs(20) && heard.lock().unwrap().contains(&4));
}

/// restic says nothing when it could not set an owner or a mode.
#[tokio::test]
async fn what_came_back_is_compared_with_the_list() {
    use std::{fs::*, os::unix::fs::*, time::SystemTime};
    let f = fake(
        "back",
        "case \"$*\" in *' ls '*) cat \"${0%/*}/list\" ;; *' restore '*) echo '{}' ;; *) exit 9 ;; esac",
    );
    let to = f.dir.join("to");
    create_dir_all(to.join("a")).unwrap();
    write(to.join("a/file"), "four").unwrap();
    let time = SystemTime::UNIX_EPOCH + Duration::new(951_825_600, 1);
    File::options().write(true).open(to.join("a/file")).unwrap().set_modified(time).unwrap();
    // One that is `setgid`, for which Go has a bit of its own.
    set_permissions(to.join("a/file"), Permissions::from_mode(0o2640)).unwrap();
    let m = metadata(to.join("a/file")).unwrap();
    assert_eq!(m.mode() & 0o7777, 0o2640);
    let good = serde_json::json!({"message_type": "node", "path": "/data/a/file", "type": "file", "size": 4,
        "uid": m.uid(), "gid": m.gid(), "mode": (1 << 22) | 0o640, "mtime": "2000-02-29T13:00:00.000000001+01:00"});
    let does = async |lines: &[&serde_json::Value]| {
        let top = serde_json::json!({"message_type": "snapshot", "paths": ["/data"]});
        let l: Vec<String> = [&top].iter().chain(lines).map(|v| v.to_string() + "\n").collect();
        write(f.dir.join("list"), l.concat()).unwrap();
        let (_keep, mut stop) = watch::channel(false);
        let r = restic::restore(&f.restic, &f.gate, &Hidden::new("x".into()), ONE, &to, &mut stop).await;
        r.map_err(|e| e.why)
    };
    does(&[&good]).await.unwrap();
    assert!(does(&[]).await.unwrap_err().contains("names no file"));
    for (k, v, why) in [
        ("mode", 0o640.into(), "has the mode 2640, and it was 640"),
        ("uid", (m.uid() + 1).into(), "has the owner"),
        ("gid", (m.gid() + 1).into(), "has the group"),
        ("size", 5.into(), "has the size 4, and it was 5"),
        ("type", "dir".into(), "has the type file, and it was dir"),
        ("mtime", "2000-02-29T13:00:00Z".into(), "has another time"),
        ("path", "/data/a/lost".into(), "cannot be read"),
    ] {
        let mut bad: serde_json::Value = good.clone();
        bad[k] = v;
        let e = does(&[&good, &bad, &good]).await.unwrap_err();
        assert!(e.starts_with("1 files are not as they were") && e.contains(why), "{k}: {e}");
    }
}

/// Every kind of work, each with no more rights than it has in the product.
#[tokio::test]
#[ignore = "needs restic 0.20.0 in KERM_RESTIC"]
async fn the_real_one_does_all_its_work_through_the_gate() {
    let program = std::env::var("KERM_RESTIC").expect("KERM_RESTIC");
    let f = fake("real", "");
    let (data, back) = (f.dir.join("data"), f.dir.join("back"));
    std::fs::create_dir_all(data.join("a/b")).unwrap();
    std::fs::create_dir_all(&back).unwrap();
    let r = Restic { program: program.into(), run: f.dir.join("run"), unit: None, watch: Watch::default() };
    let password = Hidden::new("marker".into());
    let does = async |rights: Rights, password: &Hidden, w: Work| {
        let (_keep, mut stop) = watch::channel(false);
        let gate = Arc::new(Gate::new(f.place.clone(), rights));
        r.run(&gate, password, &w, &mut stop).await.map_err(|e| e.why)
    };
    let tidy = |l: &[&String]| Rights::Tidy { snapshots: l.iter().map(|s| (*s).clone()).collect() };
    let backup = async || {
        let (_keep, mut stop) = watch::channel(false);
        let gate = Arc::new(Gate::new(f.place.clone(), Rights::Backup));
        restic::backup(&r, &gate, &password, &data, false, "", &mut stop).await.unwrap().snapshot
    };
    let large: Vec<u8> =
        (0..5_000_000u32).flat_map(|n| n.wrapping_mul(2_654_435_761).to_le_bytes()).collect();
    std::fs::write(data.join("a/large"), &large).unwrap();

    does(Rights::Begin, &password, Work::Begin).await.unwrap();
    does(Rights::Read, &password, Work::Open).await.unwrap();
    let e = does(Rights::Read, &Hidden::new("another".into()), Work::Open).await.unwrap_err();
    assert!(e.contains("the password does not open the repository"), "{e}");
    let one = backup().await;
    std::fs::write(data.join("a/b/new"), "new").unwrap();
    std::fs::remove_file(data.join("a/large")).unwrap();
    let two = backup().await;

    // Reading is enough for a restore, and it is not enough for anything else.
    let there = back.join(data.strip_prefix("/").unwrap());
    // Without the unit restic writes below the whole name of the folder.
    std::os::unix::fs::symlink(&there, back.join("x")).unwrap();
    let (_keep, mut stop) = watch::channel(false);
    let gate = Arc::new(Gate::new(f.place.clone(), Rights::Read));
    restic::restore(&r, &gate, &password, &one, &back.join("x"), &mut stop).await.unwrap();
    assert!(std::fs::read(there.join("a/large")).unwrap() == large);
    let files = || f.place.files.lock().unwrap().len();
    let before = files();
    does(Rights::Read, &password, Work::Forget(vec![one.clone()])).await.unwrap_err();
    does(tidy(&[&two]), &password, Work::Forget(vec![one.clone()])).await.unwrap_err();
    assert_eq!(files(), before);

    does(tidy(&[&one]), &password, Work::Forget(vec![one.clone()])).await.unwrap();
    does(tidy(&[&one]), &password, Work::Prune).await.unwrap();
    assert!(files() < before);
    does(Rights::Read, &password, Work::Check { part: "100%".into() }).await.unwrap();
    // One file of the place is another one now.
    for (n, b) in f.place.files.lock().unwrap().iter_mut().filter(|x| x.0.kind == Kind::Data) {
        assert!(!n.name.is_empty());
        *b = vec![1; b.len()].into();
    }
    does(Rights::Read, &password, Work::Check { part: "100%".into() }).await.unwrap_err();
}
