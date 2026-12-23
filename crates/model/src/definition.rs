//! What a kind of object looks like, as data: fields, defaults, and what a change to each does.
use crate::{
    Value,
    cloud::{self, Cloud, Compare, Link},
    units,
    value::Map,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fmt,
    sync::{Arc, OnceLock},
};

/// Fields of later builds are known but refused, never ignored.
pub const BUILD: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OnChange {
    InPlace,
    NewVersion,
    Restart,
    Replace,
    Migrate,
    Refused,
    /// May need a replacement: try in place and stop if that is refused.
    TryInPlace,
}

/// What an action can destroy. Anything not declared counts as `Data`.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Loss {
    Nothing,
    #[default]
    Data,
    /// Declared, with words for the person who has to agree.
    Named(String),
}
impl Loss {
    pub fn is_loss(&self) -> bool {
        *self != Loss::Nothing
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    /// Plain data of any shape, such as the content of a configuration file.
    Any,
    Bool,
    Int {
        min: i64,
        max: i64,
    },
    Text {
        max: usize,
    },
    Enum(Vec<String>),
    Size,
    Cpu,
    Duration,
    /// A number or a share: `3` or `25%`.
    Count,
    /// `Kind/name`. An empty list allows every kind.
    Ref(Vec<String>),
    List(Box<Field>),
    Map(Box<Field>),
    Object(BTreeMap<String, Field>),
    /// A whole or decimal number without known bounds.
    Number,
    /// One description used in several places, possibly inside itself.
    Shared(Part),
    /// Any one of these, such as a port as a number or with its protocol.
    Either(Vec<Field>),
}

/// What a text has to look like, beyond its length. Each has a rule here and a pattern for editors, and a
/// test holds the two together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Small letters, digits and dashes.
    Name,
    /// `Secret/ghcr`: a kind that the pattern does not know, and a name.
    Label,
    /// A full path that does not belong to the system.
    Path,
    /// With a digest.
    Image,
    /// Capital letters, digits and `_`.
    Prefix,
    /// `10001:10001`
    User,
    /// Visible ASCII characters.
    Audience,
    /// A file name without folders, that does not begin with a dot.
    File,
    /// A permanent ID.
    Id,
    /// `/shop/payments`
    Space,
    /// A folder inside of a repository.
    Folder,
    /// A full commit hash.
    Commit,
    /// The number of an account of AWS.
    Account,
    /// `eu-north-1`
    Region,
    /// A size that may not be written as a plain number.
    Size,
}
impl Form {
    pub const ALL: [(&'static str, Form); 15] = [
        ("name", Form::Name),
        ("label", Form::Label),
        ("path", Form::Path),
        ("image", Form::Image),
        ("prefix", Form::Prefix),
        ("user", Form::User),
        ("audience", Form::Audience),
        ("file", Form::File),
        ("id", Form::Id),
        ("space", Form::Space),
        ("folder", Form::Folder),
        ("commit", Form::Commit),
        ("account", Form::Account),
        ("region", Form::Region),
        ("size", Form::Size),
    ];
    /// For JSON Schema, together with the pattern before: this one may not fit.
    pub fn never(self) -> Option<&'static str> {
        (self == Form::Path).then_some("^/(proc|sys|dev)(/|$)|/\\.{1,2}(/|$)")
    }
    /// For JSON Schema. Whatever fits the rule fits the pattern too.
    pub fn pattern(self) -> &'static str {
        match self {
            Form::Name => "^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$",
            Form::Label => "^[^/]+/.+$",
            Form::Path => "^(/[^/]+)+$",
            Form::Image => "@sha256:[0-9a-fA-F]{64}$",
            Form::Prefix => "^[A-Z0-9_]+$",
            Form::User => "^\\+?[0-9]+(:\\+?[0-9]+)?$",
            Form::Audience => "^[!-~]{1,255}$",
            Form::File => "^[A-Za-z0-9_-][A-Za-z0-9._-]{0,99}$",
            Form::Id => "^[0-7][0-9a-z]{25}$",
            Form::Space => "^(/[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)+$",
            Form::Folder => "[^/]",
            Form::Commit => "^[0-9a-fA-F]{40}$",
            Form::Account => "^[0-9]{12}$",
            Form::Region => "^[a-z0-9-]{8,}$",
            Form::Size => "^[0-9]+(Ki|Mi|Gi|Ti|k|M|G|T)?$",
        }
    }
    pub fn fits(self, s: &str) -> bool {
        let name = |s: &str| {
            (1..=63).contains(&s.len())
                && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && !s.starts_with('-')
                && !s.ends_with('-')
        };
        match self {
            Form::Name => name(s),
            Form::Label => s.split_once('/').is_some_and(|(k, n)| !k.is_empty() && !n.is_empty()),
            Form::Path => {
                let system = |r: &str| s == r || s.strip_prefix(r).is_some_and(|x| x.starts_with('/'));
                s.strip_prefix('/')
                    .is_some_and(|r| r.split('/').all(|x| !x.is_empty() && x != "." && x != ".."))
                    && !["/proc", "/sys", "/dev"].into_iter().any(system)
            }
            Form::Image => s
                .rsplit_once("@sha256:")
                .is_some_and(|(_, d)| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit())),
            Form::Prefix => {
                !s.is_empty() && s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            }
            Form::User => {
                let (u, g) = s.split_once(':').unwrap_or((s, s));
                u.parse::<u32>().is_ok() && g.parse::<u32>().is_ok()
            }
            Form::Audience => (1..=255).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic()),
            Form::File => {
                (1..=100).contains(&s.len())
                    && !s.starts_with('.')
                    && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            }
            Form::Size => units::size(s).is_some(),
            Form::Id => crate::Id::parse(s).is_some(),
            Form::Space => s.strip_prefix('/').is_some_and(|n| n.split('/').all(name)),
            Form::Folder => {
                let s = s.trim_matches('/');
                !s.is_empty() && s.split('/').all(|x| x != ".." && !x.is_empty())
            }
            Form::Commit => s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()),
            Form::Account => s.len() == 12 && s.bytes().all(|b| b.is_ascii_digit()),
            Form::Region => {
                let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
                s.len() >= 8 && s.bytes().all(plain)
            }
        }
    }
    pub fn needs(self) -> &'static str {
        match self {
            Form::Name => "a name of small letters, digits and dashes",
            Form::Label => "a reference such as Postgres/orders",
            Form::Path => "a full path such as /data, outside of /proc, /sys and /dev",
            Form::Image => {
                "an image with its digest: name@sha256:… with 64 characters. A tag can change, a digest cannot"
            }
            Form::Prefix => "capital letters, digits and `_`",
            Form::User => "a number such as 10001, or \"user:group\" as numbers",
            Form::Audience => "1 to 255 visible ASCII characters",
            Form::File => "a file name of letters, digits, `.`, `_` and `-`, without folders",
            Form::Id => "an ID, which `kermanich id` makes",
            Form::Space => "a path such as /shop",
            Form::Folder => "a folder of this repository",
            Form::Commit => "a full commit hash of 40 characters in quotes",
            Form::Account => "a number of 12 digits in quotes",
            Form::Region => "a name such as eu-north-1",
            Form::Size => "a size such as 1Gi",
        }
    }
}

/// A description that is filled in later, so that it can contain itself.
#[derive(Clone, Default)]
pub struct Part(pub Arc<OnceLock<Field>>);
impl fmt::Debug for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Part") // It may contain itself.
    }
}
impl PartialEq for Part {
    fn eq(&self, o: &Part) -> bool {
        Arc::ptr_eq(&self.0, &o.0)
    }
}
impl Eq for Part {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub ty: Type,
    pub required: bool,
    pub default: Option<Value>,
    pub on_change: Option<OnChange>,
    /// A smaller value is refused.
    pub grow_only: bool,
    /// A smaller or missing value destroys this.
    pub smaller_loses: Option<String>,
    /// False when the real value can never be read back.
    pub readable: bool,
    pub since: u32,
    /// Position in the definition, used by the canonical file format.
    pub order: u32,
    /// One sentence for `explain`.
    pub about: String,
    pub compare: Compare,
    /// A value of another object may stand here: `{from: Kind/name}`.
    pub links: bool,
    /// What the cloud takes when nothing is written. Never filled in by us.
    pub usual: Option<Value>,
    /// Name of a part that describes this value in full, such as `Pod`, and whether this is a list of them.
    /// For `explain`, schemas and messages: what is checked and compared does not change by it.
    pub like: Option<(String, bool)>,
    /// Exactly one of the fields of this object has to be there.
    pub one: bool,
    pub form: Option<Form>,
}
impl Default for Field {
    fn default() -> Field {
        Field {
            ty: Type::Any,
            required: false,
            default: None,
            on_change: None,
            grow_only: false,
            smaller_loses: None,
            readable: true,
            since: 1,
            order: 0,
            about: String::new(),
            compare: Compare::Exact,
            links: false,
            usual: None,
            like: None,
            one: false,
            form: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    pub loss: Loss,
    pub since: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definition {
    /// `core/Volume`
    pub name: String,
    pub version: String,
    pub holds_data: bool,
    pub name_max: usize,
    pub about: String,
    pub spec: Field,
    pub operations: BTreeMap<String, Operation>,
    /// Keys that whoever `uses` it gets, such as `host`. Empty: they depend on the object, or there are none.
    pub gives: Vec<String>,
    /// Only for types that a cloud describes itself.
    pub cloud: Option<Box<Cloud>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{path}: {what}")]
pub struct Problem {
    pub path: String,
    pub what: String,
}
fn problem(path: &str, what: impl Into<String>) -> Problem {
    Problem { path: path.into(), what: what.into() }
}

/// One difference between two specs, with what it leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub before: Value,
    pub after: Value,
    pub on_change: OnChange,
    pub loss: Loss,
    pub readable: bool,
}

impl Definition {
    pub fn kind(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or(&self.name)
    }

    /// `line` gives the line of a dotted path in the source, which fixes the order of fields.
    pub fn from_value(v: &Value, line: &dyn Fn(&str) -> u32) -> Result<Definition, Problem> {
        let m = v.as_map().ok_or_else(|| problem("", "a definition is a map"))?;
        only(
            m,
            "",
            &["definition", "version", "nameMax", "holdsData", "about", "spec", "is", "operations", "gives"],
        )?;
        let text = |k: &str| {
            v.get(k).and_then(Value::as_text).map(str::to_owned).ok_or_else(|| problem(k, "is missing"))
        };
        let name = text("definition")?;
        if !name.contains('/') {
            return Err(problem("definition", "needs a publisher, such as core/Volume"));
        }
        let spec = match v.get("is") {
            // A part that is no map.
            Some(f) => Field::from_value(f, "is", line)?,
            None => {
                let fields = v.get("spec").and_then(Value::as_map);
                let fields = fields.ok_or_else(|| problem("spec", "is missing"))?;
                Field {
                    ty: Type::Object(object_fields(fields, "spec", line)?),
                    required: true,
                    on_change: Some(OnChange::InPlace),
                    ..Field::default()
                }
            }
        };
        let mut operations = BTreeMap::new();
        for (k, o) in v.get("operations").and_then(Value::as_map).into_iter().flatten() {
            let at = format!("operations.{k}");
            let om = o.as_map().ok_or_else(|| problem(&at, "is a map"))?;
            only(om, &at, &["loses", "since"])?;
            let loss = match o.get("loses").and_then(Value::as_text) {
                Some("nothing") => Loss::Nothing,
                Some(w) => Loss::Named(w.into()),
                None => Loss::Data,
            };
            let since = o.get("since").and_then(Value::as_int).unwrap_or(1) as u32;
            operations.insert(k.clone(), Operation { loss, since });
        }
        Ok(Definition {
            name,
            version: text("version")?,
            holds_data: v.get("holdsData").and_then(Value::as_bool).unwrap_or(false),
            name_max: v.get("nameMax").and_then(Value::as_int).unwrap_or(50) as usize,
            about: v.get("about").and_then(Value::as_text).unwrap_or("").into(),
            spec,
            operations,
            gives: v
                .get("gives")
                .and_then(Value::as_list)
                .unwrap_or_default()
                .iter()
                .filter_map(|k| k.as_text().map(str::to_owned))
                .collect(),
            cloud: None,
        })
    }

    /// Checks a spec as written and returns it with defaults filled in.
    pub fn check(&self, spec: &Value) -> Result<Value, Vec<Problem>> {
        let mut bad = Vec::new();
        for k in self.cloud.iter().flat_map(|c| &c.given) {
            if spec.get(k).is_some() && self.spec.at(k).is_none() {
                bad.push(problem(&join("spec", k), "is given by the cloud and cannot be written"));
            }
        }
        if !bad.is_empty() {
            return Err(bad);
        }
        let out = self.spec.check(spec, "spec", &mut bad);
        if bad.is_empty() { Ok(out) } else { Err(bad) }
    }

    /// Differences between two complete specs. Equal amounts written differently are equal.
    pub fn changes(&self, before: &Value, after: &Value) -> Vec<Change> {
        let mut out = Vec::new();
        self.spec.changes(before, after, "spec", OnChange::InPlace, &mut out);
        // A new one in place of one without data loses nothing.
        if self.cloud.is_some() && !self.holds_data {
            for c in out.iter_mut().filter(|c| c.on_change == OnChange::Replace && c.loss == Loss::Data) {
                c.loss = Loss::Nothing;
            }
        }
        out
    }
    /// Removes values equal to their default. The canonical file form never writes them.
    pub fn without_defaults(&self, spec: &Value) -> Value {
        self.spec.strip(spec)
    }
}

fn only(m: &Map, at: &str, allowed: &[&str]) -> Result<(), Problem> {
    match m.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(k) => Err(problem(&join(at, k), "is not known here")),
        None => Ok(()),
    }
}
fn join(at: &str, k: &str) -> String {
    if at.is_empty() { k.into() } else { format!("{at}.{k}") }
}
fn object_fields(m: &Map, at: &str, line: &dyn Fn(&str) -> u32) -> Result<BTreeMap<String, Field>, Problem> {
    m.iter()
        .map(|(k, v)| {
            let p = join(at, k);
            let mut f = Field::from_value(v, &p, line)?;
            f.order = line(&p);
            Ok((k.clone(), f))
        })
        .collect()
}

impl Field {
    fn from_value(v: &Value, at: &str, line: &dyn Fn(&str) -> u32) -> Result<Field, Problem> {
        // `{}` nested objects and the short form `size` for `{type: size}`.
        let short = v.as_text().map(|t| Value::map([("type", Value::text(t))]));
        let v = short.as_ref().unwrap_or(v);
        let m = v.as_map().ok_or_else(|| problem(at, "a field is a map or a type name"))?;
        only(
            m,
            at,
            &[
                "type",
                "required",
                "default",
                "onChange",
                "growOnly",
                "smallerLoses",
                "readable",
                "since",
                "min",
                "max",
                "values",
                "kinds",
                "of",
                "fields",
                "about",
                "links",
                "like",
                "one",
                "form",
            ],
        )?;
        let int = |k: &str, d: i64| v.get(k).and_then(Value::as_int).unwrap_or(d);
        let texts = |k: &str| -> Vec<String> {
            v.get(k)
                .and_then(Value::as_list)
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_text().map(str::to_owned))
                .collect()
        };
        let inner = || -> Result<Box<Field>, Problem> {
            let p = join(at, "of");
            Ok(Box::new(Field::from_value(v.get("of").ok_or_else(|| problem(&p, "is missing"))?, &p, line)?))
        };
        let ty = match v.get("type").and_then(Value::as_text).unwrap_or("") {
            "any" => Type::Any,
            "bool" => Type::Bool,
            "number" => Type::Number,
            "int" => Type::Int { min: int("min", 0), max: int("max", i64::MAX) },
            "text" => Type::Text { max: int("max", 4096) as usize },
            "enum" => Type::Enum(texts("values")),
            "size" => Type::Size,
            "cpu" => Type::Cpu,
            "duration" => Type::Duration,
            "count" => Type::Count,
            "ref" => Type::Ref(texts("kinds")),
            "list" => Type::List(inner()?),
            "map" => Type::Map(inner()?),
            "object" => {
                let p = join(at, "fields");
                let f = v.get("fields").and_then(Value::as_map).ok_or_else(|| problem(&p, "is missing"))?;
                Type::Object(object_fields(f, &p, line)?)
            }
            "either" => {
                let p = join(at, "of");
                let l = v.get("of").and_then(Value::as_list).ok_or_else(|| problem(&p, "is a list"))?;
                let one = |(i, x)| Field::from_value(x, &join(&p, &format!("{i}")), line);
                Type::Either(l.iter().enumerate().map(one).collect::<Result<_, _>>()?)
            }
            t => return Err(problem(at, format!("unknown type `{t}`"))),
        };
        let form = match v.get("form").and_then(Value::as_text) {
            None => None,
            Some(t) => Some(
                Form::ALL
                    .iter()
                    .find(|f| f.0 == t)
                    .ok_or_else(|| problem(&join(at, "form"), "is not known"))?
                    .1,
            ),
        };
        let on_change = match v.get("onChange") {
            None => None,
            Some(x) => Some(x.parse().map_err(|_| problem(&join(at, "onChange"), "is not a known rule"))?),
        };
        Ok(Field {
            ty,
            required: v.get("required").and_then(Value::as_bool).unwrap_or(false),
            default: v.get("default").cloned(),
            on_change,
            grow_only: v.get("growOnly").and_then(Value::as_bool).unwrap_or(false),
            smaller_loses: v.get("smallerLoses").and_then(Value::as_text).map(str::to_owned),
            readable: v.get("readable").and_then(Value::as_bool).unwrap_or(true),
            since: int("since", 1) as u32,
            order: 0,
            about: v.get("about").and_then(Value::as_text).unwrap_or("").into(),
            links: v.get("links").and_then(Value::as_bool).unwrap_or(false),
            like: match v.get("like") {
                Some(Value::List(l)) => l.first().and_then(Value::as_text).map(|t| (t.to_owned(), true)),
                x => x.and_then(Value::as_text).map(|t| (t.to_owned(), false)),
            },
            one: v.get("one").and_then(Value::as_bool).unwrap_or(false),
            form,
            ..Field::default()
        })
    }
    /// Mistakes in a value, with their paths below `at`.
    pub fn problems(&self, v: &Value, at: &str) -> Vec<Problem> {
        let mut bad = vec![];
        self.check(v, at, &mut bad);
        bad
    }
    /// The type behind any sharing.
    pub fn shape(&self) -> &Type {
        let mut f = self;
        while let Type::Shared(p) = &f.ty {
            // An empty part is a mistake of whoever built it. `Any` accepts everything.
            let Some(inner) = p.0.get() else { return &Type::Any };
            f = inner;
        }
        &f.ty
    }
    /// The description of a dotted path. Numbers step into lists.
    pub fn at(&self, path: &str) -> Option<&Field> {
        path.split('.').filter(|p| !p.is_empty()).try_fold(self, |f, p| match f.shape() {
            Type::Object(m) => m.get(p),
            Type::List(i) | Type::Map(i) => Some(&**i),
            _ => None,
        })
    }

    fn check(&self, v: &Value, at: &str, bad: &mut Vec<Problem>) -> Value {
        let want = |bad: &mut Vec<Problem>, what: &str| {
            bad.push(problem(at, format!("needs {what}, found {}", describe(v))));
            v.clone()
        };
        if matches!(v, Value::Unknown { .. }) {
            return v.clone();
        }
        if self.links && Link::of(v).is_some() {
            return v.clone();
        }
        match self.shape() {
            Type::Shared(_) | Type::Any => v.clone(),
            Type::Number => match v {
                Value::Int(_) | Value::Decimal(_) => v.clone(),
                _ => want(bad, "a number"),
            },
            Type::Bool if v.as_bool().is_some() => v.clone(),
            Type::Bool => want(bad, "true or false"),
            Type::Int { min, max } => match v.as_int() {
                Some(i) if (*min..=*max).contains(&i) => v.clone(),
                Some(_) => want(bad, &format!("a number from {min} to {max}")),
                None => want(bad, "a whole number"),
            },
            Type::Either(all) => {
                let tries: Vec<_> = all
                    .iter()
                    .map(|f| {
                        let mut bad = vec![];
                        (f.check(v, at, &mut bad), bad, f)
                    })
                    .collect();
                if let Some(t) = tries.iter().find(|t| t.1.is_empty()) {
                    return t.0.clone();
                }
                // A map was meant as the one that takes maps, and its own mistakes say more.
                let map = v.as_map().and_then(|m| {
                    let inside = |t: &&(Value, Vec<Problem>, &Field)| {
                        matches!(t.2.shape(), Type::Object(f) if m.keys().any(|k| f.contains_key(k)))
                    };
                    tries.iter().find(inside)
                });
                if let Some(t) = map {
                    bad.extend(t.1.iter().cloned());
                    return v.clone();
                }
                want(bad, &all.iter().map(Field::short).collect::<Vec<_>>().join(" or "))
            }
            Type::Text { max } => match v.as_text() {
                Some(s) if s.len() <= *max && self.form.is_some_and(|f| !f.fits(s)) => {
                    want(bad, self.form.map_or("", Form::needs))
                }
                Some(s) if s.len() <= *max => v.clone(),
                Some(_) => want(bad, &format!("at most {max} bytes of text")),
                None => want(bad, "text (put it in quotes)"),
            },
            Type::Enum(all) => match v.as_text() {
                Some(s) if all.iter().any(|a| a == s) => v.clone(),
                Some(s) if let Some(n) = nearest(s, all.iter()) => {
                    want(bad, &format!("one of {}", all.join(", ")));
                    bad.last_mut().expect("just added").what += &format!(". Did you mean `{n}`?");
                    v.clone()
                }
                _ => want(bad, &format!("one of {}", all.join(", "))),
            },
            Type::Size => self.amount(v, units::size, "a size such as 512Mi", bad, at),
            Type::Duration => self.amount(v, units::duration, "a time such as 30s", bad, at),
            Type::Cpu => match v.as_int() {
                Some(i) if i >= 0 => v.clone(),
                _ => self.amount(v, units::cpu, "CPUs such as 2 or 500m", bad, at),
            },
            Type::Count => match v.as_int() {
                Some(i) if i >= 0 => v.clone(),
                _ => self.amount(v, units::share, "a number or a share such as 25%", bad, at),
            },
            Type::Ref(kinds) => match v.as_text().and_then(|s| s.split_once('/')) {
                Some((k, n)) if !n.is_empty() && (kinds.is_empty() || kinds.iter().any(|a| a == k)) => {
                    v.clone()
                }
                _ if kinds.is_empty() => want(bad, "a reference such as Postgres/orders"),
                _ => want(bad, &format!("a reference to {}", kinds.join(" or "))),
            },
            Type::List(f) => match v.as_list() {
                Some(l) => Value::List(
                    l.iter().enumerate().map(|(i, x)| f.check(x, &join(at, &i.to_string()), bad)).collect(),
                ),
                None => want(bad, "a list"),
            },
            Type::Map(f) => match v.as_map() {
                Some(m) => {
                    Value::Map(m.iter().map(|(k, x)| (k.clone(), f.check(x, &join(at, k), bad))).collect())
                }
                None => want(bad, "a map"),
            },
            Type::Object(fields) => {
                let empty = Map::new();
                let m = match v {
                    Value::Map(m) => m,
                    Value::Null => &empty,
                    _ => return want(bad, "a map"),
                };
                let mut out = Map::new();
                for (k, x) in m {
                    let p = join(at, k);
                    match fields.get(k) {
                        Some(f) if f.since > BUILD => bad.push(problem(
                            &p,
                            format!("is not supported yet. It comes with build {}", f.since),
                        )),
                        Some(f) => {
                            out.insert(k.clone(), f.check(x, &p, bad));
                        }
                        None => bad.push(problem(
                            &p,
                            match nearest(k, fields.keys()) {
                                Some(n) => format!("is not known. Did you mean `{n}`?"),
                                None => "is not known".into(),
                            },
                        )),
                    }
                }
                for (k, f) in fields.iter().filter(|(k, f)| !m.contains_key(*k) && f.since <= BUILD) {
                    let p = join(at, k);
                    if let Some(d) = &f.default {
                        out.insert(k.clone(), f.check(d, &p, bad));
                    } else if f.required {
                        bad.push(problem(&p, "is required"));
                    }
                }
                if self.one && m.len() != 1 {
                    let mut known: Vec<_> = fields.iter().filter(|f| f.1.since <= BUILD).collect();
                    known.sort_by_key(|f| f.1.order);
                    let known: Vec<&str> = known.into_iter().map(|f| f.0.as_str()).collect();
                    bad.push(problem(at, format!("needs exactly one of {}", known.join(", "))));
                }
                Value::Map(out)
            }
        }
    }
    fn amount(
        &self,
        v: &Value,
        read: fn(&str) -> Option<u64>,
        what: &str,
        bad: &mut Vec<Problem>,
        at: &str,
    ) -> Value {
        // `size: 1024` is written as a number in files.
        let ok = match v {
            Value::Text(s) => read(s).is_some(),
            Value::Int(i) => read(&i.to_string()).is_some(),
            _ => false,
        };
        if !ok {
            bad.push(problem(at, format!("needs {what}, found {}", describe(v))));
        }
        v.clone()
    }

    /// The number behind typed text, for comparison.
    fn number(&self, v: &Value) -> Option<u64> {
        let s = match v {
            Value::Text(s) => s.clone(),
            Value::Int(i) => i.to_string(),
            _ => return None,
        };
        match self.shape() {
            Type::Size => units::size(&s),
            Type::Cpu => units::cpu(&s),
            Type::Duration => units::duration(&s),
            Type::Int { .. } => s.parse().ok(),
            Type::Count if !s.ends_with('%') => s.parse().ok(),
            _ => None,
        }
    }
    fn same(&self, a: &Value, b: &Value) -> bool {
        a == b
            || self.compare != Compare::Exact && cloud::same(self.compare, a, b) == Some(true)
            || matches!((self.number(a), self.number(b)), (Some(x), Some(y)) if x == y)
    }

    fn changes(&self, a: &Value, b: &Value, at: &str, outer: OnChange, out: &mut Vec<Change>) {
        if self.same(a, b) {
            return;
        }
        let rule = self.on_change.unwrap_or(outer);
        match (self.shape(), a, b) {
            (Type::Object(fields), Value::Map(x), Value::Map(y)) => {
                for (k, f) in fields {
                    let (p, q) = (x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null));
                    f.changes(p, q, &join(at, k), rule, out);
                }
            }
            (Type::Map(f), Value::Map(x), Value::Map(y)) => {
                let keys: std::collections::BTreeSet<&String> = x.keys().chain(y.keys()).collect();
                for k in keys {
                    let (p, q) = (x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null));
                    f.changes(p, q, &join(at, k), rule, out);
                }
            }
            (Type::List(f), Value::List(x), Value::List(y)) if x.len() == y.len() => {
                for (i, (p, q)) in x.iter().zip(y).enumerate() {
                    f.changes(p, q, &join(at, &i.to_string()), rule, out);
                }
            }
            _ => {
                let smaller = match (self.number(a), self.number(b)) {
                    (Some(x), Some(y)) => y < x,
                    _ => *b == Value::Null,
                };
                // A whole object that comes or goes has fields inside, and their rules count as well.
                let mut inside = vec![];
                let none = Value::Map(Default::default());
                match (a, b) {
                    (Value::Map(_), Value::Null) => self.changes(a, &none, at, outer, &mut inside),
                    (Value::Null, Value::Map(_)) => self.changes(&none, b, at, outer, &mut inside),
                    _ => {}
                }
                // That it goes is no smaller size, so it is not refused. But what was in it is gone.
                let grown = inside.iter().any(|c| c.on_change == OnChange::Refused);
                let lost = inside.iter().find(|c| c.loss.is_loss()).map(|c| c.loss.clone());
                let lost = lost.or_else(|| grown.then_some(Loss::Data)).filter(|_| *b == Value::Null);
                let anew = inside.iter().any(|c| c.on_change == OnChange::Replace);
                let on_change = match rule {
                    _ if self.grow_only && smaller => OnChange::Refused,
                    OnChange::InPlace | OnChange::TryInPlace if anew => OnChange::Replace,
                    r => r,
                };
                let loss = match &self.smaller_loses {
                    Some(w) if smaller => Loss::Named(w.clone()),
                    _ if let Some(l) = lost => l,
                    _ if on_change == OnChange::Replace => Loss::Data,
                    _ => Loss::Nothing,
                };
                out.push(Change {
                    path: at.into(),
                    before: a.clone(),
                    after: b.clone(),
                    on_change,
                    loss,
                    readable: self.readable,
                });
            }
        }
    }

    fn strip(&self, v: &Value) -> Value {
        match (self.shape(), v) {
            (Type::Object(fields), Value::Map(m)) => Value::Map(
                m.iter()
                    .filter_map(|(k, x)| match fields.get(k) {
                        Some(f) if f.default.as_ref().is_some_and(|d| f.same(d, x)) => None,
                        Some(f) => Some((k.clone(), f.strip(x))),
                        None => Some((k.clone(), x.clone())),
                    })
                    .collect(),
            ),
            (Type::Map(f), Value::Map(m)) => {
                Value::Map(m.iter().map(|(k, x)| (k.clone(), f.strip(x))).collect())
            }
            (Type::List(f), Value::List(l)) => Value::List(l.iter().map(|x| f.strip(x)).collect()),
            _ => v.clone(),
        }
    }
}

impl Field {
    /// The type in a few words, for people.
    pub fn short(&self) -> String {
        match self.shape() {
            Type::Any | Type::Shared(_) => match &self.like {
                Some((p, false)) => p.clone(),
                Some((p, true)) => format!("a list of {p}"),
                None => "any data".into(),
            },
            Type::Number => "a number".into(),
            Type::Bool => "true or false".into(),
            Type::Int { min, max } if *max == i64::MAX => format!("a number from {min}"),
            Type::Int { min, max } => format!("a number from {min} to {max}"),
            Type::Text { .. } => match self.form {
                Some(f) => f.needs().split([':', ',']).next().unwrap_or_default().into(),
                None => "text".into(),
            },
            Type::Enum(v) => v.join(" | "),
            Type::Size => "a size such as 512Mi".into(),
            Type::Cpu => "CPUs such as 500m".into(),
            Type::Duration => "a time such as 30s".into(),
            Type::Count => "a number or a share such as 25%".into(),
            Type::Ref(k) if k.is_empty() => "a reference such as Postgres/orders".into(),
            Type::Ref(k) => format!("a reference to {}", k.join(" or ")),
            Type::List(f) => format!("a list of {}", f.short()),
            Type::Map(f) => format!("a map of {}", f.short()),
            Type::Object(m) => {
                let mut l: Vec<_> = m.iter().collect();
                l.sort_by_key(|f| f.1.order);
                let names: Vec<&str> = l.iter().map(|f| f.0.as_str()).take(3).collect();
                let more = if m.len() > 3 { ", …" } else { "" };
                format!("{{{}{more}}}", names.join(", "))
            }
            Type::Either(l) => l.iter().map(Field::short).collect::<Vec<_>>().join(" or "),
        }
    }
}

fn describe(v: &Value) -> String {
    match v {
        Value::Null => "nothing".into(),
        Value::Bool(b) => format!("`{b}`"),
        Value::Int(i) => format!("the number {i}"),
        Value::Decimal(s) => format!("the number {s}"),
        Value::Text(s) if s.chars().count() <= 40 => format!("`{s}`"),
        Value::Text(_) => "a long text".into(),
        Value::Bytes(_) => "bytes".into(),
        Value::List(_) => "a list".into(),
        Value::Map(_) => "a map".into(),
        Value::Unknown { .. } => "an unknown value".into(),
        Value::Secret { .. } => "a secret".into(),
    }
}

/// The word that was probably meant.
pub fn nearest<'a>(k: &str, all: impl Iterator<Item = &'a String>) -> Option<&'a String> {
    all.map(|a| (distance(k, a), a))
        .filter(|(d, a)| *d <= 1 + k.len() / 4 || *d == 2 && same_letters(k, a))
        .min_by_key(|(d, _)| *d)
        .map(|x| x.1)
}
/// One of them is probably the other one with a slip of the finger. Stricter than `nearest`: people also give
/// names that are alike on purpose, such as `web-1` and `web-2`.
pub fn slip(a: &str, b: &str) -> bool {
    let letters = |s: &str| s.chars().filter(|c| !c.is_ascii_digit()).collect::<String>();
    let d = distance(a, b);
    a.len().min(b.len()) > 3 && letters(a) != letters(b) && (d == 1 || d == 2 && same_letters(a, b))
}
/// Two letters that changed places, as in `wbe`.
fn same_letters(a: &str, b: &str) -> bool {
    let sorted = |s: &str| {
        let mut l: Vec<char> = s.to_lowercase().chars().collect();
        l.sort_unstable();
        l
    };
    sorted(a) == sorted(b)
}
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.to_lowercase().chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.to_lowercase().chars().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let best = (diag + usize::from(x != *y)).min(row[j] + 1).min(row[j + 1] + 1);
            diag = std::mem::replace(&mut row[j + 1], best);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volume() -> Definition {
        let j = serde_json::json!({
            "definition": "core/Volume", "version": "1.0.0", "holdsData": true,
            "spec": {
                "size": {"type": "size", "required": true, "growOnly": true},
                "filesystem": {"type": "enum", "values": ["ext4", "none"], "default": "ext4", "onChange": "refused"},
                "keep": {"type": "duration", "default": "7d", "smallerLoses": "time to undo a delete"},
                "maxSize": {"type": "size", "since": 5},
                "tags": {"type": "map", "of": "text"}
            }
        });
        Definition::from_value(&Value::from_json(&j), &|_| 0).unwrap()
    }
    fn v(j: serde_json::Value) -> Value {
        Value::from_json(&j)
    }

    #[test]
    fn defaults_and_problems() {
        let d = volume();
        let full = d.check(&v(serde_json::json!({"size": "20Gi"}))).unwrap();
        assert_eq!(full.get("filesystem"), Some(&Value::text("ext4")));
        assert_eq!(d.without_defaults(&full), v(serde_json::json!({"size": "20Gi"})));
        let bad =
            d.check(&v(serde_json::json!({"siez": "1Gi", "maxSize": "2Gi", "keep": "soon"}))).unwrap_err();
        let all = bad.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
        for want in
            ["Did you mean `size`", "comes with build 5", "a time such as 30s", "spec.size: is required"]
        {
            assert!(all.contains(want), "{want} not in:\n{all}");
        }
    }
    #[test]
    fn a_whole_object_that_goes_takes_the_rules_inside_along() {
        let j = serde_json::json!({
            "definition": "core/Set", "version": "1.0.0", "holdsData": true,
            "spec": {
                "volumes": {"type": "map", "of": {"type": "object", "fields": {
                    "size": {"type": "size", "growOnly": true},
                    "keep": {"type": "duration", "smallerLoses": "time to undo a delete"}
                }}},
                "log": {"type": "object", "fields": {"level": {"type": "text"}}}
            }
        });
        let d = Definition::from_value(&Value::from_json(&j), &|_| 0).unwrap();
        let full =
            v(serde_json::json!({"volumes": {"data": {"size": "1Gi", "keep": "7d"}}, "log": {"level": "x"}}));
        let less = v(serde_json::json!({"volumes": {}}));
        let c = d.changes(&full, &less);
        let of = |p: &str| c.iter().find(|c| c.path == p).unwrap_or_else(|| panic!("{c:?}"));
        assert_eq!(of("spec.volumes.data").loss, Loss::Named("time to undo a delete".into()));
        assert_ne!(of("spec.volumes.data").on_change, OnChange::Refused);
        assert_eq!(of("spec.log").loss, Loss::Nothing);
        // A new one loses nothing.
        assert!(
            d.changes(&less, &full)
                .iter()
                .all(|c| c.loss == Loss::Nothing && c.on_change == OnChange::InPlace)
        );
    }
    #[test]
    fn changes_follow_the_rules() {
        let d = volume();
        let a = d.check(&v(serde_json::json!({"size": "1024Mi", "tags": {"a": "1"}}))).unwrap();
        let b = d.check(&v(serde_json::json!({"size": "1Gi", "tags": {"a": "1"}}))).unwrap();
        assert!(d.changes(&a, &b).is_empty());
        let c = d
            .check(&v(
                serde_json::json!({"size": "512Mi", "keep": "1d", "filesystem": "none", "tags": {"b": "2"}}),
            ))
            .unwrap();
        let ch = d.changes(&a, &c);
        let by = |p: &str| ch.iter().find(|c| c.path == p).unwrap();
        assert_eq!(by("spec.size").on_change, OnChange::Refused);
        assert_eq!(by("spec.filesystem").on_change, OnChange::Refused);
        assert_eq!(by("spec.keep").loss, Loss::Named("time to undo a delete".into()));
        assert_eq!(by("spec.tags.a").after, Value::Null);
        assert_eq!(ch.len(), 5);
    }
    #[test]
    fn a_form_and_its_pattern_say_the_same() {
        // The patterns are tried by the test of the schemas, which has a reader for them. Here the rules alone.
        for (f, good, bad) in [
            (Form::Path, "/übung/a", "/proc/x"),
            (Form::Path, "/devices", "/a/../b"),
            (Form::User, "1:2", "1:x"),
            (Form::User, "1000", "root"),
            (Form::Name, "a-1", "a-"),
            (Form::File, "aws", ".aws"),
        ] {
            assert!(f.fits(good) && !f.fits(bad), "{f:?}");
        }
    }
    #[test]
    fn either_and_exactly_one() {
        let j = serde_json::json!({
            "definition": "x/Y", "version": "1", "spec": {
                "port": {"type": "either", "of": [
                    {"type": "int", "min": 1, "max": 65535},
                    {"type": "object", "fields": {"port": {"type": "int", "required": true}, "udp": "bool"}}
                ]},
                "source": {"type": "object", "one": true, "fields": {"a": "text", "b": "text"}},
                "mode": {"type": "enum", "values": ["replace", "overlap"]}
            }
        });
        let d = Definition::from_value(&v(j), &|_| 0).unwrap();
        let bad = |j| {
            let l = d.check(&v(j)).err().unwrap_or_default();
            l.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
        };
        assert_eq!(bad(serde_json::json!({"port": 80})), "");
        assert_eq!(bad(serde_json::json!({"port": {"port": 80, "udp": true}, "source": {"a": "x"}})), "");
        let e = bad(serde_json::json!({"port": {"prot": 80, "udp": true}}));
        assert!(e.contains("spec.port.prot: is not known. Did you mean `port`?"), "{e}");
        let e = bad(serde_json::json!({"port": "x"}));
        assert!(e.contains("needs a number from 1 to 65535 or {"), "{e}");
        for s in [serde_json::json!({}), serde_json::json!({"a": "x", "b": "y"})] {
            let e = bad(serde_json::json!({"source": s}));
            assert!(e.contains("spec.source: needs exactly one of a, b"), "{e}");
        }
        assert!(bad(serde_json::json!({"mode": "repalce"})).contains("Did you mean `replace`"));
    }
    #[test]
    fn undeclared_operations_lose_data() {
        let j =
            serde_json::json!({"definition": "x/Y", "version": "1", "spec": {}, "operations": {"zap": {}}});
        let d = Definition::from_value(&v(j), &|_| 0).unwrap();
        assert!(d.operations["zap"].loss.is_loss());
    }
}
