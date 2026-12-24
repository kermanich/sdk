//! Runs restic, as a program of its own and unmodified: `core/spec16-volume-backup.md`, section 6.
//!
//! In a unit of systemd it sees itself, one folder and the socket of the gate, and nothing else of the machine. The
//! password comes through a pipe, so it stands in no file, no argument and no environment.
use crate::{
    Gate, Place,
    motion::{Motion, Still, Watch, status},
};
use kermanich_proto::{
    backup::{Made, Moves, is_hash},
    secrets::Hidden,
};
use serde_json::Value;
use std::{
    fs, io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader},
    net::UnixListener,
    process::Command,
    sync::watch,
    time::timeout,
};

/// Where a release puts it.
pub const PROGRAM: &str = "/usr/local/lib/kermanich/restic/restic";
/// So long the place may say nothing. Then the work ends as failed.
const AWAY: Duration = Duration::from_secs(15 * 60);
/// systemd ends a unit within 90 s, by force if it has to.
const ENDING: Duration = Duration::from_secs(120);
/// What restic said last, for a person.
const LINES: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Work {
    /// Make the empty repository.
    Begin,
    /// Does the password open it? Changes nothing.
    Open,
    Backup {
        /// A folder that nobody writes to meanwhile.
        from: PathBuf,
        /// Read every file, and do not believe times and sizes.
        whole: bool,
        /// Its moment: `2026-12-22T14:20:00Z`. Empty: now.
        at: String,
    },
    /// Every file is read again and compared after it was written.
    Restore {
        snapshot: String,
        /// Empty.
        to: PathBuf,
    },
    /// Every file of a backup, one line each.
    List(String),
    /// What these backups are, as one line.
    About(Vec<String>),
    Forget(Vec<String>),
    /// Take away what no backup needs any more.
    Prune,
    /// The structure, and a part of the data by chance: `5%`, `500M`.
    Check {
        part: String,
    },
}
/// The folder has this name inside, always the same, so that restic finds the backup before.
const DATA: &str = "/data";

impl Work {
    fn folder(&self) -> Option<(&Path, &'static str)> {
        match self {
            Work::Backup { from, .. } => Some((from, "BindReadOnlyPaths")),
            Work::Restore { to, .. } => Some((to, "BindPaths")),
            _ => None,
        }
    }
    /// `data`: the folder, as restic sees it.
    fn words(&self, data: &str) -> Vec<String> {
        let w = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect();
        match self {
            // The format with compression. Said here, so that another restic does not begin another one.
            Work::Begin => w(&["init", "--repository-version", "2"]),
            Work::Open => w(&["cat", "config"]),
            Work::Backup { whole, at, .. } => {
                let mut l: Vec<String> = w(&["backup", "--host", "kermanich", "--one-file-system"]);
                l.extend(whole.then(|| "--force".to_owned()));
                // As restic reads it, in the zone of its environment.
                if let Some((day, time)) = at.strip_suffix('Z').and_then(|t| t.split_once('T')) {
                    l.extend(["--time".to_owned(), format!("{day} {time}")]);
                }
                l.push(data.into());
                l
            }
            Work::Restore { snapshot, .. } => {
                // Not `<snapshot>:/data`: that leaves out the owner and the mode of the folder itself.
                let above = Path::new(data).parent().unwrap_or(Path::new("/")).to_string_lossy();
                w(&["restore", snapshot, "--target", &above, "--sparse", "--verify"])
            }
            Work::List(snapshot) => w(&["ls", snapshot]),
            Work::About(l) => ["snapshots".to_owned()].into_iter().chain(l.iter().cloned()).collect(),
            Work::Forget(l) => ["forget".to_owned()].into_iter().chain(l.iter().cloned()).collect(),
            Work::Prune => w(&["prune"]),
            Work::Check { part } => w(&["check", &format!("--read-data-subset={part}")]),
        }
    }
    /// What it may do beyond an ordinary user. A backup reads every file, a restore gives them their owners.
    fn capabilities(&self) -> &'static str {
        match self {
            Work::Backup { .. } => "CAP_DAC_READ_SEARCH",
            Work::Restore { .. } => {
                "CAP_CHOWN CAP_DAC_OVERRIDE CAP_DAC_READ_SEARCH CAP_FOWNER CAP_FSETID CAP_SETFCAP"
            }
            _ => "",
        }
    }
}

/// Where the kernel begins to give up what it remembers of the files that were read. That counts as memory of restic,
/// and with several million files it fills the whole limit. At the hard limit the kernel may be in the middle of a file
/// system, where it can give up none of it, and ends the program: with 2.2 million files restic itself had 230 MB of
/// its 2 GiB when that happened.
pub fn below(memory: u64) -> u64 {
    memory - memory / 16
}

/// What holds restic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    /// Without `.service`. There is one at a time with this name.
    pub name: String,
    /// It ends when this one ends, because the gate is in there.
    pub with: String,
    pub memory: u64,
    pub limit: Duration,
}
#[derive(Clone)]
pub struct Restic {
    pub program: PathBuf,
    /// A folder that only root can open. The socket is made in it.
    pub run: PathBuf,
    /// `None`: it runs as it is, with the rights of whoever calls. Only for tests.
    pub unit: Option<Unit>,
    pub watch: Watch,
}
/// Why there is no result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    pub why: String,
    /// With more memory it may work. Only that it stood still for it is sure.
    pub short: bool,
    /// There is a repository, and it has another password.
    pub locked: bool,
}
impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}
fn failed(t: impl Into<String>) -> Failed {
    Failed { why: t.into(), short: false, locked: false }
}

type Each = Box<dyn FnMut(&str) + Send>;

impl Restic {
    /// The program and its arguments.
    fn command(&self, socket: &Path, work: &Work) -> Vec<String> {
        let words = |socket: &str, data: &str| {
            let to = format!("rest:http+unix://{socket}:/");
            let mut l = vec!["--json".to_owned(), "--repo".into(), to];
            l.extend(work.words(data));
            l
        };
        let folder = work.folder();
        let Some(u) = &self.unit else {
            let data = folder.map(|f| f.0.to_string_lossy().into_owned()).unwrap_or_default();
            let mut l = vec![self.program.to_string_lossy().into_owned()];
            l.extend(words(&socket.to_string_lossy(), &data));
            return l;
        };
        let mut l: Vec<String> =
            ["systemd-run", "--quiet", "--collect", "--wait", "--pipe", "--service-type=exec"]
                .map(str::to_owned)
                .into();
        l.push(format!("--unit={}", u.name));
        let mut set = |k: &str, v: &str| l.push(format!("--property={k}={v}"));
        set("Description", "restic, for a backup of a volume");
        // Without `After`: a unit of the type `oneshot` counts as starting until it ends, and we would wait for it
        // while it waits for us.
        set("BindsTo", &u.with);
        set("RuntimeMaxSec", &u.limit.as_secs().to_string());
        // The password must not get to a disk.
        set("MemoryMax", &u.memory.to_string());
        set("MemoryHigh", &below(u.memory).to_string());
        set("MemorySwapMax", "0");
        set("LimitCORE", "0");
        // If the memory of the machine ends, this goes first, and not a program.
        set("OOMScoreAdjust", "1000");
        // Programs come first.
        set("CPUWeight", "idle");
        set("Nice", "19");
        set("IOSchedulingClass", "idle");
        // An empty root, and a user that exists as long as the unit. Such a user may never set `setuid` and `setgid`,
        // and a restore has to: restic keeps quiet about it and ends with 0.
        match work {
            Work::Restore { .. } => {
                set("User", "nobody");
                set("RemoveIPC", "yes");
            }
            _ => set("DynamicUser", "yes"),
        }
        set("TemporaryFileSystem", "/:ro");
        // Under its own name, because `systemd-run` looks for it out here as well.
        set("BindReadOnlyPaths", &self.program.display().to_string());
        set("BindPaths", &format!("{}:/gate.sock", socket.display()));
        if let Some((folder, how)) = folder {
            set(how, &format!("{}:{DATA}", folder.display()));
        }
        // Its own, and gone with it. `/tmp` can lie in memory, `/var/tmp` does not.
        set("PrivateTmp", "yes");
        set("PrivateDevices", "yes");
        set("PrivateNetwork", "yes");
        set("RestrictAddressFamilies", "AF_UNIX");
        set("ProtectProc", "invisible");
        set("ProtectKernelTunables", "yes");
        set("ProtectControlGroups", "yes");
        set("ProtectClock", "yes");
        set("ProtectHostname", "yes");
        set("RestrictNamespaces", "yes");
        set("RestrictRealtime", "yes");
        set("LockPersonality", "yes");
        set("MemoryDenyWriteExecute", "yes");
        set("SystemCallArchitectures", "native");
        set("SystemCallFilter", "@system-service");
        set("NoNewPrivileges", "yes");
        // An empty list takes all away.
        set("CapabilityBoundingSet", work.capabilities());
        set("AmbientCapabilities", work.capabilities());
        l.push("--setenv=RESTIC_CACHE_DIR=/var/tmp/cache".into());
        l.push("--setenv=TZ=UTC".into());
        // Every five seconds how far it is, and not 60 times a second.
        l.push("--setenv=RESTIC_PROGRESS_FPS=0.2".into());
        l.push(self.program.display().to_string());
        l.extend(words("/gate.sock", DATA));
        l
    }
    /// Until restic has ended, or `stop` says so. Whoever drops this has to call `end`.
    ///
    /// Gives the last line of its output, which is JSON for most of what it does.
    pub async fn run<P: Place>(
        &self,
        gate: &Arc<Gate<P>>,
        password: &Hidden,
        work: &Work,
        stop: &mut watch::Receiver<bool>,
    ) -> Result<Value, Failed> {
        self.run_each(gate, password, work, stop, Box::new(|_| {})).await
    }
    /// `each` gets every line of the answer.
    async fn run_each<P: Place>(
        &self,
        gate: &Arc<Gate<P>>,
        password: &Hidden,
        work: &Work,
        stop: &mut watch::Receiver<bool>,
        each: Each,
    ) -> Result<Value, Failed> {
        self.end().await?;
        let socket = self.run.join("gate.sock");
        let l = self.listen(&socket).map_err(|e| failed(format!("{}: {e}", socket.display())))?;
        let open = tokio::spawn(gate.clone().serve(l));
        let r = self.wait(gate, password, work, &socket, stop, each).await;
        open.abort();
        let _ = fs::remove_file(&socket);
        r
    }
    fn listen(&self, socket: &Path) -> io::Result<UnixListener> {
        fs::create_dir_all(&self.run)?;
        fs::set_permissions(&self.run, fs::Permissions::from_mode(0o700))?;
        match fs::remove_file(socket) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let l = UnixListener::bind(socket)?;
        // Its user is not known before. The folder keeps everybody else away.
        fs::set_permissions(socket, fs::Permissions::from_mode(0o666))?;
        Ok(l)
    }
    /// Ends one that an agent before us has left, and one that has to stop now.
    pub async fn end(&self) -> Result<(), Failed> {
        let Some(u) = &self.unit else { return Ok(()) };
        let name = format!("{}.service", u.name);
        let ask = |word: &'static str| Command::new("systemctl").args([word, &name]).output();
        let o = timeout(ENDING, ask("stop")).await.map_err(|_| failed(format!("{name} does not end")))?;
        let o = o.map_err(|e| failed(format!("cannot run systemctl: {e}")))?;
        // 5: there is none with this name.
        if !matches!(o.status.code(), Some(0 | 5)) {
            return Err(failed(format!("{name}: {}", String::from_utf8_lossy(&o.stderr).trim())));
        }
        let _ = timeout(ENDING, ask("reset-failed")).await;
        Ok(())
    }
    async fn wait<P: Place>(
        &self,
        gate: &Arc<Gate<P>>,
        password: &Hidden,
        work: &Work,
        socket: &Path,
        stop: &mut watch::Receiver<bool>,
        mut each: Each,
    ) -> Result<Value, Failed> {
        let l = self.command(socket, work);
        let mut child = Command::new(&l[0])
            .args(&l[1..])
            .env("TZ", "UTC")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| failed(format!("cannot run {}: {e}", l[0])))?;
        let (mut to, out, err) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        if let Some(to) = to.as_mut() {
            // One that has ended already says itself why.
            let _ = to.write_all(password.reveal()).await;
            let _ = to.write_all(b"\n").await;
        }
        drop(to);
        let moves = Arc::new(Mutex::new(Moves::default()));
        let now = moves.clone();
        let each: Each = Box::new(move |l| match status(l) {
            Some(m) => *now.lock().unwrap() = m,
            None => each(l),
        });
        let mut motion = Motion::new(&self.watch, self.unit.as_ref().map(|u| u.name.as_str()));
        let lines =
            tokio::spawn(async move { tokio::join!(last(out, 1, each), last(err, LINES, Box::new(|_| {}))) });
        let mut look = tokio::time::interval(Duration::from_secs(1));
        let cut: Failed = loop {
            tokio::select! {
                s = child.wait() => {
                    let s = s.map_err(|e| failed(e.to_string()))?;
                    let (out, err) = lines.await.unwrap_or_default();
                    return ended(s, &out, &err, gate.seen().trouble);
                }
                () = told(stop) => break failed("it was told to stop"),
                _ = look.tick() => {
                    let seen = gate.seen();
                    if seen.away.is_some_and(|at| at.elapsed() >= AWAY) {
                        let why = seen.trouble.unwrap_or_default();
                        break failed(format!("the place did not answer for {} minutes: {why}", AWAY.as_secs() / 60));
                    }
                    let far = moves.lock().unwrap().clone();
                    if let Err(Still { why, short }) = motion.look(&far, (seen.sent, seen.read)) {
                        break Failed { why, short, locked: false };
                    }
                }
            }
        };
        let _ = child.start_kill();
        self.end().await?;
        Err(cut)
    }
}
async fn told(stop: &mut watch::Receiver<bool>) {
    // A sender that is gone has nothing more to say.
    if stop.wait_for(|s| *s).await.is_err() {
        std::future::pending().await
    }
}
/// The last lines that are not empty. All of it is read, or the program would wait for us.
async fn last<R: AsyncRead + Unpin>(from: Option<R>, n: usize, mut each: Each) -> Vec<String> {
    let mut l: Vec<String> = vec![];
    let Some(from) = from else { return l };
    let mut from = BufReader::new(from);
    let mut b = vec![];
    while matches!(from.read_until(b'\n', &mut b).await, Ok(1..)) {
        let t = String::from_utf8_lossy(&b).trim().to_owned();
        b.clear();
        if !t.is_empty() && !is_advice(&said(&t)) {
            each(&t);
            l.push(t);
            l.drain(..l.len().saturating_sub(n));
        }
    }
    l
}
/// What an error of restic says to a person: `{"message_type":"exit_error","message":…}` or a line of text.
fn said(l: &str) -> String {
    let v: Value = serde_json::from_str(l).unwrap_or_default();
    let of = |v: &Value| v.as_str().map(str::to_owned);
    let text = of(&v["message"]).or_else(|| of(&v["error"]["message"]));
    let item = v["item"].as_str().filter(|i| !i.is_empty()).map(|i| format!(" ({i})")).unwrap_or_default();
    let t = text.map_or_else(|| l.to_owned(), |t| t + &item);
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    t.trim_start_matches("Fatal: ").chars().take(400).collect()
}
/// restic ends with what a person could do with its own command. Here that would hide what is wrong, and nobody should
/// repair a place that kermanich writes to.
fn is_advice(said: &str) -> bool {
    ["restic repair ", "The repository contains damaged pack files.", "Damaged pack files can be caused by"]
        .iter()
        .any(|a| said.starts_with(a))
}
/// Only 0 is good. 3 means that some files could not be read, and then the backup lacks them.
fn ended(s: ExitStatus, out: &[String], err: &[String], trouble: Option<String>) -> Result<Value, Failed> {
    if s.success() {
        return Ok(out.last().and_then(|l| serde_json::from_str(l).ok()).unwrap_or_default());
    }
    let mut why: Vec<String> = err.iter().map(|l| said(l)).collect();
    why.dedup();
    why.extend(trouble.map(|t| format!("the last trouble with the place: {t}")));
    let first = match s.code() {
        Some(3) => "some files could not be read".into(),
        Some(10) => "there is no repository in the place".into(),
        Some(12) => "the password does not open the repository".into(),
        Some(n) => format!("restic ended with {n}"),
        None => format!("restic was ended ({s})"),
    };
    let mut short = false;
    if why.is_empty() && s.code() == Some(1) {
        // The kernel ends a program at once, and then systemd only knows a 1.
        short = true;
        why.push("it gave no reason, so it may have needed more memory than it has here".into());
    }
    why.insert(0, first);
    Err(Failed { why: why.join("; "), short, locked: s.code() == Some(12) })
}
/// The last line of a backup.
pub fn made(v: &Value, sent: u64, took: Duration) -> Result<Made, Failed> {
    let n = |k: &str| v[k].as_u64();
    let snapshot = v["snapshot_id"].as_str().filter(|s| is_hash(s));
    let (Some(snapshot), Some(files), Some(bytes)) =
        (snapshot, n("total_files_processed"), n("total_bytes_processed"))
    else {
        return Err(failed("restic does not say which backup it has made"));
    };
    let took_ms = took.as_millis().min(u64::MAX.into()) as u64;
    Ok(Made { snapshot: snapshot.into(), files, bytes, sent, took_ms })
}
/// Makes one, and does not believe restic alone: the gate must have seen the same backup go to the place.
pub async fn backup<P: Place>(
    r: &Restic,
    gate: &Arc<Gate<P>>,
    password: &Hidden,
    from: &Path,
    whole: bool,
    at: &str,
    stop: &mut watch::Receiver<bool>,
) -> Result<Made, Failed> {
    let begun = Instant::now();
    let v = r.run(gate, password, &Work::Backup { from: from.into(), whole, at: at.into() }, stop).await?;
    let seen = gate.seen();
    let m = made(&v, seen.sent, begun.elapsed())?;
    if !seen.snapshots.contains(&m.snapshot) {
        return Err(failed("restic names a backup that never went to the place"));
    }
    Ok(m)
}

/// Brings one back into an empty folder, and does not believe restic alone: it ends with 0 also when an owner or a mode
/// could not be set, without a word.
pub async fn restore<P: Place>(
    r: &Restic,
    gate: &Arc<Gate<P>>,
    password: &Hidden,
    snapshot: &str,
    to: &Path,
    stop: &mut watch::Receiver<bool>,
) -> Result<(), Failed> {
    let snapshot = snapshot.to_owned();
    r.run(gate, password, &Work::Restore { snapshot: snapshot.clone(), to: to.into() }, stop).await?;
    let found = Arc::new(Mutex::new(Compared::new(to)));
    let f = found.clone();
    let each = Box::new(move |l: &str| f.lock().unwrap().line(l));
    r.run_each(gate, password, &Work::List(snapshot), stop, each).await?;
    let c = found.lock().unwrap();
    match &c.first {
        _ if c.looked == 0 => Err(failed("restic names no file of this backup")),
        Some(first) => Err(failed(format!("{} files are not as they were. The first: {first}", c.wrong))),
        None => Ok(()),
    }
}
/// The list of a backup beside what is there. The content was compared by `--verify`. Attributes are not in the list.
struct Compared {
    to: PathBuf,
    /// The folder of the backup, as it was called there.
    top: String,
    looked: u64,
    wrong: u64,
    first: Option<String>,
}
impl Compared {
    fn new(to: &Path) -> Compared {
        Compared { to: to.into(), top: String::new(), looked: 0, wrong: 0, first: None }
    }
    fn line(&mut self, l: &str) {
        let v: Value = serde_json::from_str(l).unwrap_or_default();
        if v["message_type"] == "snapshot" {
            self.top = v["paths"][0].as_str().unwrap_or_default().into();
        }
        let Some(path) = v["path"].as_str().filter(|_| v["message_type"] == "node") else { return };
        // The folders above it are listed as well.
        let Some(below) = path.strip_prefix(&self.top).filter(|b| b.is_empty() || b.starts_with('/')) else {
            return;
        };
        // A name that is no UTF-8 comes with this sign in it, and cannot be found by it.
        if below.contains('\u{fffd}') {
            return;
        }
        self.looked += 1;
        if let Err(why) = is_as(&self.to.join(below.trim_start_matches('/')), &v) {
            self.wrong += 1;
            self.first.get_or_insert_with(|| format!("{below:?} {why}"));
        }
    }
}
/// Compares one file with its line.
fn is_as(at: &Path, v: &Value) -> Result<(), String> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let m = fs::symlink_metadata(at).map_err(|e| format!("cannot be read: {e}"))?;
    let t = m.file_type();
    let kind = match () {
        () if t.is_dir() => "dir",
        () if t.is_symlink() => "symlink",
        () if t.is_fifo() => "fifo",
        () if t.is_socket() => "socket",
        () if t.is_block_device() => "dev",
        () if t.is_char_device() => "chardev",
        () => "file",
    };
    let same = |what: &str, is: &dyn std::fmt::Display, was: &dyn std::fmt::Display| {
        let (is, was) = (is.to_string(), was.to_string());
        if is == was { Ok(()) } else { Err(format!("has {what} {is}, and it was {was}")) }
    };
    let was = |k: &str| v[k].as_u64().unwrap_or_default();
    same("the type", &kind, &v["type"].as_str().unwrap_or_default())?;
    same("the owner", &m.uid(), &was("uid"))?;
    same("the group", &m.gid(), &was("gid"))?;
    if !t.is_symlink() {
        // As Go counts them: `fs.ModeSetuid`, `ModeSetgid`, `ModeSticky`.
        let bit = |go: u32, unix: u32| if was("mode") >> go & 1 == 1 { unix } else { 0 };
        let mode = was("mode") as u32 & 0o777 | bit(23, 0o4000) | bit(22, 0o2000) | bit(20, 0o1000);
        same("the mode", &format!("{:o}", m.mode() & 0o7777), &format!("{mode:o}"))?;
    }
    if t.is_file() {
        same("the size", &m.len(), &was("size"))?;
    }
    match v["mtime"].as_str().map(moment) {
        Some(Some(t)) if t == (m.mtime(), m.mtime_nsec()) => Ok(()),
        _ => Err(format!("has another time than {}", v["mtime"])),
    }
}
/// Seconds since 1970 and nanoseconds, of `2026-12-21T04:00:00.123+01:00`.
fn moment(t: &str) -> Option<(i64, i64)> {
    let n = |from: usize, to: usize| t.get(from..to)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    // Years begin in March here, so that the day too many is at the end. Howard Hinnant, `days_from_civil`.
    let y = if m <= 2 { y - 1 } else { y };
    let (era, of_era) = (y.div_euclid(400), y.rem_euclid(400));
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    let rest = t.get(19..)?;
    let (part, zone) = rest.split_at(rest.find(['Z', '+', '-'])?);
    let nanos = part.strip_prefix('.').map_or(Some(0), |p| format!("{p:0<9}").parse().ok())?;
    let minutes = |z: &str| Some(z.get(1..3)?.parse::<i64>().ok()? * 60 + z.get(4..6)?.parse::<i64>().ok()?);
    let ahead = match zone.as_bytes()[0] {
        b'+' => minutes(zone)?,
        b'-' => -minutes(zone)?,
        _ => 0,
    };
    Some((days * 86_400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)? - ahead * 60, nanos))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn restic(unit: bool) -> Restic {
        let unit = unit.then(|| Unit {
            name: "kermanich-restic".into(),
            with: "kermanich-node.service".into(),
            memory: 1 << 30,
            limit: Duration::from_secs(3600),
        });
        Restic { program: PROGRAM.into(), run: "/run/x".into(), unit, watch: Watch::default() }
    }
    fn line(unit: bool, w: &Work) -> String {
        restic(unit).command(Path::new("/run/x/gate.sock"), w).join(" ")
    }
    #[test]
    fn a_backup_sees_one_folder_and_changes_nothing() {
        let w = Work::Backup { from: "/run/k/snap".into(), whole: false, at: String::new() };
        let t = line(true, &w);
        assert!(t.contains("=TemporaryFileSystem=/:ro ") && t.contains("=PrivateNetwork=yes "), "{t}");
        assert!(t.contains("=BindReadOnlyPaths=/run/k/snap:/data "), "{t}");
        assert!(t.contains("=CapabilityBoundingSet=CAP_DAC_READ_SEARCH "), "{t}");
        assert_eq!(t.matches("BindPaths=").count(), 1, "only the socket: {t}");
        assert!(t.contains("=MemoryMax=1073741824 ") && t.contains("=MemoryHigh=1006632960 "), "{t}");
        assert!(t.contains("=BindsTo=") && !t.contains("=After="), "it would wait for ever: {t}");
        assert!(
            t.ends_with(
                "/restic --json --repo rest:http+unix:///gate.sock:/ backup --host kermanich --one-file-system /data"
            ),
            "{t}"
        );
        let whole =
            line(true, &Work::Backup { from: "/x".into(), whole: true, at: "2026-12-22T14:20:00Z".into() });
        assert!(whole.ends_with("--one-file-system --force --time 2026-12-22 14:20:00 /data"), "{whole}");
        assert!(whole.contains("--setenv=TZ=UTC "), "{whole}");
    }
    #[test]
    fn work_on_the_repository_sees_no_folder_and_has_no_rights() {
        for w in [Work::Begin, Work::Prune, Work::Forget(vec!["a".into()]), Work::Check { part: "5%".into() }]
        {
            let t = line(true, &w);
            assert!(!t.contains(DATA) && t.contains("=CapabilityBoundingSet= "), "{t}");
        }
        let t = line(true, &Work::Restore { snapshot: "abc".into(), to: "/x/part".into() });
        assert!(
            t.contains("=BindPaths=/x/part:/data ")
                && t.ends_with("restore abc --target / --sparse --verify"),
            "{t}"
        );
    }
    #[test]
    fn only_a_restore_may_set_every_mode() {
        let t = line(true, &Work::Restore { snapshot: "abc".into(), to: "/x/part".into() });
        // `DynamicUser` brings `RestrictSUIDSGID` with it, and nothing takes it away again.
        assert!(!t.contains("DynamicUser") && t.contains("=User=nobody "), "{t}");
        assert!(line(true, &Work::List("abc".into())).contains("=DynamicUser=yes "));
    }
    #[test]
    fn times_of_restic() {
        for (t, is) in [
            ("1970-01-01T00:00:00Z", (0, 0)),
            ("1969-12-31T23:59:59.5Z", (-1, 500_000_000)),
            ("2000-02-29T12:00:00.000000001Z", (951_825_600, 1)),
            ("2026-12-21T04:00:00.123+01:00", (1_797_822_000, 123_000_000)),
            ("2026-12-20T21:30:00-05:30", (1_797_822_000, 0)),
        ] {
            assert_eq!(moment(t), Some(is), "{t}");
        }
        for bad in ["", "2026-12-21", "2026-12-21T04:00:00", "yesterday, at four o'clock"] {
            assert_eq!(moment(bad), None, "{bad}");
        }
    }
    /// The last words of restic 0.20.0 about a repository without one of its packs.
    #[tokio::test]
    async fn a_person_hears_what_is_wrong_and_not_the_advice() {
        let l = |t: &str| format!("{}\n", serde_json::json!({"message_type": "error", "message": t}));
        let all = l("pack 80aa: does not exist\n")
            + &l("\nThe repository contains damaged pack files. These damaged files must be removed.\n\n")
            + &l("restic repair packs 80aa\nrestic repair snapshots --forget\n\n")
            + &l("Damaged pack files can be caused by backend problems. Please open an issue!\n")
            + &l("Fatal: repository contains errors");
        let kept = last(Some(all.as_bytes()), LINES, Box::new(|_| {})).await;
        let heard: Vec<String> = kept.iter().map(|l| said(l)).collect();
        assert_eq!(heard, ["pack 80aa: does not exist", "repository contains errors"]);
    }
    #[test]
    fn what_a_person_hears() {
        use std::os::unix::process::ExitStatusExt;
        let end = |code: i32, err: &str| {
            let e: Vec<String> = err.lines().map(str::to_owned).collect();
            ended(ExitStatus::from_raw(code << 8), &[], &e, None).unwrap_err().why
        };
        let e = r#"{"message_type":"error","error":{"message":"permission denied"},"during":"archival","item":"/data/a"}"#;
        assert_eq!(end(3, e), "some files could not be read; permission denied (/data/a)");
        let e = r#"{"message_type":"exit_error","code":12,"message":"Fatal: wrong password"}"#;
        assert_eq!(end(12, e), "the password does not open the repository; wrong password");
        assert_eq!(end(1, "panic: x"), "restic ended with 1; panic: x");
        let quiet = ended(ExitStatus::from_raw(1 << 8), &[], &[], None).unwrap_err().why;
        assert!(quiet.contains("more memory"), "{quiet}");
    }
    #[test]
    fn a_backup_without_a_whole_name_is_none() {
        let v = serde_json::json!({"message_type": "summary", "snapshot_id": "a".repeat(64),
            "total_files_processed": 3, "total_bytes_processed": 9});
        let m = made(&v, 5, Duration::from_millis(7)).unwrap();
        assert_eq!((m.files, m.bytes, m.sent, m.took_ms), (3, 9, 5, 7));
        for (k, to) in [("snapshot_id", "abc".into()), ("total_files_processed", Value::Null)] {
            let mut v = v.clone();
            v[k] = to;
            assert!(made(&v, 5, Duration::ZERO).is_err(), "{k}");
        }
        assert!(made(&Value::Null, 0, Duration::ZERO).is_err());
    }
}
