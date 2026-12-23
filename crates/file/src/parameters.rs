//! Parameters of a package: values that differ from target to target. They are put in after YAML is read, never
//! into its text. No conditions, no loops, no calculation, and nothing that was put in is read again.
use crate::{
    secret::suspect,
    yaml::{Doc, FileError},
};
use kermanich_model::{
    Value,
    definition::{nearest, slip},
    units,
};
use std::collections::{BTreeMap, BTreeSet};

const MAX_COUNT: usize = 100;
const MAX_TEXT: usize = 4096;
const MAX_LIST: usize = 1000;
const TYPES: [(&str, &str); 6] = [
    ("text", "text, in quotes if it looks like a number"),
    ("number", "a number without quotes"),
    ("switch", "true or false"),
    ("quantity", "a size, CPUs, a time or a share, such as 512Mi, 500m, 30s or 25%"),
    ("host", "a host name in small letters such as shop.example.com, without protocol and port"),
    ("list", "a list of text"),
];

/// A parameter that went into a value, and where it was set.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Given {
    pub name: String,
    pub file: String,
    pub line: u32,
}
/// Name, value and line, as a target writes them.
pub(crate) type Set = BTreeMap<String, (Value, u32)>;

struct One {
    kind: &'static str,
    /// `None`: nobody has set it, or to something wrong.
    value: Option<Value>,
    /// The mistake was said already.
    told: bool,
    given: Given,
    /// Of its declaration.
    line: u32,
}
/// The parameters of one package, with the values for one target.
#[derive(Default)]
pub(crate) struct Values {
    file: String,
    all: BTreeMap<String, One>,
    used: BTreeSet<String>,
    /// The declaration has mistakes, so nobody can say which names there are.
    vague: bool,
}

pub(crate) fn valid(n: &str) -> bool {
    n.len() <= 40
        && n.starts_with(|c: char| c.is_ascii_lowercase())
        && n.bytes().all(|b| b.is_ascii_alphanumeric())
}
fn host(t: &str) -> bool {
    let label = |l: &str| {
        (1..=63).contains(&l.len())
            && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    // The last part of an address is a number.
    let last = t.rsplit('.').next().unwrap_or_default();
    t.len() <= 253 && t.split('.').all(label) && !last.bytes().all(|b| b.is_ascii_digit())
}
fn fits(kind: &str, v: &Value) -> bool {
    match (kind, v) {
        ("text", Value::Text(t)) => t.len() <= MAX_TEXT,
        ("number", Value::Int(_) | Value::Decimal(_)) | ("switch", Value::Bool(_)) => true,
        ("quantity", Value::Int(i)) => *i >= 0,
        ("quantity", Value::Text(t)) => {
            [units::size, units::cpu, units::duration, units::share].iter().any(|f| f(t).is_some())
        }
        ("host", Value::Text(t)) => host(t),
        ("list", Value::List(l)) => {
            l.len() <= MAX_LIST && l.iter().all(|x| x.as_text().is_some_and(|t| t.len() <= MAX_TEXT))
        }
        _ => false,
    }
}
fn texts(v: &Value) -> Vec<&str> {
    match v {
        Value::Text(t) => vec![t],
        Value::List(l) => l.iter().filter_map(Value::as_text).collect(),
        _ => vec![],
    }
}
/// `name` in `{name}` for every place of a text: where it starts and what it is.
fn names(t: &str) -> impl Iterator<Item = (usize, &str)> {
    t.match_indices('{').filter_map(|(i, _)| {
        let rest = &t[i + 1..];
        let end = rest.find(|c: char| !c.is_ascii_alphanumeric())?;
        (end > 0 && rest[end..].starts_with('}')).then_some((i, &rest[..end]))
    })
}
fn meant(name: &str, known: &BTreeMap<String, One>) -> String {
    nearest(name, known.keys()).map(|n| format!(". Did you mean `{n}`?")).unwrap_or_default()
}

impl Values {
    pub fn unknown() -> Values {
        Values { vague: true, ..Values::default() }
    }
    /// Reads `parameters` of a `package.yaml`.
    pub fn declared(file: &str, doc: &Doc, errors: &mut Vec<FileError>) -> Values {
        let mut out = Values { file: file.into(), vague: true, ..Values::default() };
        let before = errors.len();
        let mut bad = |path: &[&str], what: String| {
            let path: Vec<String> = path.iter().map(|p| (*p).to_owned()).collect();
            errors.push(FileError { file: file.into(), line: doc.line_of(&path), what });
        };
        let all = match doc.value.get("parameters") {
            None => {
                out.vague = false;
                return out;
            }
            Some(Value::Map(m)) => m,
            Some(_) => {
                bad(&["parameters"], "`parameters` is a map from a name to {type: …, about: …}".into());
                return out;
            }
        };
        if all.len() > MAX_COUNT {
            bad(&["parameters"], format!("a package has at most {MAX_COUNT} parameters"));
            return out;
        }
        for (name, p) in all {
            let at = ["parameters", name.as_str()];
            let line = doc.line_of(&at.map(str::to_owned));
            let deep = |k| ["parameters", name.as_str(), k];
            if !valid(name) {
                let what = "a name begins with a small letter and has only letters and digits, at most 40";
                bad(&at, format!("`{name}`: {what}"));
                continue;
            }
            let Some(p) = p.as_map() else {
                bad(&at, format!("`{name}` is written as {{type: …, about: …, default: …}}"));
                continue;
            };
            if let Some(k) = p.keys().find(|k| !["type", "about", "default"].contains(&k.as_str())) {
                bad(&deep(k), format!("`{k}` is not known here. A parameter has type, about and default"));
            }
            if p.get("about").is_some_and(|a| a.as_text().is_none()) {
                bad(&deep("about"), "`about` is text".into());
            }
            let kind = p.get("type").and_then(Value::as_text).unwrap_or_default();
            let Some((kind, needs)) = TYPES.iter().find(|t| t.0 == kind) else {
                let list = TYPES.map(|t| t.0).join(", ");
                let what = match kind.to_lowercase().as_str() {
                    "secret" | "password" => {
                        "a secret cannot be a parameter: Git keeps it for ever. Write a Secret in the target, and name it here as Secret/<name>".into()
                    }
                    _ => format!("`{name}` needs a `type`: one of {list}"),
                };
                bad(&deep("type"), what);
                continue;
            };
            let (mut value, mut told) = (p.get("default"), false);
            if let Some(v) = value {
                let at = deep("default");
                if *v == Value::Null {
                    let what = "has an empty default. Leave the key out, and every target has to set it";
                    bad(&at, format!("`{name}` {what}"));
                } else if !fits(kind, v) {
                    bad(&at, format!("the default of `{name}` is not of its type `{kind}`: {needs}"));
                }
                told = *v == Value::Null || !fits(kind, v);
                value = value.filter(|_| !told);
            }
            let given = Given {
                name: name.clone(),
                file: file.into(),
                line: doc.line_of(&deep("default").map(str::to_owned)),
            };
            out.all.insert(name.clone(), One { kind, value: value.cloned(), told, given, line });
        }
        let wrong = |(n, o): (&String, &One)| Some((n.clone(), out.wrong(n, o.value.as_ref()?)?));
        for (name, what) in out.all.iter().filter_map(wrong).collect::<Vec<_>>() {
            if let Some(one) = out.all.get_mut(&name) {
                errors.push(FileError { file: file.into(), line: one.given.line, what });
                (one.value, one.told) = (None, true);
            }
        }
        out.vague = errors.len() > before;
        out
    }
    /// What no value may be, of whatever type.
    fn wrong(&self, name: &str, v: &Value) -> Option<String> {
        for t in texts(v) {
            // The message is read by others and must not repeat it.
            if let Some(what) = suspect(None, t) {
                return Some(format!(
                    "`{name}` holds {what}. A secret cannot be a parameter: use a Secret, and make a new key, because Git keeps this one"
                ));
            }
            if let Some((_, other)) = names(t).find(|(_, n)| self.all.contains_key(*n)) {
                return Some(format!(
                    "`{name}` contains `{{{other}}}`. A parameter is not put into another one: write the value"
                ));
            }
        }
        None
    }
    /// Takes the values of a target. `file` and `line`: where it takes the package.
    pub fn set(&mut self, package: &str, file: &str, line: u32, set: Set, errors: &mut Vec<FileError>) {
        let mut bad = |line, what| errors.push(FileError { file: file.into(), line, what });
        for (name, (v, line)) in set {
            let Some(one) = self.all.get(&name) else {
                if self.vague {
                    continue;
                }
                let more = match self.all.is_empty() {
                    true => ". It has none".into(),
                    false => meant(&name, &self.all),
                };
                bad(line, format!("`{name}` is no parameter of {package}{more}"));
                continue;
            };
            let needs = TYPES.iter().find(|t| t.0 == one.kind).map(|t| t.1).unwrap_or_default();
            let what = if v == Value::Null {
                Some(format!("`{name}` has no value. Leave the line out to take the default"))
            } else if !fits(one.kind, &v) {
                Some(format!("`{name}` needs {needs}, as {}:{} says", self.file, one.line))
            } else {
                self.wrong(&name, &v)
            };
            if let Some(one) = self.all.get_mut(&name) {
                (one.value, one.told) = (what.is_none().then_some(v), what.is_some());
                one.given = Given { name, file: file.into(), line };
            }
            if let Some(what) = what {
                bad(line, what);
            }
        }
        for (name, one) in self.all.iter().filter(|(_, o)| o.value.is_none() && !o.told) {
            bad(line, format!("{package} needs the parameter `{name}` ({})", one.kind));
        }
    }
    /// Parameters without a value.
    pub fn open(&self) -> impl Iterator<Item = &String> {
        self.all.iter().filter(|(_, o)| o.value.is_none()).map(|(n, _)| n)
    }
    /// Parameters that no file of the package uses, as warnings.
    pub fn unused(&self) -> impl Iterator<Item = FileError> {
        self.all.iter().filter(|(n, _)| !self.used.contains(*n)).map(|(n, o)| FileError {
            file: self.file.clone(),
            line: o.line,
            what: format!("the parameter `{n}` is used nowhere in this package"),
        })
    }
    /// What to add to a mistake in YAML. Inside of `[ ]` and `{ }` a brace begins a map.
    pub fn quotes(&self, text: &[u8], line: u32) -> String {
        let text = String::from_utf8_lossy(text);
        let line = text.lines().nth((line as usize).saturating_sub(1)).unwrap_or_default();
        let ours = names(line).find(|(_, n)| self.all.contains_key(*n));
        ours.map(|(_, n)| format!(". A text with `{{{n}}}` needs quotes here")).unwrap_or_default()
    }
    /// A place in an object of a target that looks like one of our parameters.
    pub fn mentioned<'a>(&'a self, v: &'a Value, at: &str) -> Option<(String, &'a str)> {
        match v {
            Value::Text(t) => {
                names(t).find(|(_, n)| self.all.contains_key(*n)).map(|(_, n)| (at.to_owned(), n))
            }
            Value::Map(m) => m.iter().find_map(|(k, x)| self.mentioned(x, &format!("{at}.{k}"))),
            Value::List(l) => l.iter().enumerate().find_map(|(i, x)| self.mentioned(x, &format!("{at}.{i}"))),
            _ => None,
        }
    }
    /// Puts the values into one object. Gives back which path has which. `room`: how many bytes may still come.
    pub fn fill(
        &mut self,
        file: &str,
        doc: &mut Doc,
        room: &mut usize,
        errors: &mut Vec<FileError>,
    ) -> BTreeMap<String, Vec<Given>> {
        let mut f = Fill { of: self, given: BTreeMap::new(), errors: vec![], room };
        if f.of.all.is_empty() {
            return f.given;
        }
        let Value::Map(m) = &mut doc.value else { return f.given };
        for (k, v) in m {
            let mut path = vec![k.clone()];
            if k == "spec" {
                f.value(v, &mut path);
            } else {
                f.never(
                    v,
                    &path,
                    "Objects are matched by it, so a changed value would delete one and create another",
                );
            }
        }
        let (given, found) = (f.given, f.errors);
        errors.extend(found.into_iter().map(|(p, what)| FileError {
            file: file.into(),
            line: doc.line_of(&p),
            what,
        }));
        given
    }
}

struct Fill<'a> {
    of: &'a mut Values,
    given: BTreeMap<String, Vec<Given>>,
    errors: Vec<(Vec<String>, String)>,
    room: &'a mut usize,
}
impl Fill<'_> {
    fn bad(&mut self, path: &[String], what: impl Into<String>) {
        self.errors.push((path.to_vec(), what.into()));
    }
    fn never(&mut self, v: &Value, path: &[String], why: &str) {
        let of = &mut *self.of;
        let own = |t: &str| names(t).find(|(_, n)| of.all.contains_key(*n)).map(|(_, n)| n.to_owned());
        // `name: {shop}` without quotes is a map.
        let found = match v {
            Value::Text(t) => own(t),
            Value::Map(m) => m.keys().find(|k| of.all.contains_key(*k)).cloned(),
            _ => None,
        };
        if let Some(n) = found {
            let at = path.last().cloned().unwrap_or_default();
            of.used.insert(n.clone());
            self.bad(path, format!("the parameter `{n}` cannot be a part of `{at}`. {why}"));
        }
    }
    fn value(&mut self, v: &mut Value, path: &mut Vec<String>) {
        match v {
            Value::Map(m) => {
                if m.len() == 1
                    && let Some((k, Value::Null)) = m.first_key_value()
                    && self.of.all.contains_key(k)
                {
                    let (k, at) = (k.clone(), path.last().cloned().unwrap_or_default());
                    self.of.used.insert(k.clone());
                    self.bad(path, format!("needs quotes: `{at}: \"{{{k}}}\"`. Without them it is a map"));
                    return;
                }
                let mut keys = vec![];
                for (k, x) in m {
                    path.push(k.clone());
                    if let Some((_, n)) = names(k).find(|(_, n)| self.of.all.contains_key(*n)) {
                        keys.push((path.clone(), n.to_owned()));
                    }
                    self.value(x, path);
                    path.pop();
                }
                for (p, n) in keys {
                    self.of.used.insert(n.clone());
                    self.bad(&p, format!("the parameter `{n}` cannot be a part of a key. Maps are matched by it, so a changed value would delete one thing and create another"));
                }
            }
            Value::List(l) => {
                for (i, x) in l.iter_mut().enumerate() {
                    path.push(i.to_string());
                    self.value(x, path);
                    if matches!(x, Value::List(_)) && self.given.contains_key(&path.join(".")) {
                        self.bad(path, "a list cannot be one item of another list. Make it the whole value");
                    }
                    path.pop();
                }
            }
            Value::Text(t) => {
                if let Some(new) = self.text(t, path) {
                    *v = new;
                }
            }
            _ => {}
        }
    }
    fn text(&mut self, t: &str, path: &[String]) -> Option<Value> {
        let all = &self.of.all;
        let (mut out, mut done, mut bad) = (String::new(), 0, vec![]);
        let mut given: BTreeSet<Given> = BTreeSet::new();
        let mut whole = None;
        for (i, n) in names(t) {
            let end = i + n.len() + 2;
            let shell = t[..i].ends_with('$');
            let double = t[..i].ends_with('{') && t[end..].starts_with('}');
            let Some(one) = all.get(n) else {
                let near = all.keys().find(|k| k.eq_ignore_ascii_case(n) || slip(k, n));
                if let Some(k) = near.filter(|_| !shell && !double) {
                    bad.push(format!(
                        "`{{{n}}}` is no parameter of this package. Did you mean `{{{k}}}`? If it is meant as text, give `{k}` a name that is less like it"
                    ));
                }
                continue;
            };
            self.of.used.insert(n.to_owned());
            if shell || double {
                let as_is = if shell { format!("${{{n}}}") } else { format!("{{{{{n}}}}}") };
                bad.push(format!(
                    "`{as_is}` can mean the parameter or a variable of another program. For the parameter write `{{{n}}}`. For the variable give the parameter another name"
                ));
                continue;
            }
            given.insert(one.given.clone());
            let Some(v) = &one.value else { continue };
            let is_whole = i == 0 && end == t.len();
            let v = match v {
                Value::Text(t) => t.clone(),
                Value::Int(i) => i.to_string(),
                Value::Decimal(d) => d.to_string(),
                Value::Bool(b) => b.to_string(),
                Value::List(_) if is_whole => texts(v).concat(),
                _ => {
                    bad.push(format!(
                        "the list `{n}` cannot be put into a text. It has to be the whole value"
                    ));
                    continue;
                }
            };
            // Counted before memory is taken.
            let Some(left) = self.room.checked_sub(v.len() + 1) else {
                *self.room = 0;
                break;
            };
            *self.room = left;
            if is_whole {
                whole = one.value.clone();
                break;
            }
            out += &t[done..i];
            out += &v;
            done = end;
        }
        self.errors.extend(bad.into_iter().map(|what| (path.to_vec(), what)));
        if given.is_empty() {
            return None;
        }
        self.given.insert(path.join("."), given.into_iter().collect());
        out += &t[done..];
        Some(whole.unwrap_or(Value::Text(out)))
    }
}

#[cfg(test)]
mod tests {
    use super::Given;
    use crate::{
        Desired, Files, Loaded, Read,
        load::{MAX_TARGET, load, look, look_at_package},
    };
    use kermanich_model::Value;

    const HEAD: &str =
        "target: 01k9x3m7q2v8r4t6w0y1z5abcd\ninstallation: home\nnamespace: /shop\npackages:\n";
    const PACKAGE: &str = "name: shop
parameters:
  domain: {type: host, about: The name of the shop.}
  copies: {type: number, default: 2}
  room: {type: quantity, default: 5Gi}
  open: {type: switch, default: false}
  names: {type: list, default: [a, b]}
  colour: {type: text, default: red}
";
    const SHOP: &str = r#"kind: Service
name: shop
spec:
  copies: "{copies}"
  size: "{room}"
  open: "{open}"
  names: "{names}"
  hosts: ["{domain}", "www.{domain}"]
  values:
    URL: https://{domain}/?copies={copies}&open={open}&c={colour}
    TEMPLATE: '{"a": {"b": "{other}"}, "c": ${HOME}, "d": {{ domain }}, "{}": {'
"#;
    /// `set`: what stands behind `parameters: ` in the target.
    fn files(package: &str, shop: &str, set: &str, own: &str) -> Files {
        let target = format!("{HEAD}  - from: packages/shop\n    parameters: {set}\n");
        let mut all = vec![("targets/live/target.yaml", target.as_str()), ("packages/shop/a.yaml", shop)];
        // Behind `a.yaml` by its name, and still read first.
        all.extend([("packages/shop/package.yaml", package), ("targets/live/own.yaml", own)]);
        all.iter().filter(|f| !f.1.is_empty()).map(|(n, t)| ((*n).into(), t.as_bytes().to_vec())).collect()
    }
    fn read(f: &Files) -> Read<Loaded> {
        load("targets/live", &mut |_| Ok(f.clone()))
    }
    fn good(f: &Files) -> Desired {
        match read(f) {
            Read::Complete(mut l) => l.objects.remove(0),
            r => panic!("{r:?}"),
        }
    }
    fn bad(package: &str, shop: &str, set: &str) -> String {
        match read(&files(package, shop, set, "")) {
            Read::Broken(e) => e.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n"),
            _ => panic!("not refused: {package}\n{shop:.300}\n{set}"),
        }
    }

    #[test]
    fn values_keep_their_types_and_other_braces_stay() {
        let d = good(&files(PACKAGE, SHOP, "{domain: shop.example.com, copies: 3}", ""));
        let at = |p: &str| d.spec.get(p).cloned().unwrap();
        assert_eq!((at("copies"), at("size"), at("open")), (Value::Int(3), "5Gi".into(), Value::Bool(false)));
        assert_eq!(at("names"), Value::List(vec!["a".into(), "b".into()]));
        assert_eq!(at("hosts"), Value::List(vec!["shop.example.com".into(), "www.shop.example.com".into()]));
        assert_eq!(at("values.URL"), "https://shop.example.com/?copies=3&open=false&c=red".into());
        let template = r#"{"a": {"b": "{other}"}, "c": ${HOME}, "d": {{ domain }}, "{}": {"#;
        assert_eq!(at("values.TEMPLATE"), template.into());
    }

    #[test]
    fn both_places_of_a_value_are_known_until_the_target_overrides_it() {
        let set = "{domain: shop.example.com}";
        let d = good(&files(PACKAGE, SHOP, set, ""));
        assert_eq!(d.source("spec.copies"), ("packages/shop/a.yaml", 4));
        assert_eq!(d.set_in("spec.copies"), ", copies set in packages/shop/package.yaml:4");
        // A plan speaks of the whole list, and of one entry in it.
        for p in ["spec.hosts", "spec.hosts.1"] {
            assert_eq!(d.set_in(p), ", domain set in targets/live/target.yaml:6", "{p}");
        }
        assert_eq!(d.set_in("spec.names.1"), ", names set in packages/shop/package.yaml:7");
        assert!(d.set_in("spec.values.URL").ends_with(", and 1 more"), "{}", d.set_in("spec.values.URL"));
        assert_eq!((d.set_in("spec.values.TEMPLATE"), d.set_in("spec.host")), (String::new(), String::new()));

        let own = "kind: Service\nname: shop\nspec:\n  copies: 7\n  hosts: [b.example.com]\n  values: {URL: null}\n";
        let d = good(&files(PACKAGE, SHOP, set, own));
        assert_eq!(d.spec.get("copies"), Some(&Value::Int(7)));
        for p in ["spec.copies", "spec.hosts", "spec.values.URL"] {
            assert_eq!(d.set_in(p), "", "{p}");
        }
        assert!(!d.set_in("spec.size").is_empty());
    }

    #[test]
    fn what_a_declaration_may_not_say() {
        for (p, want) in [
            ("[a]", "`parameters` is a map"),
            ("{Domain: {type: host}}", "`Domain`: a name begins with a small letter"),
            ("{a-b: {type: host}}", "`a-b`: a name begins"),
            ("{a: text}", "`a` is written as {type: …"),
            ("{a: {type: text, min: 1}}", "`min` is not known here"),
            ("{a: {type: text, about: 1}}", "`about` is text"),
            ("{a: {default: x}}", "`a` needs a `type`: one of text, number, switch, quantity, host, list"),
            ("{a: {type: secret}}", "a secret cannot be a parameter"),
            ("{a: {type: text, default: 18}}", "the default of `a` is not of its type `text`"),
            ("{a: {type: text, default: null}}", "`a` has an empty default"),
            ("{a: {type: text, default: \"x{b}\"}, b: {type: text, default: y}}", "`a` contains `{b}`"),
            ("{a: {type: text, default: \"x{a}\"}}", "`a` contains `{a}`"),
        ] {
            let e = bad(&format!("parameters: {p}\n"), "kind: Config\nname: c\n", "{}");
            assert!(e.starts_with("packages/shop/package.yaml:1: ") && e.contains(want), "{p}: {e}");
        }
        let many: String = (0..101).map(|i| format!("  p{i}: {{type: text, default: x}}\n")).collect();
        let e = bad(&format!("parameters:\n{many}"), "kind: Config\nname: c\n", "{}");
        assert!(e.contains("at most 100 parameters"), "{e}");
    }

    #[test]
    fn what_a_target_may_not_set() {
        let long = format!("{{domain: a.example.com, colour: {}}}", "x".repeat(4097));
        for (set, want) in [
            ("{}", ":5: packages/shop needs the parameter `domain` (host)"),
            ("[domain]", ":5: `parameters` is a map from a name to its value"),
            (
                "{domian: a.example.com}",
                ":6: `domian` is no parameter of packages/shop. Did you mean `domain`?",
            ),
            ("{domain: null}", ":6: `domain` has no value"),
            ("{domain: https://a.example.com}", ":6: `domain` needs a host name"),
            ("{domain: a.example.com., copies: 1}", "`domain` needs a host name"),
            ("{domain: A.example.com}", "`domain` needs a host name"),
            ("{domain: 192.0.2.1}", "`domain` needs a host name"),
            (
                "{domain: a.example.com, copies: \"3\"}",
                "`copies` needs a number without quotes, as packages/shop/package.yaml:4 says",
            ),
            ("{domain: a.example.com, open: yes}", "`open` needs true or false"),
            ("{domain: a.example.com, room: 5 Gi}", "`room` needs a size"),
            ("{domain: a.example.com, room: -1}", "`room` needs a size"),
            ("{domain: a.example.com, names: a}", "`names` needs a list of text"),
            ("{domain: a.example.com, names: [1]}", "`names` needs a list of text"),
            ("{domain: a.example.com, colour: 18}", "`colour` needs text"),
            (&long, "`colour` needs text"),
            ("{domain: a.example.com, colour: \"x{copies}\"}", "`colour` contains `{copies}`"),
        ] {
            let e = bad(PACKAGE, SHOP, set);
            assert!(e.contains(want) && e.starts_with("targets/live/target.yaml:"), "{set}: {e}");
            // One that is misspelt is missing as well.
            assert_eq!(e.lines().count(), if set.contains("domian") { 2 } else { 1 }, "{set}: {e}");
        }
        let e = bad("name: shop\n", SHOP, "{domain: a.example.com}");
        assert!(e.contains(":6: `domain` is no parameter of packages/shop. It has none"), "{e}");
    }

    #[test]
    fn a_secret_is_refused_and_not_repeated() {
        let key = format!("ghp_{}", "a1".repeat(18));
        let address = format!("postgres://shop:{}@db/shop", "x");
        for t in [&key, &address] {
            let e = bad(PACKAGE, SHOP, &format!("{{domain: a.example.com, colour: \"{t}\"}}"));
            assert!(e.contains(":6: `colour` holds") && !e.contains(t.as_str()), "{e}");
            let e = bad(&format!("parameters: {{a: {{type: list, default: [\"{t}\"]}}}}\n"), SHOP, "{}");
            assert!(e.contains(":1: `a` holds") && !e.contains(t.as_str()), "{e}");
        }
    }

    #[test]
    fn where_a_parameter_may_not_stand() {
        let config = |v: &str| format!("kind: Config\nname: c\nspec:\n  values:\n    A: {v}\n");
        for (shop, line, want) in [
            (
                "kind: Config\nname: \"{colour}\"\n".to_owned(),
                2,
                "the parameter `colour` cannot be a part of `name`",
            ),
            ("kind: Config\nname: c-{colour}\n".into(), 2, "cannot be a part of `name`"),
            ("kind: \"{colour}\"\nname: c\n".into(), 1, "cannot be a part of `kind`"),
            ("kind: Config\nname: c\nadopt: \"{colour}\"\n".into(), 3, "cannot be a part of `adopt`"),
            ("kind: Config\nname: c\nremove: \"{open}\"\n".into(), 3, "cannot be a part of `remove`"),
            ("kind: Config\nname: c\nspec: \"{colour}\"\n".into(), 3, "`spec` must be a map"),
            (
                "kind: Config\nname: c\nspec:\n  values:\n    \"{colour}\": x\n".into(),
                5,
                "cannot be a part of a key",
            ),
            (
                "kind: Config\nname: c\nspec:\n  values:\n    A_{colour}: x\n".into(),
                5,
                "cannot be a part of a key",
            ),
            (config("{colour}"), 5, "needs quotes: `A: \"{colour}\"`"),
            (config("[a-{colour}]"), 5, "A text with `{colour}` needs quotes here"),
            (config("a ${colour}"), 5, "`${colour}` can mean the parameter or a variable of another program"),
            (config("a {{colour}}"), 5, "`{{colour}}` can mean"),
            (config("a {coluor}"), 5, "`{coluor}` is no parameter of this package. Did you mean `{colour}`?"),
            (config("a {Colour}"), 5, "Did you mean `{colour}`?"),
            (config("a {names}"), 5, "the list `names` cannot be put into a text"),
            (config("[x, \"{names}\"]"), 5, "a list cannot be one item of another list"),
        ] {
            let e = bad(PACKAGE, &shop, "{domain: a.example.com}");
            assert!(
                e.contains(want) && e.starts_with(&format!("packages/shop/a.yaml:{line}: ")),
                "{shop}: {e}"
            );
            assert_eq!(e.lines().count(), 1, "one mistake is said once: {e}");
        }
    }

    /// Files that were there before parameters give what they gave.
    #[test]
    fn without_a_declaration_every_brace_is_text() {
        let shop = "kind: Config\nname: c\nspec: {values: {A: \"{domain}\", \"{b}\": \"${c} {{d}}\", E: {domain}}}\n";
        for package in ["", "name: shop\n", "name: shop\nparameters: {}\n"] {
            let d = good(&files(package, shop, "{}", ""));
            let v = d.spec.get("values").unwrap();
            assert_eq!(v.get("A"), Some(&"{domain}".into()));
            assert_eq!(v.get("{b}"), Some(&"${c} {{d}}".into()));
            assert!(d.given.is_empty() && v.get("E").unwrap().as_map().is_some());
        }
    }

    #[test]
    fn what_is_read_and_means_nothing() {
        let own = "kind: Config\nname: c\nspec:\n  values:\n    B: https://{domain}/\n";
        let shop = "kind: Config\nname: c\nspec: {values: {A: \"{colour}\"}}\n";
        let f = files(PACKAGE, shop, "{domain: a.example.com}", own);
        assert!(matches!(read(&f), Read::Complete(_)));
        let s = look("targets/live", &mut |_| Ok(f.clone()));
        let all: Vec<String> = s.idle.iter().map(ToString::to_string).collect();
        assert_eq!(all.len(), 6, "{all:#?}");
        let unused = "packages/shop/package.yaml:3: the parameter `domain` is used nowhere in this package";
        assert!(all.contains(&unused.into()), "{all:#?}");
        let text = "targets/live/own.yaml:5: Config/c: `{domain}` is only text here";
        assert!(all.iter().any(|t| t.starts_with(text)), "{all:#?}");
    }

    #[test]
    fn a_package_alone_names_what_is_open() {
        let s = look_at_package("packages/shop", &files(PACKAGE, SHOP, "{}", ""));
        assert_eq!((s.errors.len(), s.open), (0, vec!["domain".to_owned()]));
        let d = &s.objects[0];
        assert_eq!(d.spec.get("copies"), Some(&Value::Int(2)));
        assert_eq!(d.given_at("spec.hosts").iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["domain"]);
        // Nothing of this may be applied.
        assert!(s.partly);
    }

    #[test]
    fn a_broken_package_file_is_one_mistake() {
        let e = bad("parameters: [\n", SHOP, "{domain: a.example.com}");
        assert!(e.starts_with("packages/shop/package.yaml:") && e.lines().count() == 1, "{e}");
        let e = bad(&PACKAGE.replace("default: red", "default: [red]"), SHOP, "{domain: a.example.com}");
        assert!(e.contains("the default of `colour`") && e.lines().count() == 1, "{e}");
    }

    /// 1 MiB of `{a}` with 4,000 letters each would be more than a gigabyte.
    #[test]
    fn values_count_for_the_size() {
        let package = format!("parameters: {{a: {{type: text, default: {}}}}}\n", "x".repeat(4000));
        for text in ["\"{a}\", ", "\"{a} \", ", "\"{a}{a}{a}\", "] {
            let shop =
                format!("kind: Config\nname: c\nspec: {{values: [{}]}}\n", text.repeat(300_000 / text.len()));
            let e = bad(&package, &shop, "{}");
            assert!(e.contains("larger than 10 MiB"), "{e}");
        }
        let fits = MAX_TARGET / 4001 / 2;
        let shop = format!("kind: Config\nname: c\nspec: {{values: [{}]}}\n", "\"{a}\", ".repeat(fits));
        let d = good(&files(&package, &shop, "{}", ""));
        assert_eq!(d.spec.get("values").and_then(Value::as_list).map(<[Value]>::len), Some(fits));
    }

    #[test]
    fn two_packages_have_their_own() {
        let target = format!(
            "{HEAD}  - {{from: p/a, parameters: {{x: one}}}}\n  - {{from: p/b, parameters: {{x: two}}}}\n  - from: p/c\n"
        );
        let mut f = Files::from([("targets/live/target.yaml".to_owned(), target.into_bytes())]);
        for n in ["a", "b", "c"] {
            let object = format!("kind: Config\nname: {n}\nspec: {{values: {{V: \"{{x}}\"}}}}\n");
            f.insert(format!("p/{n}/o.yaml"), object.into_bytes());
        }
        for n in ["a", "b"] {
            f.insert(format!("p/{n}/package.yaml"), b"parameters: {x: {type: text}}\n".to_vec());
        }
        let Read::Complete(l) = read(&f) else { panic!() };
        let v: Vec<_> =
            l.objects.iter().map(|d| d.spec.get("values.V").unwrap().as_text().unwrap()).collect();
        assert_eq!(v, ["one", "two", "{x}"]);
        let place = |line| vec![Given { name: "x".into(), file: "targets/live/target.yaml".into(), line }];
        assert_eq!(l.objects[1].given["spec.values.V"], place(6));
    }
}
