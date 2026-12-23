//! Backups of volumes: what a program may do with the files of one repository of restic, request by request.
//! `core/spec16-volume-backup.md`, section 5.
//!
//! The gate on the machine looks at this, and so does whoever signs the request. The second one counts: it does not
//! believe the machine.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fmt};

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
        };
        assert!(!format!("{s:?}").contains("marker"));
    }
}
