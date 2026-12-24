//! Backups of volumes: what a program may do with the files of one repository of restic, request by request.
//! `core/spec16-volume-backup.md`, section 5.
//!
//! The gate on the machine looks at this, and so does whoever signs the request. The second one counts: it does not
//! believe the machine.
use crate::secrets::VersionRef;
use kermanich_model::Id;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// In `Hello::features` of an agent that makes backups of volumes, on a machine that has restic.
pub const BACKS_UP: &str = "volume-backups";

// ---- between the core and a machine ----

/// What a new disk begins with. No machine makes an empty one in its place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupSource {
    /// Whose backup it is. That volume can be gone.
    pub volume: Id,
    pub number: u32,
    pub snapshot: String,
    /// As in `BackupOrder::Make`.
    pub key: VersionRef,
    /// How many files it has: restic holds the list in memory. 0: nobody knows.
    #[serde(default)]
    pub files: u64,
}
impl BackupSource {
    /// Memory that a machine must have free to bring it back. restic holds a list of all files: 1.9 million of them took
    /// 1.65 GB. The files themselves take next to nothing.
    pub fn needs(&self) -> u64 {
        (64 << 20) + self.files.saturating_mul(1000)
    }
    /// Where the machine ends restic. The weekly test has the same limit, or it would not notice that this one is wrong.
    pub fn limit(&self) -> u64 {
        (2 << 30).max(self.needs().saturating_add(self.needs() / 4))
    }
}
/// How far a backup, a restore or a test of one is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moves {
    pub files: u64,
    /// While restic still counts, this grows. 0: it has not said anything yet.
    pub of: u64,
    pub bytes: u64,
    pub of_bytes: u64,
    /// So much of the last minute it did nothing but wait for memory, in percent.
    pub held: u8,
}
impl std::fmt::Display for Moves {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} of {} files", self.files, self.of)?;
        if let Some(part) = self.bytes.saturating_mul(100).checked_div(self.of_bytes) {
            write!(f, " and {part} % of the bytes")?;
        }
        if self.held >= 50 { f.write_str(", and it waits for memory most of the time") } else { Ok(()) }
    }
}
/// Only to agents with `BACKS_UP`. The same order can come again after a new connection. A run with a known ID is not
/// begun twice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackupOrder {
    Make {
        run: Id,
        volume: Id,
        /// Counts the histories of this volume. Each has a repository of its own.
        number: u32,
        /// Opens the repository. The machine gets it from the courier, asked for under the ID of this secret.
        key: VersionRef,
        /// Read every file, and do not believe times and sizes.
        whole: bool,
        /// Its moment, such as `2026-12-22T14:20:00Z`. People write it into `from`, so it has to be the same after a
        /// restore, when the core learns of this backup only from restic. Empty: by the clock of the machine.
        #[serde(default)]
        at: String,
        /// Then bring this backup back onto a disk that nobody needs, and compare. That is a run of its own, with this
        /// ID, so that a good backup is good whatever becomes of its test.
        #[serde(default)]
        test: Option<Id>,
    },
    /// The core waits for the end of this test. A machine that knows nothing of it says so.
    Test { run: Id },
    /// Nobody waits for this one any more.
    Stop { run: Id },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupSaid {
    pub run: Id,
    /// `Err`: it failed, and why.
    pub end: Result<Made, String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupTested {
    pub run: Id,
    pub took_ms: u64,
    pub end: TestEnd,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TestEnd {
    /// So many files came back, and are what they were.
    Same { files: u64 },
    /// They did not come back, or as something else.
    Failed(String),
    /// Nobody knows: there was no room, or something else came first.
    NotTried(String),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    /// The name that restic gave it: the SHA-256 of its file.
    pub snapshot: String,
    pub files: u64,
    pub bytes: u64,
    /// What had to be sent for it.
    pub sent: u64,
    pub took_ms: u64,
}

/// Backups of volumes that go from a namespace that is gone to the one that has its name now. Times in milliseconds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Adoption {
    pub namespace: String,
    pub old: Id,
    /// 0: made by a release that did not note it.
    pub made: u64,
    /// 0: the core has not noted it yet, or some of it still lies in the trash.
    pub deleted: u64,
    pub new: Id,
    pub new_made: u64,
    pub volumes: Vec<String>,
    /// Deleted ones, each with its ID and the moments that its backups reach.
    #[serde(default)]
    pub databases: Vec<String>,
    pub backups: u64,
    /// Of the newest backup of each volume together.
    pub bytes: u64,
    pub oldest: u64,
    pub newest: u64,
    /// Who may write a `Volume` there, and so read them. Empty: there are no roles yet, so everybody who reaches the
    /// core.
    pub readers: Vec<String>,
    /// Where the files of the new one come from. Whoever changes them can read the backups as well.
    pub files: String,
}

/// A password that a person takes with them. The member gets it from the courier like that of a chore.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandedKey {
    pub volume: Id,
    pub number: u32,
    pub key: VersionRef,
}

// ---- between the core and the member that leads ----

/// One piece of work for the member that leads. It has the login of the place, and nobody else does it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chore {
    pub volume: Id,
    pub number: u32,
    pub key: VersionRef,
    /// The machine under whose ID the courier gives out the key.
    pub node: Id,
    pub what: ChoreKind,
    /// Say what these are as well, which the core does not know: it was restored from a time before them. No new word in
    /// `ChoreKind`: an older core could not read its store any more after the way back.
    #[serde(default)]
    pub read: BTreeSet<String>,
    /// Its own name, for the answer.
    #[serde(default)]
    pub id: Option<Id>,
    /// The place has a backup of the control plane from this moment or from before, in milliseconds. Otherwise it is another
    /// server with the same address, and nothing that it lacks means anything. 0: nobody knows of one.
    #[serde(default)]
    pub since: u64,
    /// Where it lies. Empty: where new backups go.
    #[serde(default)]
    pub place: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChoreKind {
    /// Make the empty repository.
    Begin,
    /// Say which backups are there.
    Look,
    /// Take away these, and then what nothing needs any more.
    Tidy { snapshots: BTreeSet<String> },
    /// Look whether everything is there that the backups need, and read some of it: a share like `5%`, or a size like
    /// `5G`. After a good one a note goes to a server for backups that wants it, with the oldest of these that is there.
    Check {
        part: String,
        /// The backups that the core knows, and of when they are.
        #[serde(default)]
        known: BTreeMap<String, u64>,
    },
    /// The last backup is gone and none will come: take away what is left of the repository, and say so to a server
    /// that hides old versions. If there is a backup after all, everything stays.
    End,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChoreDone {
    pub volume: Id,
    pub number: u32,
    /// After each of them the whole list of the backups that are there. `Err`: it failed, or the list could not be
    /// read to its end, and why.
    pub there: Result<BTreeSet<String>, String>,
    /// Of the chore. An answer that comes late must not end the work of somebody else.
    #[serde(default)]
    pub id: Option<Id>,
    /// After `Begin`: there is a repository under this number, and its password is another one. So nobody of us made it
    /// with what the core knows now: the installation was restored twice from the same moment.
    #[serde(default)]
    pub taken: bool,
    /// Those of `read` that the password opens.
    #[serde(default)]
    pub found: Vec<Found>,
}
/// A backup, as restic describes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub id: String,
    /// By the clock of the machine that made it, in milliseconds.
    pub at: u64,
    pub files: u64,
    pub bytes: u64,
}

// ---- files of a repository ----

/// The kinds of files in a repository. Locks are not among them: they stay in the gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Kind {
    Config,
    Key,
    Data,
    Index,
    Snapshot,
}
impl Kind {
    /// The folder in the repository, and the word in the requests of restic.
    pub fn folder(self) -> &'static str {
        match self {
            Kind::Config => "config",
            Kind::Key => "keys",
            Kind::Data => "data",
            Kind::Index => "index",
            Kind::Snapshot => "snapshots",
        }
    }
    /// Only of kinds that have a folder.
    pub fn read(folder: &str) -> Option<Kind> {
        [Kind::Key, Kind::Data, Kind::Index, Kind::Snapshot].into_iter().find(|k| k.folder() == folder)
    }
}
/// The SHA-256 of something, as restic writes it.
pub fn is_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct File {
    pub kind: Kind,
    /// The SHA-256 of the content. Empty for `Config`.
    pub name: String,
}
impl File {
    pub const CONFIG: File = File { kind: Kind::Config, name: String::new() };
    /// It can come from a machine that says anything, so it is looked at before it becomes a part of an address.
    pub fn is_sound(&self) -> bool {
        if self.kind == Kind::Config { self.name.is_empty() } else { is_hash(&self.name) }
    }
    /// Where the ordinary restic looks for it in a bucket: `internal/backend/layout/layout_default.go`.
    pub fn path(&self) -> String {
        let (folder, name) = (self.kind.folder(), &self.name);
        match self.kind {
            Kind::Config => folder.into(),
            Kind::Data => format!("{folder}/{}/{name}", name.get(..2).unwrap_or_default()),
            _ => format!("{folder}/{name}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    /// The files of one kind whose names come after this one, in their order. Not all of them at once.
    List {
        kind: Kind,
        after: Option<String>,
    },
    Size(File),
    /// From one place up to another, without that one. `None`: to the end.
    Read {
        file: File,
        from: u64,
        to: Option<u64>,
    },
    Write {
        file: File,
        /// Of the content. The bucket takes nothing else.
        sha256: String,
    },
    Remove(File),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rights {
    /// Makes an empty repository. For the member that leads.
    Begin,
    /// Adds a backup.
    Backup,
    Read,
    /// Takes away these backups, and then what nothing needs any more. Never for a machine.
    Tidy {
        snapshots: BTreeSet<String>,
    },
}
impl Rights {
    pub fn allows(&self, ask: &Ask) -> bool {
        use Kind::*;
        match ask {
            Ask::List { kind, after } => *kind != Config && after.as_deref().is_none_or(is_hash),
            Ask::Size(f) => f.is_sound(),
            Ask::Read { file, from, to } => file.is_sound() && to.is_none_or(|to| *from < to),
            Ask::Write { file, sha256 } => {
                // So nothing that exists can be replaced by something else.
                let same = file.kind == Config || file.name == *sha256;
                let may = match self {
                    Rights::Begin => matches!(file.kind, Config | Key),
                    Rights::Backup => matches!(file.kind, Data | Index | Snapshot),
                    Rights::Tidy { .. } => matches!(file.kind, Data | Index),
                    Rights::Read => false,
                };
                may && same && file.is_sound() && is_hash(sha256)
            }
            Ask::Remove(f) => match self {
                Rights::Tidy { snapshots } => match f.kind {
                    Data | Index => f.is_sound(),
                    Snapshot => f.is_sound() && snapshots.contains(&f.name),
                    Config | Key => false,
                },
                _ => false,
            },
        }
    }
}

/// One request, ready to be sent. Whoever has it can do this one thing until it runs out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    pub method: String,
    /// With a port, if it is not the usual one.
    pub host: String,
    pub tls: bool,
    /// Path and query.
    pub target: String,
    /// All of them have to be sent as they are.
    pub headers: Vec<(String, String)>,
    /// The only authority for the certificate of that host, in PEM. `None`: those that the machine trusts.
    #[serde(default)]
    pub ca: Option<String>,
}
impl fmt::Debug for Signed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}{} (signed)", self.method, self.host, self.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(kind: Kind, c: char) -> File {
        File { kind, name: c.to_string().repeat(64) }
    }
    fn write(f: File) -> Ask {
        Ask::Write { sha256: if f.name.is_empty() { "a".repeat(64) } else { f.name.clone() }, file: f }
    }
    #[test]
    fn where_restic_looks() {
        assert_eq!(File::CONFIG.path(), "config");
        assert_eq!(file(Kind::Data, 'c').path(), format!("data/cc/{}", "c".repeat(64)));
        assert_eq!(file(Kind::Snapshot, 'c').path(), format!("snapshots/{}", "c".repeat(64)));
    }
    #[test]
    fn who_may_what() {
        use Kind::*;
        let named = Rights::Tidy { snapshots: ["b".repeat(64)].into() };
        let all = [Rights::Begin, Rights::Backup, Rights::Read, named];
        let table = |f: &dyn Fn(File) -> Ask, kind| all.each_ref().map(|r| r.allows(&f(file(kind, 'b'))));
        assert_eq!(table(&write, Key), [true, false, false, false]);
        assert_eq!(table(&write, Data), [false, true, false, true]);
        assert_eq!(table(&write, Index), [false, true, false, true]);
        assert_eq!(table(&write, Snapshot), [false, true, false, false]);
        for kind in [Data, Index, Snapshot] {
            assert_eq!(table(&Ask::Remove, kind), [false, false, false, true], "{kind:?}");
        }
        assert_eq!(table(&Ask::Remove, Key), [false; 4]);
        assert_eq!(all.each_ref().map(|r| r.allows(&Ask::Remove(File::CONFIG))), [false; 4]);
        assert_eq!(all.each_ref().map(|r| r.allows(&write(File::CONFIG))), [true, false, false, false]);
        assert!(!all[3].allows(&Ask::Remove(file(Snapshot, 'a'))), "a backup that the core has not named");
    }
    #[test]
    fn nothing_is_replaced_and_no_name_leads_elsewhere() {
        let f = file(Kind::Data, 'a');
        assert!(!Rights::Backup.allows(&Ask::Write { file: f, sha256: "b".repeat(64) }));
        for name in ["", "../config", "A", &"A".repeat(64), &"/".repeat(64), &"a".repeat(65)] {
            let f = File { kind: Kind::Data, name: name.into() };
            for ask in [
                Ask::Size(f.clone()),
                Ask::Read { file: f.clone(), from: 0, to: None },
                Ask::Write { file: f.clone(), sha256: name.into() },
                Ask::List { kind: Kind::Data, after: Some(name.into()) },
            ] {
                assert!(!Rights::Backup.allows(&ask), "{ask:?}");
            }
        }
        assert!(!Rights::Read.allows(&Ask::Size(File { kind: Kind::Config, name: "x".into() })));
        assert!(!Rights::Read.allows(&Ask::Read { file: File::CONFIG, from: 5, to: Some(5) }));
    }
    #[test]
    fn a_signature_is_not_printed() {
        let s = Signed {
            method: "GET".into(),
            host: "s3.example.com".into(),
            tls: true,
            target: "/x".into(),
            headers: vec![("authorization".into(), "marker".into())],
            ca: None,
        };
        assert!(!format!("{s:?}").contains("marker"));
    }
}
