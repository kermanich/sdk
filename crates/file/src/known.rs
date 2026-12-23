//! Names in the setting files of `/etc/kermanich`, and what somebody probably meant who wrote another one.
//!
//! A name that is written wrong must never pass without a word. What follows depends on the file:
//!
//! - **Say it and go on** (`MILD`): a machine or a console that does not start because of a letter is worse than a
//!   setting that does not count.
//! - **Refuse the file** (`STRICT`): it says who may change what, or how long records are kept. To go on without the
//!   name would open something or delete something that nobody meant.
//!
//! Prior art: systemd `70bae764` (`src/shared/conf-parser.c`) says it and goes on, for every file. The kubelet `70d3cc98`
//! (`pkg/kubelet/kubeletconfig/util/codec/codec.go`) refuses, or for an old version of the format says it and goes on.
//! The suggestion is that of rustc `90b35a62` (`compiler/rustc_span/src/edit_distance.rs`): a third of the length may differ.
use crate::Doc;
use kermanich_model::Value;

/// Paths. `*` stands for every item of a list and every name in a map.
type Names = &'static [&'static str];
pub const NODE: Names = &[
    "address",
    "volumeGroup",
    "volumesPromise",
    "reserve.cpu",
    "reserve.memory",
    "scratch",
    "programs",
    "edgeConnections",
    "ups",
    "tpm",
    "plainHttpRegistries.*",
    "envoyImage",
];
pub const UI: Names = &[
    "listen",
    "names.*",
    "people.*.name",
    "people.*.email",
    "commits.*.repository",
    "commits.*.branch",
    "commits.*.folders.*",
    "commits.*.credentials",
    "commits.*.key",
    "commits.*.direct",
];
pub const BACKUP: Names = &["to", "region", "endpoint", "credentials", "key", "mark"];
pub const SOURCES: Names = &[
    "sources.*.repository",
    "sources.*.branch",
    "sources.*.folders.*",
    "sources.*.credentials",
    "sources.*.key",
];
pub const STATE: Names = &[
    "repository",
    "branch",
    "credentials",
    "key",
    "installations.*",
    "commits.*.repository",
    "commits.*.branch",
    "commits.*.credentials",
    "commits.*.key",
    "commits.*.pullRequest",
    "github.app",
    "github.key",
    "github.repositories.*.name",
    "github.repositories.*.repository",
    "github.repositories.*.branch",
    "github.repositories.*.showNames",
    "github.webhook.listen",
    "github.webhook.secret",
    "github.testAddress",
];
pub const AUDIT: Names = &["table-days", "table-entries", "file-days", "file-megabytes"];
pub const ACCOUNTS: Names = &[
    "aws.*.reader",
    "aws.*.writer",
    "aws.*.machine",
    "aws.*.certificate.region",
    "aws.*.certificate.alias",
    "aws.*.token",
    "aws.*.key",
];

pub const MILD: [(&str, Names); 3] = [("node.yaml", NODE), ("ui.yaml", UI), ("backup.yaml", BACKUP)];
pub const STRICT: [(&str, Names); 4] =
    [("sources.yaml", SOURCES), ("state.yaml", STATE), ("audit.yaml", AUDIT), ("accounts.yaml", ACCOUNTS)];

/// One sentence for each name that nobody knows, with its line, in the order of the file.
pub fn unknown(file: &str, doc: &Doc, names: Names) -> Vec<String> {
    let mut out = vec![];
    walk(&doc.value, &mut vec![], &[], names, &mut |path, meant| {
        let meant = meant.map(|m| format!(". Did you mean `{m}`?")).unwrap_or_default();
        let line = doc.line_of(path);
        out.push((line, format!("{file}:{line}: `{}` is not known here{meant}", path.join("."))));
    });
    out.sort();
    out.into_iter().map(|(_, t)| t).collect()
}
/// The same for a file that counts only as a whole.
pub fn refuse(file: &str, doc: &Doc, names: Names) -> Result<(), String> {
    unknown(file, doc, names).into_iter().next().map_or(Ok(()), Err)
}

/// `at` is the path as it is written, `pattern` the same with `*`.
fn walk(
    v: &Value,
    at: &mut Vec<String>,
    pattern: &[&str],
    names: Names,
    say: &mut dyn FnMut(&[String], Option<String>),
) {
    // What may stand below here. Nothing: this is a value, and whoever reads it says whether it is a good one.
    let below: Vec<&str> = names.iter().filter_map(|n| rest(n, pattern)).collect();
    let first = |k: &str| below.iter().map(|r| r.split('.').next().unwrap_or(r)).find(|n| *n == k);
    let inside: Vec<(String, &Value)> = match v {
        Value::List(l) if first("*").is_some() => {
            l.iter().enumerate().map(|(i, v)| (i.to_string(), v)).collect()
        }
        Value::Map(m) if !below.is_empty() => m.iter().map(|(k, v)| (k.clone(), v)).collect(),
        _ => vec![],
    };
    for (k, v) in inside {
        let known = first("*").or(first(&k));
        let instead = known.is_none().then(|| meant(&k, &below));
        at.push(k);
        match (known, instead) {
            (Some(p), _) => walk(v, at, &[pattern, &[p]].concat(), names, say),
            (None, m) => say(at, m.flatten()),
        }
        at.pop();
    }
}
fn rest<'a>(name: &'a str, pattern: &[&str]) -> Option<&'a str> {
    let mut r = name;
    for p in pattern {
        r = r.strip_prefix(p)?.strip_prefix('.')?;
    }
    Some(r)
}
/// The name that is nearest, from here on: also one that belongs a level deeper, such as `memory` for
/// `reserve.memory`.
fn meant(k: &str, below: &[&str]) -> Option<String> {
    let plain = |t: &str| t.replace(['-', '_'], "").to_lowercase();
    let k = plain(k);
    let mut best: Option<(usize, String)> = None;
    for n in below {
        let n = n.trim_end_matches(".*");
        let (first, last) = (n.split('.').next().unwrap_or(n), n.rsplit('.').next().unwrap_or(n));
        for (word, whole) in [(first, first), (last, n)] {
            let word = plain(word);
            // At most a third of the letters may differ, and never all of them.
            let most = k.len().max(word.len()).div_ceil(3).min(k.len().saturating_sub(1));
            let d = distance(&k, &word);
            if d <= most && best.as_ref().is_none_or(|b| d < b.0) {
                best = Some((d, whole.replace(".*", "")));
            }
        }
    }
    best.map(|b| b.1)
}
/// Letters that are missing, too many, wrong, or two that have changed places.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            d[i][j] = match (i, j) {
                (0, n) | (n, 0) => n,
                _ => {
                    let mut least = (d[i - 1][j] + 1).min(d[i][j - 1] + 1);
                    least = least.min(d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]));
                    if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                        least = least.min(d[i - 2][j - 2] + 1);
                    }
                    least
                }
            };
        }
    }
    d[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn said(names: Names, text: &str) -> Vec<String> {
        unknown("f", &parse("f", text.as_bytes()).unwrap()[0], names)
    }
    #[test]
    fn a_wrong_name_is_said_with_the_right_one() {
        let meant = |names, wrong: &str, right: &str| {
            let all = said(names, &format!("{wrong}: 1\n"));
            assert_eq!(all, [format!("f:1: `{wrong}` is not known here. Did you mean `{right}`?")]);
        };
        for (wrong, right) in [
            ("volumeGruop", "volumeGroup"),
            ("volumegroup", "volumeGroup"),
            ("volume-group", "volumeGroup"),
            ("volume_promise", "volumesPromise"),
            ("scrach", "scratch"),
            ("memory", "reserve.memory"),
            ("adress", "address"),
            ("upss", "ups"),
            ("plainHttpRegistry", "plainHttpRegistries"),
        ] {
            meant(NODE, wrong, right);
        }
        meant(AUDIT, "file_days", "file-days");
        assert_eq!(said(NODE, "colour: red\n"), ["f:1: `colour` is not known here"], "no wild guess");
        assert_eq!(said(NODE, "x: 1\n"), ["f:1: `x` is not known here"]);
    }
    #[test]
    fn below_lists_and_maps() {
        assert_eq!(
            said(NODE, "ups: a@b\nreserve:\n  cpu: 1\n  memroy: 2Gi\n"),
            ["f:4: `reserve.memroy` is not known here. Did you mean `memory`?"]
        );
        let t =
            "people:\n  ann: {name: A, mail: a@example.com}\ncommits:\n  - {repository: x, direkt: true}\n";
        assert_eq!(
            said(UI, t),
            [
                "f:2: `people.ann.mail` is not known here. Did you mean `email`?",
                "f:4: `commits.0.direkt` is not known here. Did you mean `direct`?"
            ]
        );
        // Names that people choose are not ours to judge, and neither is a value of the wrong kind.
        assert!(said(STATE, "installations: {adress: k}\n").is_empty());
        assert!(said(NODE, "reserve: 5\nups: {a: 1}\n").is_empty());
        assert!(refuse("f", &parse("f", b"sources: []\n").unwrap()[0], SOURCES).is_ok());
        assert!(refuse("f", &parse("f", b"sources: []\nx: 1\n").unwrap()[0], SOURCES).is_err());
    }
}
