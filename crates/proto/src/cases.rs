//! What an agent answers about volumes, as tables: local disks, images of Ceph, and disks of EBS. The agent itself runs
//! them (`volumes.rs`, `ebs.rs`), and so does everything that stands in for one in the tests of the core. A stand-in that is kinder than the agent hides faults: one that said
//! `Ready` to every order with `first` hid that the answer `create-empty` did nothing.
use crate::backup::BackupSource;
use crate::node::{CephImage, SnapshotSource, TakeOver, VolumeIs, VolumeOrder, VolumeState, VolumeWant};
use crate::secrets::VersionRef;
use kermanich_model::Id;
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub enum Act {
    Hears(VolumeOrder),
    /// Everything on the disks is gone, and there is an empty pool of the same name. What the agent wrote down is there.
    /// An image is not in its pool any more, and a disk of EBS is blank.
    Loses,
    /// The agent ends and begins again.
    Restarts,
    /// The disks are lost as in `Loses`, and before anybody looks, a newer agent takes the place of one that wrote down
    /// neither that a disk of EBS was complete nor which decisions were used.
    LosesAndUpgrades,
    /// A copy begins to use the volume, or it ends.
    Used(bool),
    /// The key is not on this machine.
    NoKey(bool),
    /// The pool is so full that nothing new gets room. For an image it is the pool inside.
    Full(bool),
    /// The place of the backups gives the files, or nothing comes from there.
    Comes(bool),
    /// The disk that was lost is there again, with everything on it. Only for local disks.
    Returns,
}
/// One machine with room for some of these volumes.
pub trait Agent {
    /// Does it, and says how the volume of the last order is now.
    fn act(&mut self, a: &Act) -> VolumeState;
}
pub struct Case {
    pub name: &'static str,
    pub steps: Vec<(Act, VolumeIs)>,
    /// So many snapshots it has at the end, if that is part of the case.
    pub snapshots: Option<usize>,
}
/// Runs all of them, each with a new agent. Gives what is different.
pub fn run<A: Agent>(cases: Vec<Case>, mut new: impl FnMut(&str) -> A) -> Vec<String> {
    let mut wrong = vec![];
    for c in cases {
        let mut agent = new(c.name);
        let (mut heard, mut last, mut taken) = (BTreeMap::new(), 0, None);
        for (n, (act, is)) in c.steps.iter().enumerate() {
            let mut act = act.clone();
            if let Act::Hears(o) = &mut act {
                // The agent names a snapshot by its own clock.
                if let VolumeWant::Exists { from: Some(f), .. } = &mut o.want {
                    f.at = taken.unwrap_or(f.at);
                }
                let highest = heard.entry(o.volume.clone()).or_insert(0);
                *highest = o.revision.max(*highest);
                last = *highest;
            }
            let s = agent.act(&act);
            taken = s.snapshots.iter().flatten().last().copied().or(taken);
            let count = s.snapshots.as_ref().map_or(0, |l| l.len());
            if s.state != *is || s.revision != last {
                wrong.push(format!(
                    "{}, step {}: {:?} of order {} and not {is:?} of order {last} ({})",
                    c.name,
                    n + 1,
                    s.state,
                    s.revision,
                    s.text
                ));
                break;
            }
            if let Some(want) = c.snapshots.filter(|w| n + 1 == c.steps.len() && *w != count) {
                wrong.push(format!("{}: {count} snapshots at the end and not {want}", c.name));
            }
        }
    }
    wrong
}

const BYTES: u64 = 10;
fn id(n: u128) -> Id {
    Id::from_parts(3, n)
}
fn order(revision: u64, want: VolumeWant) -> Act {
    Act::Hears(VolumeOrder { volume: id(1), revision, want, closed_for: None })
}
/// With a key, as every new one.
fn exists(first: bool, bytes: u64, anew: Option<u128>) -> VolumeWant {
    VolumeWant::Exists {
        bytes,
        filesystem: "ext4".into(),
        first,
        key: Some(VersionRef { namespace: id(0), secret: id(1), version: 1 }),
        snapshots: None,
        take: 0,
        from: None,
        backup: None,
        anew: anew.map(id),
    }
}
/// The core makes it, or has not heard yet that it is there.
fn first(revision: u64) -> Act {
    order(revision, exists(true, BYTES, None))
}
/// The core has seen it.
fn known(revision: u64) -> Act {
    order(revision, exists(false, BYTES, None))
}
/// A person answered `create-empty`.
fn anew(revision: u64, decision: u128) -> Act {
    order(revision, exists(true, BYTES, Some(decision)))
}
fn snapshot(revision: u64, at: u64) -> Act {
    let mut want = exists(false, BYTES, None);
    if let VolumeWant::Exists { take, .. } = &mut want {
        *take = at;
    }
    order(revision, want)
}
/// Another volume that begins with the last snapshot of this one.
fn from(bytes: u64) -> Act {
    let mut want = exists(true, bytes, None);
    if let VolumeWant::Exists { from, key, .. } = &mut want {
        *from = Some(SnapshotSource { volume: id(1), at: 999, key: key.clone() });
    }
    Act::Hears(VolumeOrder { volume: id(2), revision: 1, want, closed_for: None })
}

/// A volume that is lost, and a person decided that it begins again with the files of its backup. `want`: `first`, how
/// large, the decision, and whether the order names the backup. `never`: what a machine says before its first order.
fn from_backup(
    want: fn(bool, u64, Option<u128>, bool) -> VolumeWant,
    small: u64,
    never: VolumeIs,
) -> Vec<Case> {
    use Act::*;
    use VolumeIs::*;
    let first = |n| order(n, want(true, small, None, false));
    let known = |n| order(n, want(false, small, None, false));
    let empty = |n, decision| order(n, want(true, small, Some(decision), false));
    let back = |n, decision| order(n, want(true, small, Some(decision), true));
    let case = |name, steps| Case { name, steps, snapshots: None };
    // Lost, and the place gives nothing at the moment.
    let lost = |then: Vec<(Act, VolumeIs)>| {
        let begin = vec![(first(1), Ready), (Loses, Missing), (Comes(false), Missing), (back(2, 70), Failed)];
        begin.into_iter().chain(then).collect::<Vec<_>>()
    };
    vec![
        case(
            "back from its backup",
            vec![
                (first(1), Ready),
                (Loses, Missing),
                (back(2, 70), Ready),
                (known(3), Ready),
                (Restarts, Ready),
            ],
        ),
        case(
            "stopped while it fills, and the decision counts once",
            lost(vec![
                (Restarts, Failed),
                (back(2, 70), Failed),
                (Comes(true), Ready),
                (back(2, 70), Ready),
                (Loses, Missing),
                (back(2, 70), Missing),
                (Restarts, Missing),
                (back(3, 70), Missing),
                (back(4, 71), Ready),
            ]),
        ),
        case(
            "an order without the backup while it fills",
            lost(vec![
                (first(3), Missing),
                (known(4), Missing),
                (Comes(true), Missing),
                (empty(5, 70), Missing),
                (back(6, 70), Ready),
            ]),
        ),
        case(
            "the backup does not come, and an empty one has to do",
            lost(vec![
                (empty(3, 71), Ready),
                (Comes(true), Ready),
                (known(4), Ready),
                (Loses, Missing),
                (back(5, 70), Missing),
                (back(6, 71), Missing),
            ]),
        ),
        case(
            "another backup while it fills",
            lost(vec![(back(3, 71), Failed), (Comes(true), Ready), (Loses, Missing), (back(4, 70), Missing)]),
        ),
        case(
            "larger while it fills",
            lost(vec![
                (order(3, want(true, 2 * small, Some(70), true)), Failed),
                (Comes(true), Ready),
                (order(4, want(false, 2 * small, None, false)), Ready),
            ]),
        ),
        case(
            "back on a machine that never had it",
            vec![
                (Comes(false), never),
                (back(5, 70), Failed),
                (Restarts, Failed),
                (first(6), Missing),
                (back(7, 70), Failed),
                (Comes(true), Ready),
                (Loses, Missing),
                (back(8, 70), Missing),
            ],
        ),
    ]
}
fn a_backup() -> BackupSource {
    let key = VersionRef { namespace: id(0), secret: id(9), version: 1 };
    BackupSource { volume: id(1), number: 1, snapshot: "a".repeat(64), key, files: 1 }
}
/// Local disks.
pub fn local() -> Vec<Case> {
    use Act::*;
    use VolumeIs::*;
    let (trash, destroy) = (|n| order(n, VolumeWant::Trashed), |n| order(n, VolumeWant::Destroyed));
    let case = |name, steps| Case { name, steps, snapshots: None };
    let filled = |first, bytes, anew, backup: bool| {
        let mut want = exists(first, bytes, anew);
        if let VolumeWant::Exists { backup: b, .. } = &mut want {
            *b = backup.then(a_backup);
        }
        want
    };
    let back = |n| order(n, filled(true, BYTES, Some(70), true));
    let mut all = from_backup(filled, BYTES, Missing);
    all.extend([
        case(
            "its key is away when it begins, and then an order without the backup",
            vec![
                (first(1), Ready),
                (Loses, Missing),
                (NoKey(true), Missing),
                (back(2), Failed),
                (first(3), Missing),
                (NoKey(false), Missing),
                (back(4), Ready),
            ],
        ),
        case(
            "the old disk is there again while the new one fills",
            vec![
                (first(1), Ready),
                (Loses, Missing),
                (Comes(false), Missing),
                (back(2), Failed),
                (Returns, Ready),
                (Comes(true), Ready),
                (known(3), Ready),
            ],
        ),
        case(
            "no room for a new one",
            vec![(Full(true), Missing), (first(1), Failed), (Full(false), Ready), (Full(true), Ready)],
        ),
        case(
            "no room to grow",
            vec![
                (first(1), Ready),
                (Full(true), Ready),
                (order(2, exists(false, 2 * BYTES, None)), Failed),
                (known(3), Ready),
                (order(4, exists(false, 2 * BYTES, None)), Failed),
                (Full(false), Ready),
            ],
        ),
        case(
            "no room for the empty one that a person decided",
            vec![
                (first(1), Ready),
                (Loses, Missing),
                (Full(true), Missing),
                (anew(2, 70), Failed),
                (Restarts, Failed),
                (Full(false), Ready),
                (Loses, Missing),
                (anew(3, 70), Missing),
            ],
        ),
        Case {
            name: "no room for a snapshot, and it is not made later",
            steps: vec![
                (first(1), Ready),
                (Full(true), Ready),
                (snapshot(2, 1000), Ready),
                (Full(false), Ready),
                (snapshot(3, 1000), Ready),
            ],
            snapshots: Some(0),
        },
        Case {
            name: "one snapshot for one wish",
            steps: vec![
                (first(1), Ready),
                (snapshot(2, 1000), Ready),
                (snapshot(3, 1000), Ready),
                (Restarts, Ready),
            ],
            snapshots: Some(1),
        },
        case("made once", vec![(first(1), Ready), (first(1), Ready), (known(2), Ready), (Restarts, Ready)]),
        case(
            "larger, and never smaller",
            vec![
                (first(1), Ready),
                (order(2, exists(false, 2 * BYTES, None)), Ready),
                (known(3), Ready),
                (order(2, exists(false, 2 * BYTES, None)), Ready),
            ],
        ),
        case(
            "lost, and nobody decided",
            vec![
                (first(1), Ready),
                (Loses, Missing),
                (first(1), Missing),
                (first(2), Missing),
                (known(3), Missing),
            ],
        ),
        case("never here, and the core has seen it", vec![(known(1), Missing), (known(2), Missing)]),
        case(
            "lost, and a person decided",
            vec![
                (first(1), Ready),
                (Loses, Missing),
                (anew(2, 70), Ready),
                (known(3), Ready),
                (Restarts, Ready),
            ],
        ),
        case(
            "a decision counts once",
            vec![
                (first(1), Ready),
                (Loses, Missing),
                (anew(2, 70), Ready),
                (Loses, Missing),
                (anew(2, 70), Missing),
                (Restarts, Missing),
                (anew(3, 70), Missing),
                (anew(4, 71), Ready),
                (Loses, Missing),
                (anew(5, 70), Missing),
            ],
        ),
        case(
            "a decision for a volume that was never here",
            vec![(anew(1, 70), Ready), (Loses, Missing), (anew(2, 70), Missing)],
        ),
        case(
            "a decision that came late",
            vec![
                (first(1), Ready),
                (anew(2, 70), Ready),
                (Loses, Missing),
                (anew(3, 70), Missing),
                (order(4, exists(false, BYTES, Some(71))), Missing),
            ],
        ),
        case(
            "a decision while a program still uses it",
            vec![
                (first(1), Ready),
                (Used(true), Ready),
                (Loses, Missing),
                (anew(2, 70), Failed),
                (Used(false), Ready),
            ],
        ),
        case(
            "to the trash and back",
            vec![
                (first(1), Ready),
                (trash(2), Trashed),
                (first(1), Trashed),
                (Restarts, Trashed),
                (known(3), Ready),
                (trash(4), Trashed),
                (Loses, Missing),
                (known(5), Missing),
                (anew(6, 70), Ready),
            ],
        ),
        case(
            "destroyed is for good",
            vec![
                (first(1), Ready),
                (destroy(2), Destroyed),
                (destroy(3), Destroyed),
                (known(4), Missing),
                (first(5), Missing),
                (anew(6, 70), Ready),
            ],
        ),
        case(
            "destroyed from the trash",
            vec![(first(1), Ready), (trash(2), Trashed), (destroy(3), Destroyed), (trash(4), Missing)],
        ),
        case("nothing to put away", vec![(trash(1), Missing), (known(2), Missing)]),
        case("nothing to destroy", vec![(destroy(1), Destroyed), (first(2), Missing)]),
        case(
            "nothing is taken from a program",
            vec![
                (first(1), Ready),
                (Used(true), Ready),
                (trash(2), Failed),
                (destroy(3), Failed),
                (known(4), Ready),
                (Used(false), Ready),
                (trash(5), Trashed),
            ],
        ),
        case(
            "without its key",
            vec![
                (NoKey(true), Missing),
                (first(1), Failed),
                (NoKey(false), Ready),
                (NoKey(true), Failed),
                (trash(2), Trashed),
                (known(3), Ready),
                (Restarts, Failed),
                (NoKey(false), Ready),
            ],
        ),
        case(
            "a snapshot, and a new one from it",
            vec![(first(1), Ready), (snapshot(2, 1000), Ready), (from(BYTES), Ready)],
        ),
        case("a new one from a snapshot that is not here", vec![(first(1), Ready), (from(BYTES), Failed)]),
        case(
            "a new one that is smaller than its snapshot",
            vec![(first(1), Ready), (snapshot(2, 1000), Ready), (from(BYTES / 2), Failed)],
        ),
        case(
            "a snapshot goes with its volume",
            vec![
                (first(1), Ready),
                (snapshot(2, 1000), Ready),
                (destroy(3), Destroyed),
                (from(BYTES), Failed),
            ],
        ),
        case("another file system", {
            let mut want = exists(true, BYTES, None);
            if let VolumeWant::Exists { filesystem, .. } = &mut want {
                *filesystem = "xfs".into();
            }
            vec![(order(1, want), Failed), (first(2), Ready)]
        }),
        case("a disk of a cloud", vec![(order(1, VolumeWant::Released), Failed)]),
    ]);
    all
}

/// What can go to another machine: how an order for it looks.
type Shape = fn(bool, u64, Option<Id>) -> VolumeWant;
fn key() -> VersionRef {
    VersionRef { namespace: id(0), secret: id(1), version: 1 }
}
fn image_of() -> CephImage {
    CephImage {
        cluster: "c".into(),
        monitors: vec!["10.0.0.9".into()],
        pool: "p".into(),
        space: String::new(),
        user: "u".into(),
        login: VersionRef { namespace: id(0), secret: id(2), version: 1 },
    }
}
fn image(first: bool, bytes: u64, anew: Option<Id>) -> VolumeWant {
    let (is, filesystem, over) = (image_of(), "ext4".into(), TakeOver::No);
    let (snapshots, take, from) = (None, 0, None);
    VolumeWant::Image {
        is,
        bytes,
        filesystem,
        first,
        key: key(),
        over,
        snapshots,
        take,
        from,
        backup: None,
        anew,
    }
}
fn attached(first: bool, bytes: u64, anew: Option<Id>) -> VolumeWant {
    VolumeWant::Attached { disk: "vol-0a".into(), bytes, filesystem: "ext4".into(), first, key: key(), anew }
}
/// In bytes, because the agent computes with them here.
const SMALL: u64 = 100 << 20;
/// What images and disks of EBS have in common. The machine has the disk attached, with room for more.
fn moves(want: Shape) -> Vec<Case> {
    use Act::*;
    use VolumeIs::*;
    let first = |n| order(n, want(true, SMALL, None));
    let known = |n| order(n, want(false, SMALL, None));
    let anew = |n, decision| order(n, want(true, SMALL, Some(id(decision))));
    let release = |n| order(n, VolumeWant::Released);
    let case = |name, steps| Case { name, steps, snapshots: None };
    vec![
        case("made once", vec![(first(1), Ready), (first(1), Ready), (known(2), Ready), (Restarts, Ready)]),
        case(
            "larger",
            vec![(first(1), Ready), (order(2, want(false, 2 * SMALL, None)), Ready), (Restarts, Ready)],
        ),
        case("an older order comes late", vec![(known(1), Missing), (first(3), Ready), (release(2), Ready)]),
        case("never here, and the core has seen it", vec![(known(1), Missing), (known(2), Missing)]),
        case(
            "the report is lost, then the volume, and then the size changes",
            vec![
                (first(1), Ready),
                (Loses, Missing),
                (order(2, want(true, 2 * SMALL, None)), Missing),
                (Restarts, Missing),
                (known(3), Missing),
            ],
        ),
        case(
            "lost, and a person decided",
            vec![
                (first(1), Ready),
                (Loses, Missing),
                (anew(2, 70), Ready),
                (known(3), Ready),
                (Restarts, Ready),
            ],
        ),
        case(
            "a decision counts once",
            vec![
                (known(1), Missing),
                (anew(2, 70), Ready),
                (Loses, Missing),
                (order(3, want(true, 2 * SMALL, Some(id(70)))), Missing),
                (Restarts, Missing),
                (anew(4, 71), Ready),
                (Loses, Missing),
                (anew(5, 70), Missing),
            ],
        ),
        case(
            "a decision that came late",
            vec![
                (first(1), Ready),
                (anew(2, 70), Ready),
                (Loses, Missing),
                (anew(3, 70), Missing),
                (order(4, want(false, SMALL, Some(id(71)))), Missing),
            ],
        ),
        case(
            "a decision while a program still uses it",
            vec![
                (first(1), Ready),
                (Used(true), Ready),
                (Loses, Missing),
                (anew(2, 70), Failed),
                (Used(false), Ready),
            ],
        ),
        case(
            "a decision after an upgrade, while a program still uses it",
            vec![
                (first(1), Ready),
                (Used(true), Ready),
                (LosesAndUpgrades, Missing),
                (first(2), Missing),
                (anew(3, 70), Failed),
                (Used(false), Ready),
            ],
        ),
        case(
            "let go, and back again",
            vec![(first(1), Ready), (release(2), Released), (Restarts, Released), (known(3), Ready)],
        ),
        case(
            "lost after it was let go",
            vec![
                (first(1), Ready),
                (release(2), Released),
                (Loses, Released),
                (first(3), Missing),
                (anew(4, 70), Ready),
            ],
        ),
        case(
            "nothing is taken from a program",
            vec![(first(1), Ready), (Used(true), Ready), (release(2), Failed), (Used(false), Released)],
        ),
        case(
            "without its key",
            vec![
                (known(1), Missing),
                (NoKey(true), Failed),
                (first(2), Failed),
                (NoKey(false), Ready),
                (NoKey(true), Failed),
            ],
        ),
    ]
}
/// Images of Ceph.
pub fn images() -> Vec<Case> {
    use Act::*;
    use VolumeIs::*;
    let first = || order(1, image(true, SMALL, None));
    let snapshot = |n, at| {
        let mut want = image(false, SMALL, None);
        if let VolumeWant::Image { take, .. } = &mut want {
            *take = at;
        }
        order(n, want)
    };
    let gone = |n| order(n, VolumeWant::ImageGone { is: image_of(), over: TakeOver::No });
    let filled = |first, bytes, anew: Option<u128>, backup: bool| {
        let mut want = image(first, bytes, anew.map(id));
        if let VolumeWant::Image { backup: b, .. } = &mut want {
            *b = backup.then(a_backup);
        }
        want
    };
    let mut all = moves(image);
    all.extend(from_backup(filled, SMALL, Failed));
    all.extend([
        Case {
            name: "one snapshot for one wish",
            steps: vec![
                (first(), Ready),
                (snapshot(2, 1000), Ready),
                (snapshot(3, 1000), Ready),
                (Restarts, Ready),
            ],
            snapshots: Some(1),
        },
        Case {
            name: "no room for a snapshot, and it is not made later",
            steps: vec![
                (first(), Ready),
                (Full(true), Ready),
                (snapshot(2, 1000), Ready),
                (Full(false), Ready),
                (snapshot(3, 1000), Ready),
            ],
            snapshots: Some(0),
        },
        Case {
            name: "deleted for good",
            steps: vec![(first(), Ready), (gone(2), Destroyed), (gone(3), Destroyed)],
            snapshots: None,
        },
        Case {
            name: "not deleted under a program",
            steps: vec![(first(), Ready), (Used(true), Ready), (gone(2), Failed), (Used(false), Destroyed)],
            snapshots: None,
        },
    ]);
    all
}
/// Disks of EBS.
pub fn disks() -> Vec<Case> {
    moves(attached)
}
