//! From files to the complete list of objects that a target wants.
//!
//! Reading ends in one of three ways. Only `Complete` may lead to a change.
use crate::{
    parameters::{Given, Set, Values},
    yaml::{Doc, FileError, parse},
};
use kermanich_model::{Id, Value, definition::nearest, value::Map};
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
    /// Parameters of the package that went into values, by the same paths.
    pub given: BTreeMap<String, Vec<Given>>,
}
impl Desired {
    /// Parameters in a value, in something inside of it, or in the list that it belongs to.
    pub fn given_at(&self, path: &str) -> Vec<&Given> {
        let below = |a: &str, b: &str| a.strip_prefix(b).is_some_and(|r| r.is_empty() || r.starts_with('.'));
        let mut all: Vec<&Given> =
            self.given.iter().filter(|(p, _)| below(p, path) || below(path, p)).flat_map(|x| x.1).collect();
        all.sort();
        all.dedup();
        all
    }
    /// Where the parameters in a value were set, for behind a place: `, domain set in targets/live/target.yaml:6`.
    pub fn set_in(&self, path: &str) -> String {
        let all = self.given_at(path);
        let one = |g: &&Given| format!(", {} set in {}:{}", g.name, g.file, g.line);
        let more = if all.len() > 3 { format!(", and {} more", all.len() - 3) } else { String::new() };
        all.iter().take(3).map(one).collect::<String>() + &more
    }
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

/// What kind of mistake it is. The words are fixed: `kermanich check --json` shows them.
pub mod rule {
    /// The file is no YAML, or uses a part of YAML that is not allowed.
    pub const SYNTAX: &str = "syntax";
    /// `target.yaml`, `namespace.yaml`, `package.yaml`, or a folder.
    pub const FOLDER: &str = "folder";
    /// What stands around the `spec` of an object.
    pub const OBJECT: &str = "object";
}
/// Everything that could be read, together with everything that is wrong. For somebody who looks at files.
/// Nothing may be applied from it: that takes `load`.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub target: Option<Target>,
    pub namespaces: Vec<(String, Id)>,
    pub objects: Vec<Desired>,
    /// Each with a word of `rule`.
    pub errors: Vec<(&'static str, FileError)>,
    /// A `null` that takes nothing away, because its key is not in the package. Files that did this before are
    /// still applied, so it is no error. The same for a parameter that nothing uses, and for one that stands in
    /// an object of the target, where it is only text.
    pub idle: Vec<FileError>,
    /// Parameters without a value. Their names still stand in the objects, at the paths in `Desired::given`.
    pub open: Vec<String>,
    /// Something could not be read, so an object that is not here may exist all the same.
    pub partly: bool,
    /// A commit that cannot be had.
    pub unreadable: Option<String>,
}

/// `files(None)` gives the files of the commit being read, `files(Some(commit))` those of a pin.
pub fn load(folder: &str, files: &mut dyn FnMut(Option<&str>) -> Result<Files, String>) -> Read<Loaded> {
    let s = look(folder, files);
    if let Some(e) = s.unreadable {
        return Read::Unreadable(e);
    }
    match s.target {
        Some(target) if s.errors.is_empty() && !s.partly => {
            Read::Complete(Loaded { target, namespaces: s.namespaces, objects: s.objects })
        }
        _ => {
            let mut e: Vec<FileError> = s.errors.into_iter().map(|e| e.1).collect();
            e.sort();
            e.dedup();
            Read::Broken(e)
        }
    }
}
/// The same, and goes on after a mistake.
pub fn look(folder: &str, files: &mut dyn FnMut(Option<&str>) -> Result<Files, String>) -> Seen {
    let folder = folder.trim_matches('/');
    let here = match files(None) {
        Ok(f) => f,
        Err(e) => return Seen { unreadable: Some(e), partly: true, ..Seen::default() },
    };
    let mut l = Loader::default();
    let inside = under(&here, folder);
    let target_file = format!("{folder}/target.yaml");
    let Some(text) = here.get(&target_file) else {
        // An empty or missing folder says nothing. It never means "delete everything".
        let what = if inside.is_empty() { "the folder is empty or missing" } else { "is missing" };
        l.fail(&target_file, 0, what);
        return Seen { errors: l.errors, partly: true, ..Seen::default() };
    };
    let mut unreadable = None;
    let (target, packages) = match target_of(&target_file, text) {
        Ok((t, p)) => (Some(t), p),
        Err(e) => {
            // Nobody knows which packages belong to it. The other files can be looked at.
            l.partly = true;
            l.errors.push((rule::FOLDER, e));
            (None, vec![])
        }
    };
    let home = target.as_ref().map_or("/", |t| t.namespace.as_str()).to_owned();

    for Taken { from, commit, line, set: values } in packages {
        let other;
        let set = match &commit {
            None => &here,
            Some(c) => match files(Some(c)) {
                Ok(f) => {
                    other = f;
                    &other
                }
                Err(e) => {
                    unreadable.get_or_insert(format!("{target_file}:{line}: {e}"));
                    l.partly = true;
                    continue;
                }
            },
        };
        let found = under(set, &from);
        if found.is_empty() {
            l.fail(&target_file, line, format!("the package `{from}` has no files at this commit"));
        }
        l.package(&from, &found, &home, Some((&target_file, line, values)));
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
                    home.clone()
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
            Err(e) => {
                l.partly = true;
                l.errors.push((rule::FOLDER, e));
            }
        }
    }
    for (name, text) in &inside {
        let (dir, base) = name.rsplit_once('/').unwrap_or(("", name));
        if *name == target_file || base == "namespace.yaml" || !is_yaml(name) {
            continue;
        }
        if dir == folder {
            l.file(name, text, &home, None);
        } else if let Some((ns, _)) = namespaces.get(dir) {
            let ns = ns.clone();
            l.file(name, text, &ns, None);
        } else {
            l.partly = true;
            if !here.contains_key(&format!("{dir}/namespace.yaml")) {
                l.fail(name, 0, format!("`{dir}` needs a namespace.yaml with its own ID"));
            }
        }
    }
    let mut ids: Vec<&Id> = namespaces.values().map(|x| &x.1).chain(target.iter().map(|t| &t.id)).collect();
    ids.sort();
    if let Some(w) = ids.windows(2).find(|w| w[0] == w[1]) {
        l.fail(&target_file, 0, format!("the ID {} is used twice in this target", w[0]));
    }
    if l.size > MAX_TARGET {
        l.fail(&target_file, 0, "the files of this target are larger than 10 MiB");
    }
    let open = l.open();
    let objects: Vec<Desired> = l.found.into_values().filter(|f| !f.removed).map(|f| f.d).collect();
    if objects.is_empty() && l.errors.is_empty() && unreadable.is_none() && target.iter().any(|t| !t.retire) {
        let what = "this target describes no objects. To delete everything write `retire: true`";
        l.errors.push((rule::FOLDER, FileError { file: target_file, line: 0, what: what.into() }));
    }
    l.errors.sort_by(|a, b| a.1.cmp(&b.1));
    l.errors.dedup();
    Seen {
        target,
        namespaces: namespaces.into_values().collect(),
        objects,
        errors: l.errors,
        idle: l.idle,
        open,
        partly: l.partly,
        unreadable,
    }
}
/// The objects of a package alone, which is not complete before a target takes it. Parameters have their defaults.
pub fn look_at_package(folder: &str, files: &Files) -> Seen {
    let folder = folder.trim_matches('/');
    let mut l = Loader::default();
    l.package(folder, &under(files, folder), "/", None);
    let open = l.open();
    let objects = l.found.into_values().map(|f| f.d).collect();
    Seen { objects, errors: l.errors, idle: l.idle, open, partly: true, ..Seen::default() }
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
        self.unknown(keys).into_iter().next().map_or(Ok(()), Err)
    }
    fn unknown(&self, keys: &[&str]) -> Vec<FileError> {
        let Some(m) = self.doc.value.as_map() else { return vec![self.err("", "must be a map")] };
        let known: Vec<String> = keys.iter().map(|k| (*k).to_owned()).collect();
        let one = |k: &String| {
            let more = match (k.as_str(), nearest(k, known.iter())) {
                ("apiVersion" | "metadata", _) if keys.contains(&"spec") => {
                    ". An object has `kind`, `name` and `spec`. Its namespace comes from the folder".into()
                }
                (_, Some(n)) if !m.contains_key(n) => format!(". Did you mean `{n}`?"),
                _ => String::new(),
            };
            self.err(k, format!("`{k}` is not known here{more}"))
        };
        m.keys().filter(|k| !keys.contains(&k.as_str())).map(one).collect()
    }
}
pub fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 63
        && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !n.starts_with('-')
        && !n.ends_with('-')
}

/// A package as a target takes it.
struct Taken {
    from: String,
    commit: Option<String>,
    line: u32,
    set: Set,
}
fn target_of(file: &str, text: &[u8]) -> Result<(Target, Vec<Taken>), FileError> {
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
                if m.keys().any(|k| !["from", "commit", "parameters"].contains(&k.as_str())) {
                    return Err(bad("a package has only `from`, `commit` and `parameters`"));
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
                let mut set = Set::new();
                match p.get("parameters") {
                    None => {}
                    Some(Value::Map(m)) => {
                        for (k, v) in m {
                            let at = ["packages", &i.to_string(), "parameters", k].map(str::to_owned);
                            set.insert(k.clone(), (v.clone(), doc.line_of(&at)));
                        }
                    }
                    Some(_) => return Err(bad("`parameters` is a map from a name to its value")),
                }
                packages.push(Taken { from: from.to_owned(), commit, line, set });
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
    /// Which of `Loader::values`, where a package brought it.
    package: Option<usize>,
    /// Already written in the target itself, so a second one is a mistake.
    own: bool,
    removed: bool,
}
#[derive(Default)]
struct Loader {
    /// One for each package.
    values: Vec<Values>,
    errors: Vec<(&'static str, FileError)>,
    idle: Vec<FileError>,
    found: BTreeMap<(String, String, String), Entry>,
    size: usize,
    partly: bool,
}
impl Loader {
    fn fail(&mut self, file: &str, line: u32, what: impl Into<String>) {
        self.errors.push((rule::FOLDER, FileError { file: file.into(), line, what: what.into() }));
    }
    fn open(&self) -> Vec<String> {
        self.values.iter().flat_map(Values::open).cloned().collect()
    }
    /// `taken`: file and line of the target that takes it, and the parameters that it sets.
    fn package(
        &mut self,
        folder: &str,
        found: &[(String, &Vec<u8>)],
        namespace: &str,
        taken: Option<(&str, u32, Set)>,
    ) {
        // Before the objects, whatever their files are called.
        let head = format!("{folder}/package.yaml");
        let mut values = Values::default();
        let mut bad = vec![];
        if let Some((_, text)) = found.iter().find(|f| f.0 == head) {
            match one_doc(&head, text) {
                Ok(doc) => {
                    bad = Header { file: &head, doc: &doc }.unknown(&["name", "parameters"]);
                    values = Values::declared(&head, &doc, &mut bad);
                }
                Err(e) => {
                    values = Values::unknown();
                    bad.push(e);
                }
            }
        }
        if let Some((file, line, set)) = taken {
            values.set(folder, file, line, set, &mut bad);
        }
        self.errors.extend(bad.into_iter().map(|e| (rule::FOLDER, e)));
        self.values.push(values);
        let (n, before) = (self.values.len() - 1, self.errors.len());
        for (name, text) in found.iter().filter(|f| f.0 != head) {
            if name[folder.len() + 1..].contains('/') {
                self.fail(name, 0, "packages have no folders inside");
            } else if is_yaml(name) {
                self.file(name, text, namespace, Some(n));
            }
        }
        // A file that cannot be read may use them.
        if self.errors.len() == before {
            self.idle.extend(self.values[n].unused());
        }
    }
    /// `package`: which of `values`. Without it the file belongs to the target itself.
    fn file(&mut self, file: &str, text: &[u8], namespace: &str, package: Option<usize>) {
        self.size += text.len();
        if self.size > MAX_TARGET {
            self.partly = true;
            return; // It is refused at the end, and nobody has to read the rest for that.
        }
        let docs = match parse(file, text) {
            Ok(d) => d,
            Err(mut e) => {
                self.partly = true;
                if let Some(n) = package {
                    e.what += &self.values[n].quotes(text, e.line);
                }
                return self.errors.push((rule::SYNTAX, e));
            }
        };
        for mut doc in docs {
            let (mut bad, mut wrong, mut given) = (vec![], vec![], BTreeMap::new());
            if let Some(n) = package {
                let before = MAX_TARGET - self.size;
                let mut room = before;
                given = self.values[n].fill(file, &mut doc, &mut room, &mut wrong);
                // Used up means that something did not go in.
                self.size += if room == 0 { before + 1 } else { before - room };
                if self.size > MAX_TARGET {
                    self.partly = true;
                    return;
                }
            }
            if let Err(e) = self.object(file, &doc, namespace, package, given, &mut bad) {
                bad.push(e);
            }
            // `{name}` in a wrong place is no name with wrong letters as well.
            bad.retain(|b| !wrong.iter().any(|w| w.line == b.line));
            self.errors.extend(wrong.into_iter().chain(bad).map(|e| (rule::OBJECT, e)));
        }
    }
    /// Mistakes after which the object is still one go into `bad`.
    fn object(
        &mut self,
        file: &str,
        doc: &Doc,
        namespace: &str,
        package: Option<usize>,
        given: BTreeMap<String, Vec<Given>>,
        bad: &mut Vec<FileError>,
    ) -> Result<(), FileError> {
        let own = package.is_none();
        let h = Header { file, doc };
        *bad = h.unknown(&["kind", "name", "spec", "remove", "adopt"]);
        if doc.value.as_map().is_none() {
            return Ok(());
        }
        let (kind, name) = match (h.text("kind"), h.text("name")) {
            (Ok(k), Ok(n)) => (k, n),
            (Err(k), Err(n)) => {
                bad.push(k);
                return Err(n);
            }
            (Err(e), _) | (_, Err(e)) => return Err(e),
        };
        if !valid_name(&name) {
            bad.push(
                h.err("name", format!("`{name}`: a name has small letters, digits and dashes, at most 63")),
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
                let mentioned = e.package.and_then(|n| self.values[n].mentioned(&spec, "spec"));
                if let Some((path, name)) = mentioned {
                    let what = format!(
                        "{kind}/{name_}: `{{{name}}}` is only text here. A parameter counts in the files of its package: write the value",
                        name_ = e.d.name
                    );
                    let line = doc.line_of_text(&path);
                    self.idle.push(FileError { file: file.into(), line, what });
                }
                let mut idle = vec![];
                merge(&mut e.d.spec, spec, "spec", &mut e.d.sources, &mut e.d.given, &mut idle);
                for (path, meant) in idle {
                    let meant = meant.map(|m| format!(" Did you mean `{m}`?")).unwrap_or_default();
                    let short = path.strip_prefix("spec.").unwrap_or(&path);
                    let what = format!(
                        "{kind}/{name}: `{short}: null` takes nothing away, because the package has no such key.{meant}"
                    );
                    let line = sources.get(&path).map_or(doc.line, |s| s.1);
                    self.idle.push(FileError { file: file.into(), line, what });
                }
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
                    given,
                };
                self.found.insert(key, Entry { d, package, own, removed });
                Ok(())
            }
        }
    }
}
/// Maps merge by key, everything else is replaced whole. `null` takes a key away. `idle`: where there was none,
/// and which one was probably meant.
fn merge(
    base: &mut Value,
    over: Value,
    at: &str,
    sources: &mut BTreeMap<String, (String, u32)>,
    given: &mut BTreeMap<String, Vec<Given>>,
    idle: &mut Vec<(String, Option<String>)>,
) {
    match (base, over) {
        (Value::Map(b), Value::Map(o)) => {
            for (k, v) in o {
                let p = format!("{at}.{k}");
                if v == Value::Null {
                    let inner = format!("{p}.");
                    given.retain(|k, _| *k != p && !k.starts_with(&inner));
                    if b.remove(&k).is_none() {
                        idle.push((p, nearest(&k, b.keys()).cloned()));
                    }
                } else if let Some(x) = b.get_mut(&k) {
                    merge(x, v, &p, sources, given, idle);
                } else {
                    b.insert(k, v);
                }
            }
        }
        (b, o) => {
            let inner = format!("{at}.");
            sources.retain(|k, _| !k.starts_with(&inner));
            given.retain(|k, _| k != at && !k.starts_with(&inner));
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

    /// Whoever checks files hears of every mistake at once, and `load` gives nothing of it away.
    #[test]
    fn looks_on_after_a_mistake() {
        let f = files(&[
            ("t/target.yaml", &T.replace("packages:\n  - from: packages/shop\n", "")),
            ("t/a.yaml", "kind: Config\nnaem: a\n---\nkind: Config\nname: B_\nsepc: {}\n"),
            ("t/b.yaml", "a: [\n"),
            ("t/c.yaml", "apiVersion: v1\nkind: Config\nname: c\nspec: {empty: true}\n"),
        ]);
        let s = look("t", &mut |_| Ok(f.clone()));
        let text: Vec<String> = s.errors.iter().map(|(r, e)| format!("{r} {e}")).collect();
        let text = text.join("\n");
        for want in [
            "object t/a.yaml:2: `naem` is not known here. Did you mean `name`?",
            "object t/a.yaml:1: `name` is missing",
            "object t/a.yaml:5: `B_`: a name has",
            "object t/a.yaml:6: `sepc` is not known here. Did you mean `spec`?",
            "syntax t/b.yaml:",
            "object t/c.yaml:1: `apiVersion` is not known here. An object has",
        ] {
            assert!(text.contains(want), "{want} not in\n{text}");
        }
        assert!(s.partly && s.objects.iter().any(|o| o.name == "c"));
        let Read::Broken(e) = load("t", &mut |_| Ok(f.clone())) else { panic!() };
        assert_eq!(e.len(), s.errors.len());
        // A target that cannot be read does not hide what is wrong elsewhere.
        let mut g = f.clone();
        g.insert("t/target.yaml".into(), "target: x\n".into());
        let more = look("t", &mut |_| Ok(g.clone()));
        assert!(more.target.is_none() && more.errors.len() == s.errors.len() + 1, "{more:?}");
    }
}
