//! Typed view of `pod` and `uses`, and the checks that a definition cannot express.
use kermanich_model::{Problem, Value, units};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pod {
    pub containers: BTreeMap<String, Container>,
    #[serde(default)]
    pub identity: Identity,
    /// `Secret/ghcr`: logins for the private registries of its images.
    #[serde(default)]
    pub logins: Vec<String>,
    /// `amd64`, `arm64`. Empty: nobody has said for which ones its images exist.
    #[serde(default)]
    pub processors: Vec<String>,
}
/// The processors for which our own image of PostgreSQL exists: what the engine asks for, and what a plan looks for.
pub const POSTGRES_RUNS_ON: &[&str] = &["amd64"];
/// Who the copies are for others.
#[derive(Clone, Debug, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Identity {
    /// `Identity/billing` of the same namespace. Default: the workload itself.
    #[serde(rename = "as")]
    pub acts_as: Option<String>,
    /// `tls.crt`, `tls.key` and `ca.crt` in `/run/identity`, renewed there.
    #[serde(default)]
    pub certificate: bool,
    /// Signed statements who it is, for parties that kermanich does not know. Renewed in their files.
    #[serde(default)]
    pub tokens: Vec<Token>,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Token {
    /// Whoever checks it accepts only tokens that name them, such as `sts.amazonaws.com`.
    pub audience: String,
    /// A name in `/run/identity`.
    pub file: String,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Container {
    #[serde(default)]
    pub role: Role,
    #[serde(default)]
    pub after: Vec<String>,
    pub image: String,
    pub command: Option<Vec<String>>,
    pub args: Option<Vec<String>>,
    pub workdir: Option<String>,
    pub user: Option<User>,
    #[serde(default)]
    pub env: BTreeMap<String, Env>,
    #[serde(default)]
    pub files: BTreeMap<String, File>,
    #[serde(default)]
    pub ports: BTreeMap<String, PortNumber>,
    #[serde(default)]
    pub scratch: BTreeMap<String, Scratch>,
    #[serde(default)]
    pub resources: Resources,
    #[serde(default)]
    pub checks: Checks,
    #[serde(default)]
    pub stop: Stop,
    #[serde(default)]
    pub relax: Vec<Relax>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    Setup,
    Sidecar,
    #[default]
    Main,
}
/// `10001`, `"10001"` or `"10001:10001"`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum User {
    Id(u32),
    Both(String),
}
impl User {
    pub fn ids(&self) -> Option<(u32, u32)> {
        match self {
            User::Id(u) => Some((*u, *u)),
            User::Both(s) => {
                let (u, g) = s.split_once(':').unwrap_or((s, s));
                Some((u.parse().ok()?, g.parse().ok()?))
            }
        }
    }
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Env {
    Text(String),
    Bool(bool),
    Int(i64),
    From(From),
    Own(Own),
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct From {
    /// `Postgres/orders`
    pub from: String,
    pub key: String,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Own {
    /// `name`, `address`, `node`, `cpu`, `memory`
    #[serde(rename = "self")]
    pub own: String,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub data: Option<PlainData>,
    pub text: Option<String>,
}
/// Any plain data. Kept as JSON only inside this view.
pub type PlainData = serde_json_value::Value;
mod serde_json_value {
    use serde::{Deserialize, Deserializer};
    /// Typed content of a file.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Value(pub kermanich_model::Value);
    impl<'de> Deserialize<'de> for Value {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Value, D::Error> {
            super::any(d).map(Value)
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum PortNumber {
    Tcp(u16),
    Full { port: u16, udp: bool },
}
impl PortNumber {
    pub fn parts(self) -> (u16, bool) {
        match self {
            PortNumber::Tcp(p) => (p, false),
            PortNumber::Full { port, udp } => (port, udp),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Scratch {
    pub name: Option<String>,
    pub size: Option<String>,
    pub memory: bool,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct Resources {
    pub cpu: Amount,
    pub memory: Amount,
    pub cpu_max: Option<Amount>,
    pub processes: u32,
}
impl Default for Resources {
    fn default() -> Self {
        let t = |s: &str| Amount::Text(s.into());
        Resources { cpu: t("100m"), memory: t("128Mi"), cpu_max: None, processes: 1024 }
    }
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Amount {
    Number(u64),
    Text(String),
}
impl Amount {
    fn text(&self) -> String {
        match self {
            Amount::Number(n) => n.to_string(),
            Amount::Text(s) => s.clone(),
        }
    }
    pub fn cpu_milli(&self) -> Option<u64> {
        units::cpu(&self.text())
    }
    pub fn bytes(&self) -> Option<u64> {
        units::size(&self.text())
    }
}
#[derive(Clone, Debug, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Checks {
    pub started: Option<Check>,
    pub ready: Option<Check>,
    pub stuck: Option<Check>,
}
#[derive(Clone, Debug, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Check {
    /// A path, such as `/ready`.
    pub http: Option<String>,
    pub tcp: bool,
    pub exec: Option<Vec<String>>,
    /// Name of a port. Default: the only one.
    pub port: Option<String>,
    pub every: Option<String>,
    pub timeout: Option<String>,
    pub failures: Option<u32>,
    pub within: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Stop {
    pub grace: Option<String>,
    pub signal: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Relax {
    /// `root-user` or `writable-root`
    pub allow: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Use {
    /// `Postgres/orders`
    #[serde(rename = "ref")]
    pub to: String,
    /// Prefix for variables: `DB` gives `DB_HOST`.
    #[serde(rename = "as")]
    pub prefix: Option<String>,
    /// Folder for files.
    pub at: Option<String>,
    pub access: Option<String>,
    pub only: Option<Vec<String>>,
    /// Container that gets it. Default: all of them.
    pub container: Option<String>,
    #[serde(default, rename = "readOnly")]
    pub read_only: bool,
}

fn any<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Value, D::Error> {
    struct V;
    impl<'de> serde::de::Visitor<'de> for V {
        type Value = Value;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("plain data")
        }
        fn visit_bool<E>(self, b: bool) -> Result<Value, E> {
            Ok(Value::Bool(b))
        }
        fn visit_i64<E>(self, i: i64) -> Result<Value, E> {
            Ok(Value::Int(i))
        }
        fn visit_u64<E: serde::de::Error>(self, i: u64) -> Result<Value, E> {
            i64::try_from(i).map(Value::Int).map_err(|_| E::custom("the number is too large"))
        }
        fn visit_str<E>(self, s: &str) -> Result<Value, E> {
            Ok(Value::text(s))
        }
        fn visit_unit<E>(self) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
            let mut l = Vec::new();
            while let Some(serde_json_value::Value(v)) = a.next_element()? {
                l.push(v);
            }
            Ok(Value::List(l))
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
            let mut m = BTreeMap::new();
            while let Some((k, serde_json_value::Value(v))) = a.next_entry()? {
                m.insert(k, v);
            }
            Ok(Value::Map(m))
        }
    }
    d.deserialize_any(V)
}

/// Fields of later builds, so that the message can say when they come.
const LATER: [(&str, u32); 9] = [
    ("checks.ready.grpc", 2),
    ("stop.before", 2),
    ("priority", 4),
    ("host", 4),
    ("resources.network", 4),
    ("resources.devices", 5),
    ("resources.disk", 4),
    ("isolation", 5),
    ("resize", 4),
];

/// Reads and checks `spec.pod` and `spec.uses`.
pub fn read(spec: &Value) -> Result<(Pod, Vec<Use>), Vec<Problem>> {
    let mut bad: Vec<Problem> = Vec::new();
    let empty = Value::Null;
    let raw = spec.get("pod").unwrap_or(&empty);
    let containers = raw.get("containers").and_then(Value::as_map);
    for (field, build) in LATER {
        let inside = containers.into_iter().flatten().filter(|(_, c)| c.get(field).is_some());
        let mut places: Vec<String> =
            inside.map(|(c, _)| format!("spec.pod.containers.{c}.{field}")).collect();
        if raw.get(field).is_some() {
            places.push(format!("spec.pod.{field}"));
        }
        let what = format!("is not supported yet. It comes with build {build}");
        bad.extend(places.into_iter().map(|path| Problem { path, what: what.clone() }));
    }
    let pod: Option<Pod> = match raw.parse() {
        Ok(p) => Some(p),
        Err(e) => {
            mistakes("Pod", raw, "spec.pod", &e.to_string(), &mut bad);
            None
        }
    };
    let uses: Vec<Use> = match spec.get("uses") {
        None => vec![],
        Some(u) => u.parse().unwrap_or_else(|e| {
            let before = bad.len();
            for (i, x) in u.as_list().unwrap_or_default().iter().enumerate() {
                if x.parse::<Use>().is_err() {
                    mistakes("Uses", x, &format!("spec.uses.{i}"), &e.to_string(), &mut bad);
                }
            }
            if bad.len() == before {
                bad.push(Problem { path: "spec.uses".into(), what: format!("is a list: {e}") });
            }
            vec![]
        }),
    };
    if let Some(pod) = &pod {
        check_pod(pod, &uses, &mut |path: &str, what| bad.push(Problem { path: path.into(), what }));
    }
    match pod {
        Some(p) if bad.is_empty() => Ok((p, uses)),
        _ => Err(bad),
    }
}
/// Says where in a value of the type `any` the mistakes are. The reader stops at the first one and does not
/// know its place, the description finds them all. What it does not find is told in the reader's words.
pub(crate) fn mistakes(part: &str, v: &Value, at: &str, read: &str, bad: &mut Vec<Problem>) {
    // These are named already, with the build that brings them.
    let known = |p: &Problem| bad.iter().any(|b| b.path == p.path);
    let found: Vec<Problem> = described(part, v, at).into_iter().filter(|p| !known(p)).collect();
    if found.is_empty() && bad.is_empty() {
        bad.push(Problem { path: at.into(), what: format!("cannot be read: {read}") });
    }
    bad.extend(found);
}
/// Everything in which a value differs from its description.
fn described(part: &str, v: &Value, at: &str) -> Vec<Problem> {
    let mut out = crate::parts()[part].spec.problems(v, at);
    // The one part that stands inside of another one.
    for (c, x) in v.get("containers").and_then(Value::as_map).into_iter().flatten() {
        for (k, x) in x.get("checks").and_then(Value::as_map).into_iter().flatten() {
            if ["started", "ready", "stuck"].contains(&k.as_str()) {
                out.extend(
                    crate::parts()["Check"].spec.problems(x, &format!("{at}.containers.{c}.checks.{k}")),
                );
            }
        }
    }
    nothing(v, at, &mut out);
    out
}
/// `checks:` with nothing behind it. In other places that is an empty map, and here the reader wants one.
fn nothing(v: &Value, at: &str, out: &mut Vec<Problem>) {
    match v {
        Value::Null if !out.iter().any(|p| p.path == at) => {
            out.push(Problem {
                path: at.into(),
                what: "is empty. Leave it out, or write what belongs there".into(),
            });
        }
        Value::Map(m) => {
            m.iter().filter(|(k, _)| *k != "data").for_each(|(k, x)| nothing(x, &format!("{at}.{k}"), out))
        }
        Value::List(l) => l.iter().enumerate().for_each(|(i, x)| nothing(x, &format!("{at}.{i}"), out)),
        _ => {}
    }
}
/// What the reader takes, although it means nothing: a field that it passes over, a word that only the
/// machine would refuse, a name with nothing behind it. A warning for whoever writes the file. No mistake,
/// because files from before have to go on working.
pub fn unread(spec: &Value) -> Vec<Problem> {
    let mut out = vec![];
    if let Some(p) = spec.get("pod") {
        out.extend(described("Pod", p, "spec.pod"));
    }
    for (i, u) in spec.get("uses").and_then(Value::as_list).unwrap_or_default().iter().enumerate() {
        out.extend(described("Uses", u, &format!("spec.uses.{i}")));
    }
    out
}

fn check_pod(pod: &Pod, uses: &[Use], no: &mut impl FnMut(&str, String)) {
    if let Some(a) = &pod.identity.acts_as
        && !a.strip_prefix("Identity/").is_some_and(kermanich_file::load::valid_name)
    {
        no("spec.pod.identity.as", "names an `Identity/<name>` of the same namespace".into());
    }
    let tokens = &pod.identity.tokens;
    if tokens.len() > 10 {
        no("spec.pod.identity.tokens", "has more than 10 tokens".into());
    }
    let mut names = BTreeSet::from(["tls.crt", "tls.key", "ca.crt"]);
    for (i, t) in tokens.iter().enumerate() {
        let plain = |b: u8| b.is_ascii_alphanumeric() || b"._-".contains(&b);
        let f = t.file.as_str();
        if f.is_empty() || f.len() > 100 || f.starts_with('.') || !f.bytes().all(plain) {
            let text = "a name in /run/identity: letters, digits, `.`, `_` and `-`, and no `.` at the start";
            no(&format!("spec.pod.identity.tokens.{i}.file"), text.into());
        } else if !names.insert(f) {
            no(&format!("spec.pod.identity.tokens.{i}.file"), format!("`{f}` is there twice"));
        }
        if t.audience.is_empty()
            || t.audience.len() > 255
            || !t.audience.bytes().all(|b| b.is_ascii_graphic())
        {
            let text = "1 to 255 visible ASCII characters, exactly as the other side expects them";
            no(&format!("spec.pod.identity.tokens.{i}.audience"), text.into());
        }
    }
    let mut seen = BTreeSet::new();
    for (i, l) in pod.logins.iter().enumerate() {
        let name = l.strip_prefix("Secret/").is_some_and(kermanich_file::load::valid_name);
        if !name || !seen.insert(l) {
            no(&format!("spec.pod.logins.{i}"), "names a `Secret/<name>` of the same namespace, once".into());
        }
    }
    let mains = pod.containers.values().filter(|c| c.role == Role::Main).count();
    if mains != 1 {
        no("spec.pod.containers", format!("needs exactly one main container, found {mains}"));
    }
    if pod.containers.len() > 20 {
        no("spec.pod.containers", "has more than 20 containers".into());
    }
    for (name, c) in &pod.containers {
        let at = format!("spec.pod.containers.{name}");
        if !kermanich_file::load::valid_name(name) {
            no(&at, "a name has small letters, digits and dashes".into());
        }
        let digest = c.image.rsplit_once("@sha256:").map(|x| x.1);
        if !digest.is_some_and(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit())) {
            no(
                &format!("{at}.image"),
                "needs a digest: name@sha256:… with 64 characters. A tag can change".into(),
            );
        }
        // `kermanich init` writes it when it knows no image.
        if digest.is_some_and(|d| d.bytes().all(|b| b == b'0')) {
            no(&format!("{at}.image"), "names no image yet: these zeros keep the place for yours".into());
        }
        for a in &c.after {
            match pod.containers.get(a) {
                Some(x) if x.role != Role::Main && a != name => {}
                _ => no(&format!("{at}.after"), format!("`{a}` is not a setup or sidecar container")),
            }
        }
        if c.user.as_ref().is_some_and(|u| u.ids().is_none()) {
            no(&format!("{at}.user"), "is a number such as 10001, or \"user:group\" as numbers".into());
        }
        for (what, ok) in [
            ("cpu", c.resources.cpu.cpu_milli().is_some_and(|n| n > 0)),
            ("memory", c.resources.memory.bytes().is_some_and(|n| n >= 4 << 20)),
            ("cpuMax", c.resources.cpu_max.as_ref().is_none_or(|a| a.cpu_milli().is_some_and(|n| n > 0))),
            ("processes", c.resources.processes > 0),
        ] {
            if !ok {
                no(&format!("{at}.resources.{what}"), "is not a usable amount".into());
            }
        }
        let mut seen = BTreeSet::new();
        for (p, n) in &c.ports {
            if !seen.insert(n.parts()) || n.parts().0 == 0 {
                no(&format!("{at}.ports.{p}"), "is zero or the same port twice".into());
            }
        }
        for (what, k) in
            [("started", &c.checks.started), ("ready", &c.checks.ready), ("stuck", &c.checks.stuck)]
        {
            let Some(k) = k else { continue };
            let at = format!("{at}.checks.{what}");
            if usize::from(k.http.is_some()) + usize::from(k.tcp) + usize::from(k.exec.is_some()) != 1 {
                no(&at, "needs exactly one of http, tcp and exec".into());
            }
            if k.exec.is_none() {
                match &k.port {
                    Some(p) if !c.ports.contains_key(p) => {
                        no(&at, format!("`{p}` is not a port of this container"))
                    }
                    None if c.ports.len() != 1 => {
                        no(&at, "needs `port`, because there is not exactly one".into())
                    }
                    _ => {}
                }
            }
            if [&k.every, &k.timeout, &k.within].into_iter().flatten().any(|d| units::duration(d).is_none()) {
                no(&at, "has a time that is not like 30s".into());
            }
        }
        if c.stop.grace.as_ref().is_some_and(|g| units::duration(g).is_none_or(|d| d > 3_600_000)) {
            no(&format!("{at}.stop.grace"), "is a time of at most 1h".into());
        }
        for (path, s) in &c.scratch {
            absolute(&at, path, no);
            if s.name.as_ref().is_some_and(|n| !kermanich_file::load::valid_name(n)) {
                no(&format!("{at}.scratch.{path}"), "has a name that is not like `shared-cache`".into());
            }
            if s.size.as_ref().is_some_and(|s| units::size(s).is_none()) {
                no(&format!("{at}.scratch.{path}"), "has a size that is not like 1Gi".into());
            }
        }
        for (path, f) in &c.files {
            absolute(&at, path, no);
            if f.data.is_some() == f.text.is_some() {
                no(&format!("{at}.files.{path}"), "needs either `data` or `text`".into());
            }
        }
        for r in &c.relax {
            match r.allow.as_str() {
                "root-user" | "writable-root" if !r.reason.trim().is_empty() => {}
                "root-user" | "writable-root" => {
                    no(&format!("{at}.relax"), format!("`{}` needs a reason", r.allow))
                }
                o => no(&format!("{at}.relax"), format!("`{o}` is not supported in build 1")),
            }
        }
    }
    for (i, u) in uses.iter().enumerate() {
        let at = format!("spec.uses.{i}");
        if u.to.split_once('/').is_none_or(|(k, n)| k.is_empty() || n.is_empty()) {
            no(&at, format!("`{}` is not a reference such as Postgres/orders", u.to));
        }
        if u.prefix.is_none() && u.at.is_none() {
            no(&at, "needs `as` for variables or `at` for files".into());
        }
        if u.to.starts_with("Volume/") && (u.at.is_none() || u.prefix.is_some()) {
            no(&at, "a Volume needs `at` and nothing else".into());
        }
        let name = |p: &String| {
            !p.is_empty() && p.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        };
        if u.prefix.as_ref().is_some_and(|p| !name(p)) {
            no(&at, "`as` has capital letters, digits and `_`".into());
        }
        if let Some(p) = &u.at {
            absolute(&at, p, no);
        }
        if u.container.as_ref().is_some_and(|c| !pod.containers.contains_key(c)) {
            no(&at, "names a container that does not exist".into());
        }
    }
}
fn absolute(at: &str, p: &str, no: &mut impl FnMut(&str, String)) {
    // `strip_prefix`, not `[1..]`: the first character may have several bytes, and a panic ends the core.
    let parts = |r: &str| r.split('/').all(|x| !x.is_empty() && x != "." && x != "..");
    if !p.strip_prefix('/').is_some_and(parts) {
        no(at, format!("`{p}` is not a full path such as /data"));
    }
    if ["/proc", "/sys", "/dev"].iter().any(|r| p == *r || p.starts_with(&format!("{r}/"))) {
        no(at, format!("`{p}` belongs to the system"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(s: &str) -> Value {
        let s = s.replace("DIGEST", &"a".repeat(64));
        kermanich_file::parse("t", s.as_bytes()).unwrap().remove(0).value
    }
    #[test]
    fn reads_a_full_pod() {
        let v = spec(
            "pod:\n  containers:\n    main:\n      image: x/y@sha256:DIGEST\n      user: 10001\n      env: {A: b, N: 3, U: {from: Postgres/o, key: uri}, C: {self: cpu}}\n      ports: {http: 8080}\n      files: {/etc/a.yaml: {data: {x: [1, true, null]}}}\n      resources: {cpu: 2, memory: 512Mi}\n      checks: {ready: {http: /ready}}\n      relax: [{allow: writable-root, reason: old program}]\nuses:\n  - {ref: Postgres/o, as: DB}\n",
        );
        let (p, u) = read(&v).unwrap();
        let m = &p.containers["main"];
        assert_eq!(m.resources.cpu.cpu_milli(), Some(2000));
        assert_eq!(m.env["U"], Env::From(From { from: "Postgres/o".into(), key: "uri".into() }));
        assert_eq!(m.env["C"], Env::Own(Own { own: "cpu".into() }));
        assert_eq!(m.files["/etc/a.yaml"].data.as_ref().unwrap().0.get("x.0"), Some(&Value::Int(1)));
        assert_eq!(u[0].prefix.as_deref(), Some("DB"));
    }
    #[test]
    fn refuses_mistakes_with_a_reason() {
        let v = spec(
            "pod:\n  priority: high\n  containers:\n    main:\n      image: x/y:latest\n      checks: {ready: {http: /r}}\n      relax: [{allow: root-user, reason: ' '}, {allow: host-network, reason: x}]\n    b: {image: x@sha256:DIGEST, scratch: {/proc/x: {}}}\nuses: [{ref: Volume/v, as: V}]\n",
        );
        // `priority` stops the typed reading, so look at both.
        let e = format!("{:?}", read(&v).unwrap_err());
        assert!(e.contains("comes with build 4") && e.contains("\"spec.pod.priority\""), "{e}");
        assert!(!e.contains("is not known"), "{e}");
        let v = spec(&kermanich_file::write(&v, None).replace("  priority: high\n", ""));
        let e = format!("{:?}", read(&v).unwrap_err());
        for want in [
            "spec.pod.containers.main.image",
            "needs a digest",
            "exactly one main",
            "needs `port`",
            "needs a reason",
            "host-network",
            "belongs to the system",
            "needs `at`",
        ] {
            assert!(e.contains(want), "{want} not in {e}");
        }
        // Each mistake has its own place, and says what was meant.
        let v = spec(
            "pod:\n  containers:\n    main:\n      imgae: x\n      ports: {http: eighty}\n      checks: {redy: {}}\n    b: {image: x@sha256:DIGEST, role: sidcar}\nuses: [{ref: Volume/v, att: /x}]\n",
        );
        let e = format!("{:?}", read(&v).unwrap_err());
        for want in [
            "spec.pod.containers.main.imgae\", what: \"is not known. Did you mean `image`",
            "spec.pod.containers.main.ports.http",
            "Did you mean `ready`",
            "Did you mean `sidecar`",
            "spec.uses.0.att\", what: \"is not known. Did you mean `at`",
        ] {
            assert!(e.contains(want), "{want} not in {e}");
        }
    }
}

#[cfg(test)]
mod paths {
    #[test]
    fn a_path_with_other_letters_is_refused_and_no_panic() {
        let refused = |p: &str| {
            let mut n = 0;
            super::absolute("at", p, &mut |_: &str, _: String| n += 1);
            n > 0
        };
        for p in ["übung/cache", "données", "", "/", "é", "data", "/a//b", "/a/../b", "/proc/x"] {
            assert!(refused(p), "{p}");
        }
        assert!(!refused("/übung/cache") && !refused("/data"));
    }
}
