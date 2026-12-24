//! How far a long work is, and whether it moves at all. A program that waits for a disk that does not answer, or that
//! the kernel holds back at its limit for memory, says nothing itself.
use kermanich_proto::backup::Moves;
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

/// So long nothing may move at all. Comparing one very large file says nothing meanwhile, but it uses the CPU.
const STILL: Duration = Duration::from_secs(30 * 60);
/// A program that only waits needs less in that time.
const WORKS: Duration = Duration::from_secs(2);
/// The same when it does nothing but wait for memory. Seen with restic whose own memory reached `MemoryHigh`: its
/// files stood still while the kernel searched for pages, and it would neither go on nor end.
const STARVED: Duration = Duration::from_secs(5 * 60);
/// How often a person can see how far it is.
const TELL: Duration = Duration::from_secs(60);

pub type Tell = Arc<dyn Fn(Moves) + Send + Sync>;
/// What to do while something runs.
#[derive(Clone)]
pub struct Watch {
    /// Hears once a minute how far it is.
    pub tell: Option<Tell>,
    /// After this time without anything the work ends as failed.
    pub still: Duration,
    pub every: Duration,
}
impl Default for Watch {
    fn default() -> Watch {
        Watch { tell: None, still: STILL, every: TELL }
    }
}

/// What the kernel knows about a unit of systemd.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Used {
    /// Its own work. What the kernel does for it goes on in a program that has come to a halt.
    cpu: Duration,
    /// So long all of it has waited for memory.
    held: Duration,
}
fn used(unit: &str) -> Used {
    let at = PathBuf::from(format!("/sys/fs/cgroup/system.slice/{unit}.service"));
    let read = |f: &str| fs::read_to_string(at.join(f)).unwrap_or_default();
    // Not `io.stat`: a program that has no memory left for its own code reads that from the disk again and again.
    parse(&read("cpu.stat"), &read("memory.pressure"))
}
/// A file that is missing counts as nothing used. Then the numbers of the work itself have to show that it moves.
fn parse(cpu: &str, pressure: &str) -> Used {
    let micros = |t: Option<&str>| Duration::from_micros(t.and_then(|t| t.trim().parse().ok()).unwrap_or(0));
    let full = pressure.lines().find(|l| l.starts_with("full "));
    Used {
        cpu: micros(cpu.lines().find_map(|l| l.strip_prefix("user_usec "))),
        held: micros(full.and_then(|l| l.split_once("total=")).map(|x| x.1)),
    }
}

/// It does not move any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Still {
    pub why: String,
    /// It only waits for memory.
    pub short: bool,
}
/// Watches one work from its beginning to its end.
pub struct Motion {
    watch: Watch,
    unit: Option<String>,
    /// As it was when something moved the last time, and when that was.
    last: (Moves, (u64, u64), Used),
    moved: Instant,
    told: (Instant, Duration),
    next: Instant,
}
impl Motion {
    pub fn new(watch: &Watch, unit: Option<&str>) -> Motion {
        let now = Instant::now();
        let (watch, unit) = (watch.clone(), unit.map(str::to_owned));
        // The first word comes soon, or a person takes it for one that does nothing.
        let next = now + watch.every / 6;
        Motion { watch, unit, last: Default::default(), moved: now, told: (now, Duration::ZERO), next }
    }
    /// `gate`: the bytes that came through it. `Err`: nothing has moved for too long.
    pub fn look(&mut self, moves: &Moves, gate: (u64, u64)) -> Result<(), Still> {
        let used = self.unit.as_deref().map(used).unwrap_or_default();
        self.at(Instant::now(), moves, gate, used)
    }
    fn at(&mut self, now: Instant, moves: &Moves, gate: (u64, u64), used: Used) -> Result<(), Still> {
        let (m, g, u) = &self.last;
        if m != moves || *g != gate || used.cpu.saturating_sub(u.cpu) >= WORKS {
            (self.last, self.moved) = ((moves.clone(), gate, used), now);
        }
        let since = now.duration_since(self.told.0);
        if now >= self.next {
            self.next = now + self.watch.every;
            let held = used.held.saturating_sub(self.told.1).as_secs_f64() / since.as_secs_f64();
            self.told = (now, used.held);
            if let Some(tell) = &self.watch.tell {
                tell(Moves { held: (held * 100.0).min(100.0) as u8, ..moves.clone() });
            }
        }
        let still = now.duration_since(self.moved);
        let waited = used.held.saturating_sub(self.last.2.held);
        let starved = still >= STARVED.min(self.watch.still) && waited > still / 2;
        if still < self.watch.still && !starved {
            return Ok(());
        }
        let minutes = still.as_secs() / 60;
        let far = if moves.of > 0 { format!(" It was at {moves}.") } else { String::new() };
        let why = if starved { "It only waits for memory" } else { "Its disk may not answer" };
        Err(Still { why: format!("nothing has moved for {minutes} minutes.{far} {why}"), short: starved })
    }
}

/// What restic says while it works: once every five seconds, see `RESTIC_PROGRESS_FPS`.
pub(crate) fn status(line: &str) -> Option<Moves> {
    if !line.starts_with('{') || !line.contains("\"status\"") {
        return None;
    }
    let v: Value = serde_json::from_str(line).ok()?;
    if v["message_type"] != "status" {
        return None;
    }
    let n = |keys: &[&str]| keys.iter().filter_map(|k| v[*k].as_u64()).sum::<u64>();
    Some(Moves {
        // A backup says `done`. A restore says `restored`, and `skipped` for what was there already.
        files: n(&["files_done", "files_restored", "files_skipped"]),
        of: n(&["total_files"]),
        bytes: n(&["bytes_done", "bytes_restored", "bytes_skipped"]),
        of_bytes: n(&["total_bytes"]),
        held: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const MINUTE: Duration = Duration::from_secs(60);
    #[test]
    fn what_restic_and_the_kernel_say() {
        let t = r#"{"message_type":"status","percent_done":0.4,"total_files":5,"files_done":2,"total_bytes":50,"bytes_done":20,"current_files":["/data/status"]}"#;
        let m = status(t).unwrap();
        assert_eq!((m.files, m.of, m.bytes, m.of_bytes), (2, 5, 20, 50));
        let t = r#"{"message_type":"status","total_files":5,"files_restored":2,"files_skipped":1,"total_bytes":50,"bytes_restored":20}"#;
        assert_eq!(status(t).map(|m| (m.files, m.bytes)), Some((3, 20)));
        assert_eq!(status(r#"{"message_type":"summary","item":"\"status\""}"#), None);
        let u = parse(
            "usage_usec 9500000\nuser_usec 2500000\nsystem_usec 7000000\n",
            "some avg10=0.00 avg60=0.00 avg300=0.00 total=9\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=1000000\n",
        );
        let is = Used { cpu: Duration::from_millis(2500), held: Duration::from_secs(1) };
        assert_eq!((u, parse("", "")), (is, Used::default()));
    }
    /// Each of the signs alone is enough, and without all of them it ends.
    #[test]
    fn it_ends_only_when_nothing_moves() {
        let after = |sign: &dyn Fn(u32) -> (Moves, (u64, u64), Used)| {
            let mut m = Motion::new(&Watch::default(), None);
            let begin = m.moved;
            (1..=100).find(|n| {
                let (moves, gate, used) = sign(*n);
                m.at(begin + MINUTE * *n, &moves, gate, used).is_err()
            })
        };
        let none = Used::default;
        assert_eq!(after(&|_| Default::default()), Some(30));
        assert_eq!(after(&|n| (Moves { files: n.into(), ..Moves::default() }, (0, 0), none())), None);
        assert_eq!(after(&|n| (Moves::default(), (0, n.into()), none())), None);
        assert_eq!(after(&|n| (Moves::default(), (0, 0), Used { cpu: MINUTE * n, ..none() })), None);
        // A program that only waits needs a little, too. One that waits for memory will not go on by itself.
        let waits = |held: u32| {
            let used = move |n| Used { cpu: Duration::from_millis(10) * n, held: MINUTE * n * held / 100 };
            after(&move |n| (Moves::default(), (0, 0), used(n)))
        };
        assert_eq!((waits(0), waits(40), waits(65)), (Some(30), Some(30), Some(5)));
        // Held back, and it moves all the same.
        let slow = |n: u32| {
            (Moves { files: n.into(), ..Moves::default() }, (0, 0), Used { held: MINUTE * n, ..none() })
        };
        assert_eq!(after(&slow), None);
    }
    #[test]
    fn once_a_minute_somebody_hears_how_far_it_is() {
        let heard = Arc::new(Mutex::new(vec![]));
        let h = heard.clone();
        let tell: Tell = Arc::new(move |m| h.lock().unwrap().push(m));
        let mut m = Motion::new(&Watch { tell: Some(tell), ..Watch::default() }, None);
        let begin = m.told.0;
        for s in 1..=150 {
            let used = Used { held: Duration::from_millis(600) * s, ..Used::default() };
            m.at(
                begin + Duration::from_secs(s.into()),
                &Moves { files: s.into(), ..Moves::default() },
                (0, 0),
                used,
            )
            .unwrap();
        }
        let l = heard.lock().unwrap();
        assert_eq!(l.iter().map(|m| (m.files, m.held)).collect::<Vec<_>>(), [(10, 60), (70, 60), (130, 60)]);
    }
}
