//! From files to the complete list of objects that a target wants.
//!
//! Reading ends in one of three ways. Only `Complete` may lead to a change.
use crate::yaml::{Doc, FileError, parse};
use kermanich_model::{Id, Value, value::Map};
use std::collections::BTreeMap;

/// Path inside the repository and content.
pub type Files = BTreeMap<String, Vec<u8>>;
pub const MAX_TARGET: usize = 10 << 20;

#[derive(Clone, Debug)]
pub enum Read<T> {
    Complete(T),
    Broken(Vec<FileError>),
    Unreadable(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub id: Id,
    pub installation: String,
    pub namespace: String,
    /// Delete everything of this target, through the gate.
    pub retire: bool,
    /// The account that objects of a cloud live in.
    pub account: Option<Account>,
}
/// `aws: {account: "123456789012", region: eu-north-1, manage: false, drift: report}`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub cloud: String,
    pub account: String,
    pub region: String,
    /// False: read and compare, never write. What nobody wrote counts as false.
    pub manage: bool,
    /// Differences that nobody ordered are put right, where nothing can be lost.
    pub correct: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub target: Target,
    /// Child namespaces: full path and permanent ID.
    pub namespaces: Vec<(String, Id)>,
    pub objects: Vec<Desired>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Desired {
    pub namespace: String,
    pub kind: String,
    pub name: String,
    /// As merged, without defaults.
    pub spec: Value,
    pub file: String,
    pub line: u32,
    /// Name of an object that exists already in the cloud. It is taken over, never created.
    pub adopt: Option<String>,
    /// Where values came from, by dotted path from `spec`: file and line.
    pub sources: BTreeMap<String, (String, u32)>,
}
impl Desired {
    /// Source of a path or of its nearest parent.
    pub fn source(&self, path: &str) -> (&str, u32) {
        let mut p = path;
        loop {
            if let Some((f, l)) = self.sources.get(p) {
                return (f, *l);
            }
            match p.rfind('.') {
                Some(i) => p = &p[..i],
                None => return (&self.file, self.line),
            }
        }
    }
}

/// `files(None)` gives the files of the commit being read, `files(Some(commit))` those of a pin.
pub fn load(folder: &str, files: &mut dyn FnMut(Option<&str>) -> Result<Files, String>) -> Read<Loaded> {
    let folder = folder.trim_matches('/');
    let here = match files(None) {
        Ok(f) => f,
        Err(e) => return Read::Unreadable(e),
    };
    let mut l = Loader { errors: vec![], found: BTreeMap::new(), size: 0 };
    let inside = under(&here, folder);
    let target_file = format!("{folder}/target.yaml");
    let Some(text) = here.get(&target_file) else {
        // An empty or missing folder says nothing. It never means "delete everything".
        let what = if inside.is_empty() { "the folder is empty or missing" } else { "is missing" };
        return Read::Broken(vec![FileError { file: target_file, line: 0, what: what.into() }]);
    };
    let (target, packages) = match target_of(&target_file, text) {
        Ok(t) => t,
        Err(e) => return Read::Broken(vec![e]),
    };

    for (from, commit, line) in packages {
        let other;
        let set = match &commit {
            None => &here,
            Some(c) => match files(Some(c)) {
                Ok(f) => {
                    other = f;
                    &other
                }
                Err(e) => return Read::Unreadable(format!("{target_file}:{line}: {e}")),
            },
        };
        let found = under(set, &from);
        if found.is_empty() {
            l.fail(&target_file, line, format!("the package `{from}` has no files at this commit"));
        }
        for (name, text) in found {
            let rest = &name[from.len() + 1..];
            if rest == "package.yaml" {
                l.package(&name, text);
            } else if rest.contains('/') {
                l.fail(&name, 0, "packages have no folders inside");
            } else if is_yaml(&name) {
                l.file(&name, text, &target.namespace, false);
            }
        }
    }

    // Child namespaces first: a folder needs its `namespace.yaml`.
    let mut namespaces: BTreeMap<String, (String, Id)> = BTreeMap::new();
    let mut spaces: Vec<_> = inside.iter().filter(|f| f.0.ends_with("/namespace.yaml")).collect();
    // Parents first. By name alone `a/b/namespace.yaml` comes before `a/namespace.yaml`.
    spaces.sort_by_key(|(name, _)| name.matches('/').count());
    for (name, text) in spaces {
        let Some(dir) = name.strip_suffix("/namespace.yaml") else { continue };
        match namespace_of(name, text) {
            Ok((own, id)) => {
                let parent = dir.rsplit_once('/').map_or("", |x| x.0);
                let base = if parent == folder {
                    target.namespace.clone()
                } else {
                    match namespaces.get(parent) {
                        Some((p, _)) => p.clone(),
                        None => {
                            l.fail(name, 0, format!("`{parent}` has no namespace.yaml"));
                            continue;
                        }
                    }
                };
                let path = format!("{}/{own}", base.trim_end_matches('/'));
                if let Some((other, _)) = namespaces.iter().find(|(_, x)| x.0 == path) {
                    l.fail(name, 0, format!("{path} is also the name of `{other}`"));
                    continue;
                }
                namespaces.insert(dir.into(), (path, id));
            }
            Err(e) => l.errors.push(e),
        }
    }
    for (name, text) in &inside {
        let (dir, base) = name.rsplit_once('/').unwrap_or(("", name));
        if *name == target_file || base == "namespace.yaml" || !is_yaml(name) {
            continue;
        }
        if dir == folder {
            l.file(name, text, &target.namespace, true);
        } else if let Some((ns, _)) = namespaces.get(dir) {
            let ns = ns.clone();
            l.file(name, text, &ns, true);
        } else {
            l.fail(name, 0, format!("`{dir}` needs a namespace.yaml with its own ID"));
        }
    }
    let mut ids: Vec<&Id> = namespaces.values().map(|x| &x.1).chain([&target.id]).collect();
    ids.sort();
    if let Some(w) = ids.windows(2).find(|w| w[0] == w[1]) {
        l.fail(&target_file, 0, format!("the ID {} is used twice in this target", w[0]));
    }
    if l.size > MAX_TARGET {
        l.fail(&target_file, 0, "the files of this target are larger than 10 MiB");
    }
    if !l.errors.is_empty() {
        l.errors.sort();
        l.errors.dedup();
        return Read::Broken(l.errors);
    }
    let objects: Vec<Desired> = l.found.into_values().filter(|f| !f.removed).map(|f| f.d).collect();
    if objects.is_empty() && !target.retire {
        let what = "this target describes no objects. To delete everything write `retire: true`";
        return Read::Broken(vec![FileError { file: target_file, line: 0, what: what.into() }]);
    }
    Read::Complete(Loaded { target, namespaces: namespaces.into_values().collect(), objects })
}

fn is_yaml(n: &str) -> bool {
    n.ends_with(".yaml") || n.ends_with(".yml")
}
fn under<'a>(f: &'a Files, folder: &str) -> Vec<(String, &'a Vec<u8>)> {
    let p = format!("{folder}/");
    f.range(p.clone()..).take_while(|(k, _)| k.starts_with(&p)).map(|(k, v)| (k.clone(), v)).collect()
}

fn one_doc(file: &str, text: &[u8]) -> Result<Doc, FileError> {
    let mut d = parse(file, text)?;
    if d.len() != 1 {
        return Err(FileError { file: file.into(), line: 0, what: "needs exactly one document".into() });
    }
    Ok(d.remove(0))
}
struct Header<'a> {
    file: &'a str,
    doc: &'a Doc,
}
impl Header<'_> {
    fn err(&self, key: &str, what: impl Into<String>) -> FileError {
        FileError { file: self.file.into(), line: self.doc.line_of(&[key.into()]), what: what.into() }
    }
    fn text(&self, key: &str) -> Result<String, FileError> {
        let v = self.doc.value.get(key).and_then(Value::as_text);
        v.map(str::to_owned).ok_or_else(|| self.err(key, format!("`{key}` is missing or not text")))
    }
    fn id(&self, key: &str) -> Result<Id, FileError> {
        Id::parse(&self.text(key)?)
            .ok_or_else(|| self.err(key, format!("`{key}` is not an ID. Make one with `kermanich id`")))
    }
    fn only(&self, keys: &[&str]) -> Result<(), FileError> {
        let Some(m) = self.doc.value.as_map() else { return Err(self.err("", "must be a map")) };
        match m.keys().find(|k| !keys.contains(&k.as_str())) {
            Some(k) => Err(self.err(k, format!("`{k}` is not known here"))),
            None => Ok(()),
        }
    }
}
pub fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 63
        && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !n.starts_with('-')
        && !n.ends_with('-')
}

type Package = (String, Option<String>, u32);
fn target_of(file: &str, text: &[u8]) -> Result<(Target, Vec<Package>), FileError> {
    let doc = one_doc(file, text)?;
    let h = Header { file, doc: &doc };
    h.only(&["target", "installation", "namespace", "packages", "retire", "aws"])?;
    let namespace = h.text("namespace")?;
    if !namespace.strip_prefix('/').is_some_and(|n| n.split('/').all(valid_name)) {
        return Err(h.err("namespace", "`namespace` is a path such as /shop"));
    }
    let retire = match doc.value.get("retire") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(h.err("retire", "`retire` is true or false")),
    };
    let account = match doc.value.get("aws") {
        None => None,
        Some(_) => Some(account_of(&h, "aws")?),
    };
    let mut packages = Vec::new();
    match doc.value.get("packages") {
        None => {}
        Some(Value::List(l)) => {
            for (i, p) in l.iter().enumerate() {
                let line = doc.line_of(&["packages".into(), i.to_string()]);
                let bad = |what: &str| FileError { file: file.into(), line, what: what.into() };
                let m = p.as_map().ok_or_else(|| bad("a package is written as {from: …, commit: …}"))?;
                if m.keys().any(|k| k != "from" && k != "commit") {
                    return Err(bad("a package has only `from` and `commit` in build 1"));
                }
                let from = p.get("from").and_then(Value::as_text).unwrap_or("").trim_matches('/');
                if from.is_empty() || from.split('/').any(|x| x == ".." || x.is_empty()) {
                    return Err(bad("`from` is a folder of this repository"));
                }
                let commit = match p.get("commit") {
                    None => None,
                    Some(Value::Text(c)) if c.len() == 40 && c.bytes().all(|b| b.is_ascii_hexdigit()) => {
                        Some(c.clone())
                    }
                    Some(_) => return Err(bad("`commit` is a full commit hash of 40 characters in quotes")),
                };
                packages.push((from.to_owned(), commit, line));
            }
        }
        Some(_) => return Err(h.err("packages", "`packages` is a list")),
    }
    let t = Target { id: h.id("target")?, installation: h.text("installation")?, namespace, retire, account };
    Ok((t, packages))
}
fn account_of(h: &Header, cloud: &str) -> Result<Account, FileError> {
    let path = |k: &str| [cloud.to_owned(), k.to_owned()];
    let err = |k: &str, what: String| FileError { file: h.file.into(), line: h.doc.line_of(&path(k)), what };
    let Some(m) = h.doc.value.get(cloud).and_then(Value::as_map) else {
        return Err(h.err(cloud, format!("`{cloud}` is a map with account and region")));
    };
    if let Some(k) = m.keys().find(|k| !["account", "region", "manage", "drift"].contains(&k.as_str())) {
        return Err(err(k, format!("`{k}` is not known here")));
    }
    let text = |k: &str| m.get(k).and_then(Value::as_text).unwrap_or_default().to_owned();
    let (account, region) = (text("account"), text("region"));
    if account.len() != 12 || !account.bytes().all(|b| b.is_ascii_digit()) {
        return Err(err("account", "`account` is a number of 12 digits in quotes".into()));
    }
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    if region.len() < 8 || !region.bytes().all(plain) {
        return Err(err("region", "`region` is a name such as eu-north-1".into()));
    }
    let manage = match m.get("manage") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(err("manage", "`manage` is true or false".into())),
    };
    let correct = match m.get("drift").map(Value::as_text) {
        None | Some(Some("report")) => false,
        Some(Some("correct")) if manage => true,
        Some(Some("correct")) => {
            return Err(err("drift", "`drift: correct` needs `manage: true`".into()));
        }
        Some(Some("pullRequest")) => {
            return Err(err("drift", "`pullRequest` is not built yet. Use report or correct".into()));
        }
        Some(_) => return Err(err("drift", "`drift` is report or correct".into())),
    };
    Ok(Account { cloud: cloud.into(), account, region, manage, correct })
}
fn namespace_of(file: &str, text: &[u8]) -> Result<(String, Id), FileError> {
    let doc = one_doc(file, text)?;
    let h = Header { file, doc: &doc };
    h.only(&["kind", "name", "id"])?;
    let name = h.text("name")?;
    if !valid_name(&name) {
        return Err(h.err("name", "a name has small letters, digits and dashes, at most 63"));
    }
    Ok((name, h.id("id")?))
}

struct Entry {
    d: Desired,
    /// Already written in the target itself, so a second one is a mistake.
    own: bool,
    removed: bool,
}
struct Loader {
    errors: Vec<FileError>,
    found: BTreeMap<(String, String, String), Entry>,
    size: usize,
}
impl Loader {
    fn fail(&mut self, file: &str, line: u32, what: impl Into<String>) {
        self.errors.push(FileError { file: file.into(), line, what: what.into() });
    }
    fn package(&mut self, file: &str, text: &[u8]) {
        match one_doc(file, text) {
            Ok(doc) => {
                if let Err(e) = (Header { file, doc: &doc }).only(&["name"]) {
                    self.errors.push(e);
                }
            }
            Err(e) => self.errors.push(e),
        }
    }
    fn file(&mut self, file: &str, text: &[u8], namespace: &str, own: bool) {
        self.size += text.len();
        if self.size > MAX_TARGET {
            return; // It is refused at the end, and nobody has to read the rest for that.
        }
        let docs = match parse(file, text) {
            Ok(d) => d,
            Err(e) => return self.errors.push(e),
        };
        for doc in docs {
            if let Err(e) = self.object(file, &doc, namespace, own) {
                self.errors.push(e);
            }
        }
    }
    fn object(&mut self, file: &str, doc: &Doc, namespace: &str, own: bool) -> Result<(), FileError> {
        let h = Header { file, doc };
        h.only(&["kind", "name", "spec", "remove", "adopt"])?;
        let (kind, name) = (h.text("kind")?, h.text("name")?);
        if !valid_name(&name) {
            return Err(
                h.err("name", format!("`{name}`: a name has small letters, digits and dashes, at most 63"))
            );
        }
        let spec = match doc.value.get("spec") {
            None | Some(Value::Null) => Value::Map(Map::new()),
            Some(Value::Map(m)) => Value::Map(m.clone()),
            Some(_) => return Err(h.err("spec", "`spec` must be a map")),
        };
        let removed = match doc.value.get("remove") {
            None => false,
            Some(Value::Bool(true)) if own => true,
            Some(_) => return Err(h.err("remove", "`remove: true` belongs into a target only")),
        };
        let adopt = match doc.value.get("adopt") {
            None => None,
            Some(Value::Text(t)) if !t.is_empty() && t.len() <= 2048 => Some(t.clone()),
            Some(_) => {
                return Err(h.err("adopt", "`adopt` is the name that the cloud gave the object, in quotes"));
            }
        };
        let sources: BTreeMap<String, (String, u32)> = doc
            .starts
            .iter()
            .filter(|(p, _)| p[0] == "spec")
            .map(|(p, l)| (p.join("."), (file.to_owned(), *l)))
            .collect();
        let key = (namespace.to_owned(), kind.clone(), name.clone());
        match self.found.get_mut(&key) {
            Some(e) if e.own == own => {
                let what = format!("{kind}/{name} is described twice, first in {}:{}", e.d.file, e.d.line);
                Err(FileError { file: file.into(), line: doc.line, what })
            }
            Some(e) => {
                merge(&mut e.d.spec, spec, "spec", &mut e.d.sources);
                e.d.sources.extend(sources);
                e.own = true;
                if adopt.is_some() {
                    e.d.adopt = adopt;
                }
                e.removed = removed;
                Ok(())
            }
            None if removed => {
                Err(h.err("remove", format!("no package of this target brings {kind}/{name}")))
            }
            None => {
                let d = Desired {
                    namespace: namespace.into(),
                    kind,
                    name,
                    spec,
                    adopt,
                    file: file.into(),
                    line: doc.line,
                    sources,
                };
                self.found.insert(key, Entry { d, own, removed });
                Ok(())
            }
        }
    }
}
/// Maps merge by key, everything else is replaced whole. `null` takes a key away.
fn merge(base: &mut Value, over: Value, at: &str, sources: &mut BTreeMap<String, (String, u32)>) {
    match (base, over) {
        (Value::Map(b), Value::Map(o)) => {
            for (k, v) in o {
                let p = format!("{at}.{k}");
                if v == Value::Null {
                    b.remove(&k);
                } else if let Some(x) = b.get_mut(&k) {
                    merge(x, v, &p, sources);
                } else {
                    b.insert(k, v);
                }
            }
        }
        (b, o) => {
            let inner = format!("{at}.");
            sources.retain(|k, _| !k.starts_with(&inner));
            *b = o;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = "target: 01k9x3m7q2v8r4t6w0y1z5abcd\ninstallation: laptop\nnamespace: /shop\npackages:\n  - from: packages/shop\n";
    fn files(f: &[(&str, &str)]) -> Files {
        f.iter().map(|(a, b)| ((*a).into(), b.as_bytes().to_vec())).collect()
    }
    fn run(f: &[(&str, &str)]) -> Read<Loaded> {
        let f = files(f);
        load("targets/dev", &mut |c| if c.is_none() { Ok(f.clone()) } else { Err("no such commit".into()) })
    }
    fn errors(f: &[(&str, &str)]) -> String {
        match run(f) {
            Read::Broken(e) => e.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n"),
            r => panic!("{r:?}"),
        }
    }
    const SHOP: (&str, &str) = (
        "packages/shop/s.yaml",
        "kind: Service\nname: shop\nspec:\n  copies: 1\n  pod:\n    containers:\n      main: {image: a, command: [x, y]}\n---\nkind: Config\nname: c\n",
    );

    #[test]
    fn merges_and_remembers_lines() {
        let over = "kind: Service\nname: shop\nspec:\n  copies: 3\n  pod:\n    containers:\n      main:\n        command: [z]\n---\nkind: Config\nname: c\nremove: true\n";
        let child = "kind: Namespace\nname: payments\nid: 01k9x3m7q2v8r4t6w0y1z5abce\n";
        let Read::Complete(l) = run(&[
            ("targets/dev/target.yaml", T),
            SHOP,
            ("targets/dev/overrides.yaml", over),
            ("targets/dev/payments/namespace.yaml", child),
            ("targets/dev/payments/a.yaml", "kind: Config\nname: own\n"),
        ]) else {
            panic!()
        };
        assert_eq!(l.objects.len(), 2);
        let s = l.objects.iter().find(|o| o.kind == "Service").unwrap();
        assert_eq!(s.spec.get("copies"), Some(&Value::Int(3)));
        assert_eq!(s.spec.get("pod.containers.main.command.0"), Some(&Value::text("z")));
        assert_eq!(s.spec.get("pod.containers.main.image"), Some(&Value::text("a")));
        assert_eq!(s.source("spec.copies"), ("targets/dev/overrides.yaml", 4));
        assert_eq!(s.source("spec.pod.containers.main.image"), ("packages/shop/s.yaml", 7));
        assert_eq!(l.objects.iter().find(|o| o.kind == "Config").unwrap().namespace, "/shop/payments");
    }
    #[test]
    fn namespaces_in_namespaces() {
        let t = "target: 01k9x3m7q2v8r4t6w0y1z5abcd\ninstallation: t\nnamespace: /shop\n";
        let ns = |name: &str, last: char| {
            format!("kind: Namespace\nname: {name}\nid: 01k9x3m7q2v8r4t6w0y1z5abc{last}\n")
        };
        let (x, db) = (ns("x", 'e'), ns("db", 'f'));
        // `db` sorts before `namespace.yaml`.
        let Read::Complete(l) = run(&[
            ("targets/dev/target.yaml", t),
            ("targets/dev/x/namespace.yaml", &x),
            ("targets/dev/x/db/namespace.yaml", &db),
            ("targets/dev/x/db/c.yaml", "kind: Config\nname: c\nspec: {values: {a: b}}\n"),
        ]) else {
            panic!(
                "{}",
                errors(&[
                    ("targets/dev/target.yaml", t),
                    ("targets/dev/x/namespace.yaml", &x),
                    ("targets/dev/x/db/namespace.yaml", &db)
                ])
            )
        };
        assert!(format!("{l:?}").contains("/shop/x/db"), "{l:?}");
        let same = ns("x", 'f');
        let e = errors(&[
            ("targets/dev/target.yaml", t),
            ("targets/dev/x/namespace.yaml", &x),
            ("targets/dev/y/namespace.yaml", &same),
        ]);
        assert!(e.contains("/shop/x is also the name of"), "{e}");
    }
    #[test]
    fn a_small_file_does_not_need_gigabytes() {
        let deep = format!("a: {}{}{}\n", "[".repeat(36), "1,".repeat(490_000), "]".repeat(36));
        assert!(parse("x.yaml", deep.as_bytes()).unwrap_err().to_string().contains("too many"));
    }
    #[test]
    fn nothing_never_means_delete() {
        assert!(errors(&[]).contains("empty or missing"));
        assert!(errors(&[SHOP]).contains("empty or missing"));
        let bare = T.split("packages").next().unwrap();
        assert!(errors(&[("targets/dev/target.yaml", bare)]).contains("retire: true"));
        assert!(errors(&[("targets/dev/target.yaml", T)]).contains("has no files"));
        assert!(matches!(load("t", &mut |_| Err("disk".into())), Read::Unreadable(_)));
        let pinned = T.replace(
            "packages/shop\n",
            "packages/shop\n    commit: \"a1b2c3d4e5f60718293a4b5c6d7e8f9012345678\"\n",
        );
        assert!(matches!(run(&[("targets/dev/target.yaml", &pinned), SHOP]), Read::Unreadable(_)));
    }
    #[test]
    fn an_account_is_only_read_unless_somebody_says_manage() {
        let with = |a: &str| format!("{T}aws:\n{a}");
        let good = with("  account: \"123456789012\"\n  region: eu-north-1\n");
        let x = ("targets/dev/x.yaml", "kind: A\nname: x\nadopt: vpc-1\n");
        let Read::Complete(l) = run(&[("targets/dev/target.yaml", &good), SHOP, x]) else { panic!() };
        let a = l.target.account.unwrap();
        assert!(!a.manage && !a.correct && a.region == "eu-north-1");
        assert_eq!(l.objects.iter().find(|o| o.kind == "A").unwrap().adopt.as_deref(), Some("vpc-1"));
        for (text, want) in [
            ("  account: 123456789012\n  region: eu-north-1\n", "12 digits in quotes"),
            ("  account: \"123456789012\"\n", "`region` is a name"),
            ("  account: \"123456789012\"\n  region: eu-north-1\n  manage: yes\n", "true or false"),
            ("  account: \"123456789012\"\n  region: eu-north-1\n  drift: correct\n", "needs `manage: true`"),
            ("  account: \"123456789012\"\n  region: eu-north-1\n  rigion: x\n", "target.yaml:9: `rigion`"),
        ] {
            let e = errors(&[("targets/dev/target.yaml", &with(text)), SHOP]);
            assert!(e.contains(want), "{want} not in {e}");
        }
    }
    #[test]
    fn mistakes_have_a_line() {
        for (text, want) in [
            ("kind: A\nname: x\nspec: {a: 1, a: 2}\n", "x.yaml:3: `a` is written twice"),
            ("kind: A\nname: X\n", "small letters"),
            ("kind: A\nname: x\nspce: {}\n", "x.yaml:3: `spce` is not known"),
            ("kind: &a A\nname: x\n", "anchors"),
            ("kind: A\nname: *a\n", "x.yaml:2"),
            ("kind: A\nname: x\nremove: true\n", "no package of this target brings A/x"),
            ("kind: A\nname: x\n---\nkind: A\nname: x\n", "described twice"),
            ("kind: A\nname: x\nadopt: 12\n", "`adopt` is the name"),
            ("kind: A\n  name: x\n", "not valid YAML"),
        ] {
            let e = errors(&[("targets/dev/target.yaml", T), SHOP, ("targets/dev/x.yaml", text)]);
            assert!(e.contains(want), "{want} not in {e}");
        }
        let e =
            errors(&[("targets/dev/target.yaml", T), SHOP, ("targets/dev/sub/a.yaml", "kind: A\nname: a\n")]);
        assert!(e.contains("needs a namespace.yaml"), "{e}");
    }
}
