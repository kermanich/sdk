//! Messages that programs of earlier releases have written. They must be readable for ever, or until the
//! release that no longer works with them.
use kermanich_proto::{each_message, sample};
use serde::{Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

fn check<T: DeserializeOwned + Serialize>(from: &Path, name: &str) {
    let (good, bad) = sample::read::<T>(from, name);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert!(good > 0, "there is no example of {name} in {}", from.display());
}
#[test]
fn messages_of_release_1_are_readable() {
    let from = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/release-1");
    each_message!(check, &from);
}

#[test]
fn messages_of_published_states_are_readable() {
    for format in [2, 3] {
        let from = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/release-{format}"));
        each_message!(check, &from);
    }
}

fn samples() -> PathBuf {
    std::env::var_os("SAMPLES").expect("SAMPLES=<folder>").into()
}
/// For other versions to read: see `compat/README.md` in the core repository.
#[test]
#[ignore = "writes files"]
fn write_messages() {
    use kermanich_proto::sample::write;
    each_message!(write, &samples());
}
/// Says what of `SAMPLES` this version does not understand.
#[test]
#[ignore = "needs files"]
fn read_messages() {
    fn say<T: DeserializeOwned + Serialize>(from: &Path, name: &str) {
        let (good, bad) = sample::read::<T>(from, name);
        println!("{name}: {good} readable");
        bad.iter().for_each(|b| println!("  NOT {b}"));
    }
    each_message!(say, &samples());
}

/// The words of this program's own messages, for the list of the programs after it: `SAMPLES/messages.txt`.
#[test]
#[ignore = "writes a file for later versions, see compat/README.md in the core repository"]
fn write_words() {
    let mut all = std::collections::BTreeSet::new();
    fn add<T: DeserializeOwned>(all: &mut std::collections::BTreeSet<String>, name: &str) {
        all.extend(sample::words::<T>().into_iter().map(|w| format!("{name} {w}\n")));
    }
    each_message!(add, &mut all);
    std::fs::create_dir_all(samples()).unwrap();
    std::fs::write(samples().join("messages.txt"), all.into_iter().collect::<String>()).unwrap();
}
