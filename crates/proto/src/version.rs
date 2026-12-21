//! Which programs work together, and what they may write.
//!
//! Two numbers, because they change for different reasons. A **release** is a set of programs that were
//! tested together: each one works with those of the release before and after it. A **format** is what stands
//! on disks and in the store. A program writes a new format only once the whole installation has been
//! allowed to (`kermanich upgrade finish`), so that until then the programs from before can come back.
use serde::{Deserialize, Serialize};

/// Of this program. Rises by one with every release. The first programs did not say it: they are 1.
pub const RELEASE: u32 = 2;
/// For people.
pub const NAME: &str = "0.2";
/// The newest format that this program reads and can write.
pub const FORMAT: u32 = 2;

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
    /// Only neighbours were tested together.
    pub fn works_with(&self, other: &Program) -> bool {
        self.release.abs_diff(other.release) <= 1
    }
}
pub(crate) fn first_format() -> u32 {
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire;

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
