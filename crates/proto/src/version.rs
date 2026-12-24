//! Which programs work together, and what they may write.
//!
//! Two numbers, because they change for different reasons. A **release** is a set of programs that were
//! tested together: each one works with those of the release before and after it. A **format** is what stands
//! on disks and in the store. A program writes a new format only once the whole installation has been
//! allowed to (`kermanich upgrade finish`), so that until then the programs from before can come back.
use serde::{Deserialize, Serialize};

/// Of this program. Rises by one with every release. The first programs did not say it: they are 1.
pub const RELEASE: u32 = 2;
/// For people, and the only place where the version of all repositories stands: `0.<release>.<repair>`. A repair
/// changes no message and no format. How versions are made: `core/spec12-release.md`, section 1.
macro_rules! name {
    () => {
        "0.2.0"
    };
}
pub const NAME: &str = name!();
/// In one piece, because `core/release/check-keys.py` looks for it in programs that are about to be signed.
const COPY: &str = concat!(name!(), "-dev");
/// The version of a release. `None` for every other build. Only `core/release/build.sh` sets it.
pub const RELEASED: Option<&str> = option_env!("KERMANICH_RELEASED");
const _: () = assert!(numbers_fit(), "NAME is not 0.<RELEASE>.<repair>, or KERMANICH_RELEASED is not NAME");
/// Where the docs are. Each release has its own, and a repair shares those of its release.
const DOCS: &str = "https://kermanich.github.io/docs";
/// The newest format that this program reads and can write. Whoever writes a word that the last **published** state cannot
/// read raises this, once for each push, also when no release was made of that state: people have its programs. Such a
/// word is refused, or waits, until the store has this format (`words`, and `View::format()` in the core).
///
/// 3: roles, volumes and databases with backups, histories, past databases, captures and pools (after core 67ed8e2).
/// 4: one signature for a whole plan, and what the first role takes away (after core 100f41d).
pub const FORMAT: u32 = 4;

/// What a program says about itself. From one that says nothing it is the first release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Program {
    pub release: u32,
    #[serde(default)]
    pub name: String,
    /// The newest format that it reads.
    pub format: u32,
}
impl Default for Program {
    fn default() -> Program {
        Program { release: 1, name: "0.1".into(), format: 1 }
    }
}
impl Program {
    pub fn this() -> Program {
        Program { release: RELEASE, name: NAME.into(), format: FORMAT }
    }
    /// The last number of its version. The first programs did not have one.
    pub fn repair(&self) -> u32 {
        self.name.split('.').nth(2).and_then(|r| r.parse().ok()).unwrap_or(0)
    }
    /// A later release, or a later repair of the same one.
    pub fn newer_than(&self, other: &Program) -> bool {
        (self.release, self.repair()) > (other.release, other.repair())
    }
    /// Only neighbours were tested together.
    pub fn works_with(&self, other: &Program) -> bool {
        self.release.abs_diff(other.release) <= 1
    }
}
const fn numbers_fit() -> bool {
    // "0." and RELEASE and "." and digits.
    let b = NAME.as_bytes();
    let (mut n, mut at) = (0, 2);
    while at < b.len() && b[at].is_ascii_digit() {
        n = n * 10 + (b[at] - b'0') as u32;
        at += 1;
    }
    if b[0] != b'0' || b[1] != b'.' || n != RELEASE || at + 1 >= b.len() || b[at] != b'.' {
        return false;
    }
    at += 1;
    while at < b.len() {
        if !b[at].is_ascii_digit() {
            return false;
        }
        at += 1;
    }
    let Some(r) = RELEASED else { return true };
    let r = r.as_bytes();
    let mut i = 0;
    while i < b.len() && i < r.len() && b[i] == r[i] {
        i += 1;
    }
    i == b.len() && i == r.len()
}
/// What `--version` shows: `0.2.0`, or `0.2.0-dev` for a build that is no release.
pub fn shown() -> String {
    shown_as(RELEASED)
}
fn shown_as(released: Option<&str>) -> String {
    released.unwrap_or(COPY).to_owned()
}
/// The address of a page of the docs that belong to this program, such as `docs("alerts/disk-full")`. A build that
/// is no release leads to `next`.
pub fn docs(page: &str) -> String {
    docs_of(RELEASED, page)
}
fn docs_of(released: Option<&str>, page: &str) -> String {
    let of = released.and_then(|r| r.rsplit_once('.')).map_or("next", |r| r.0);
    format!("{DOCS}/{of}/{}", page.trim_start_matches('/'))
}
pub(crate) fn first_format() -> u32 {
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire;

    #[test]
    fn which_one_is_newer() {
        let p = |release, name: &str| Program { release, name: name.into(), format: 1 };
        assert!(p(3, "0.3.10").newer_than(&p(3, "0.3.9")) && p(3, "0.3.0").newer_than(&p(2, "0.2.7")));
        assert!(p(2, "0.2.1").newer_than(&p(2, "0.2")) && !p(2, "0.2.0").newer_than(&p(2, "0.2")));
    }
    #[test]
    fn docs_belong_to_the_release() {
        assert_eq!(
            docs_of(Some("0.3.1"), "/alerts/disk"),
            "https://kermanich.github.io/docs/0.3/alerts/disk"
        );
        assert_eq!(docs_of(None, "alerts/disk"), "https://kermanich.github.io/docs/next/alerts/disk");
        assert_eq!((shown_as(Some("0.3.1")), shown_as(None)), ("0.3.1".into(), format!("{NAME}-dev")));
    }
    #[test]
    fn silence_is_the_first_release() {
        #[derive(Serialize)]
        struct Old {
            a: u32,
        }
        #[derive(Deserialize)]
        struct New {
            a: u32,
            #[serde(default)]
            program: Program,
        }
        let n: New = wire::decode(&wire::encode(&Old { a: 7 }).unwrap()).unwrap();
        assert_eq!((n.a, n.program.release, n.program.format), (7, 1, 1));
        assert!(Program::this().works_with(&Program { release: RELEASE - 1, ..Program::default() }));
        assert!(!Program::this().works_with(&Program { release: RELEASE + 2, ..Program::default() }));
    }
    #[test]
    fn what_is_new_is_passed_over() {
        #[derive(Serialize)]
        struct New {
            list: Vec<(u32, Option<String>)>,
            program: Program,
            a: u32,
        }
        #[derive(Deserialize)]
        struct Old {
            a: u32,
        }
        let new = New { list: vec![(1, None), (2, Some("x".into()))], program: Program::this(), a: 7 };
        let o: Old = wire::decode(&wire::encode(&new).unwrap()).unwrap();
        assert_eq!(o.a, 7);
    }
}
