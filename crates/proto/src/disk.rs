//! Disks of test environments: `core/spec15-test-environments.md`, sections 5 to 8.
//!
//! A capture is held for ever and needs a signature to go. A copy is made of it for one environment, and can be thrown
//! away without one. What makes the difference is the mark, which stands on the disk itself.
use crate::{mode::Says, secrets::VersionRef};
use kermanich_model::Id;
use serde::{Deserialize, Serialize};

/// In `Hello::features` of an agent that knows captures and copies, and only on a machine of a test installation.
pub const COPIES: &str = "test-copies";
/// The number of the copy that becomes the base, with which all others of an environment begin.
pub const BASE: u64 = 1;
/// From here on a machine makes no new environment and no snapshot, in percent of its room for volumes.
pub const CROWDED: u8 = 70;
/// From here on environments that nobody has go, then the oldest snapshots of volumes that ask for them, and people are
/// told.
pub const NEARLY_FULL: u8 = 80;
/// From here on the lent environment that was taken first ends.
pub const FULL: u8 = 85;
/// From here on nothing new is promised there, also where more was promised than there is.
pub const CLOSED: u8 = 90;

/// How LVM names the disk of a capture, the base of a volume of an environment, and one of its copies.
pub fn capture(is: &Id) -> String {
    format!("cap-{is}")
}
pub fn base(volume: &Id) -> String {
    format!("base-{volume}")
}
pub fn copy(volume: &Id, number: u64) -> String {
    format!("copy-{volume}-{number}")
}

/// What a machine promises for a copy or a base: 10 % of the disk and at least 1 GiB, but not more than the disk. It shares
/// the rest with the others that began with the same data.
pub fn share(bytes: u64) -> u64 {
    (bytes / 10).max(1 << 30).min(bytes)
}

const TAG: &str = "kermanich.copy=";

/// Whose copy a disk is. It is written with the disk, in the same step, and never onto a disk that exists.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Mark {
    /// The identity in the store, not the name: a second installation with the same name has another one.
    pub installation: String,
    pub pool: Id,
    pub environment: Id,
    pub volume: Id,
    /// Each reset makes the next one.
    pub number: u64,
    /// It began as an empty disk, so it has no origin. All others have one, and go only when LVM names it.
    pub empty: bool,
}
impl Mark {
    /// Fit for LVM: no more than letters, digits and `.-=`.
    pub fn tag(&self) -> String {
        let Mark { installation, pool, environment, volume, number, empty } = self;
        let empty = if *empty { ".empty" } else { "" };
        format!("{TAG}{installation}.{pool}.{environment}.{volume}.{number}{empty}")
    }
    /// `None`: it is no mark, or not one that this version writes.
    pub fn read(tag: &str) -> Option<Mark> {
        let t = tag.strip_prefix(TAG)?;
        let (t, empty) = t.strip_suffix(".empty").map_or((t, false), |t| (t, true));
        let w: Vec<&str> = t.split('.').collect();
        let [installation, pool, environment, volume, number] = w[..] else { return None };
        let m = Mark {
            installation: installation.into(),
            pool: Id::parse(pool)?,
            environment: Id::parse(environment)?,
            volume: Id::parse(volume)?,
            number: number.parse().ok().filter(|n| *n > 0)?,
            empty,
        };
        // Written in another way, it is not ours. Production writes none.
        (m.tag() == tag && Says::of_identity(Some(installation)).is_test()).then_some(m)
    }
    pub fn with(&self, number: u64) -> Mark {
        Mark { number, ..self.clone() }
    }
}
/// What copy 1 begins with. All later ones begin with the base, which is copy 1 under another name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    /// A patch has added the volume, so there is nothing to begin with. Each number is a new empty disk.
    Nothing,
    /// A capture on the same machine, and the key that opens it.
    Capture { is: Id, key: Option<VersionRef> },
}
/// One disk of the environment, as LVM on the machine says it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyIs {
    pub mark: Mark,
    /// The disk that it was made from. Empty: from none, or that one is gone.
    pub origin: String,
    pub read_only: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_mark_is_read_as_it_was_written_and_nothing_else_is() {
        let id = |n: u128| Id::from_parts(0, n);
        let m = Mark {
            installation: "test-01-02".into(),
            pool: id(1),
            environment: id(2),
            volume: id(3),
            number: 12,
            empty: false,
        };
        let t = m.tag();
        assert_eq!(Mark::read(&t), Some(m.clone()));
        let longest = m.with(u64::MAX).tag();
        assert!(longest.len() < 1000, "LVM takes 1024");
        assert!(t.chars().all(|c| c.is_ascii_alphanumeric() || ".-=".contains(c)), "{t}");
        let new = Mark { empty: true, ..m.clone() };
        assert_eq!(Mark::read(&new.tag()), Some(new.clone()));
        assert_eq!(new.tag(), format!("{t}.empty"));
        assert_ne!(m.with(1).tag(), m.with(11).tag());
        let odd = [
            "",
            "kermanich.copy=",
            "backup",
            &t[1..],
            &format!("{t}.1"),
            &t.replace(".12", ".012"),
            &t.replace(".12", ".0"),
            &t.replace("test-", ""),
        ];
        for o in odd {
            assert_eq!(Mark::read(o), None, "{o}");
        }
    }
}
