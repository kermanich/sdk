//! Type packages: thousands of definitions in one file, read when one is needed.
//!
//! ```text
//! magic, then: head | strings | index | bodies
//! ```
//! Numbers are LEB128, texts are numbers into the table of strings, the index is sorted by kind.
//! A file is accepted only as a whole and only with the hash that the installation names, so an
//! error while reading a body is a mistake of ours and still never ends the program.
use kermanich_model::{
    Definition, Field, HoldsData, Loss, Maturity, OnChange, PlanLine, Type, Value,
    cloud::{Cloud, Compare, Handler, Tagging},
    definition::{Operation, Part},
    plan::{Action, Certainty},
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

const MAGIC: &[u8; 8] = b"KTYPES\x00\x01";
const ON_CHANGE: [OnChange; 7] = [
    OnChange::InPlace,
    OnChange::NewVersion,
    OnChange::Restart,
    OnChange::Replace,
    OnChange::Migrate,
    OnChange::Refused,
    OnChange::TryInPlace,
];
const COMPARE: [Compare; 6] =
    [Compare::Exact, Compare::Set, Compare::Document, Compare::Lower, Compare::Upper, Compare::Rewritten];
const MATURITY: [Maturity; 3] = [Maturity::Generic, Maturity::Simulated, Maturity::Verified];
const DATA: [HoldsData; 4] = [HoldsData::Missing, HoldsData::Unsure, HoldsData::Yes, HoldsData::No];

/// What the package says about itself.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Head {
    /// `aws`: the engine of this name works on all its kinds.
    pub publisher: String,
    pub version: String,
    /// Where the descriptions came from, with a hash.
    pub source: String,
    /// Types whose entry in the list of types that hold data no person has confirmed. While it is
    /// not 0, engines refuse to write to a real account.
    pub unreviewed: u32,
}

/// One file in memory. Bodies stay encoded until somebody asks for a kind.
pub struct Package {
    pub head: Head,
    pub hash: String,
    bytes: Vec<u8>,
    strings: Vec<(u32, u32)>,
    index: Vec<(u32, u32, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("this type package cannot be read: {0}")]
pub struct BadPackage(pub String);
fn bad<T>(what: &str) -> Result<T, BadPackage> {
    Err(BadPackage(what.into()))
}

// ---- writing ----

#[derive(Default)]
struct Out {
    bytes: Vec<u8>,
}
#[derive(Default)]
struct Strings {
    all: Vec<String>,
    by_text: HashMap<String, u64>,
}
impl Strings {
    fn number(&mut self, s: &str) -> u64 {
        if let Some(n) = self.by_text.get(s) {
            return *n;
        }
        let n = self.all.len() as u64;
        self.all.push(s.into());
        self.by_text.insert(s.into(), n);
        n
    }
}
impl Out {
    fn int(&mut self, mut n: u64) {
        while n >= 0x80 {
            self.bytes.push(n as u8 | 0x80);
            n >>= 7;
        }
        self.bytes.push(n as u8);
    }
    fn signed(&mut self, n: i64) {
        self.int(((n << 1) ^ (n >> 63)) as u64);
    }
    fn text(&mut self, t: &mut Strings, s: &str) {
        let n = t.number(s);
        self.int(n);
    }
    fn texts(&mut self, t: &mut Strings, s: &[String]) {
        self.int(s.len() as u64);
        s.iter().for_each(|s| self.text(t, s));
    }
}
fn place<T: PartialEq>(all: &[T], x: &T) -> u64 {
    all.iter().position(|y| y == x).expect("every value is in its table") as u64
}

/// Parts in the order in which they were first met.
#[derive(Default)]
struct Parts {
    found: Vec<Part>,
    by_address: HashMap<usize, u64>,
}
impl Parts {
    fn number(&mut self, p: &Part) -> u64 {
        let found = &mut self.found;
        *self.by_address.entry(Arc::as_ptr(&p.0) as usize).or_insert_with(|| {
            found.push(p.clone());
            found.len() as u64 - 1
        })
    }
}

fn field(o: &mut Out, t: &mut Strings, parts: &mut Parts, f: &Field) {
    let flags = u64::from(f.required)
        | u64::from(f.links) << 1
        | u64::from(!f.readable) << 2
        | u64::from(f.on_change.is_some()) << 3
        | u64::from(f.usual.is_some()) << 4
        | u64::from(!f.about.is_empty()) << 5
        | u64::from(f.compare != Compare::Exact) << 6
        | u64::from(f.smaller_loses.is_some()) << 7;
    o.int(flags);
    if let Some(c) = &f.on_change {
        o.int(place(&ON_CHANGE, c));
    }
    if let Some(u) = &f.usual {
        let j = u.to_json().map_or_else(|_| "null".into(), |j| j.to_string());
        o.text(t, &j);
    }
    if !f.about.is_empty() {
        o.text(t, &f.about);
    }
    if f.compare != Compare::Exact {
        o.int(place(&COMPARE, &f.compare));
    }
    if let Some(s) = &f.smaller_loses {
        o.text(t, s);
    }
    match &f.ty {
        Type::Any => o.int(0),
        Type::Bool => o.int(1),
        Type::Int { min, max } => {
            o.int(2);
            o.signed(*min);
            o.signed(*max);
        }
        Type::Text { max } => {
            o.int(3);
            o.int(*max as u64);
        }
        Type::Enum(all) => {
            o.int(4);
            o.texts(t, all);
        }
        Type::Number => o.int(5),
        Type::List(f) => {
            o.int(6);
            field(o, t, parts, f);
        }
        Type::Map(f) => {
            o.int(7);
            field(o, t, parts, f);
        }
        Type::Object(m) => {
            o.int(8);
            o.int(m.len() as u64);
            let mut all: Vec<_> = m.iter().collect();
            all.sort_by_key(|(_, f)| f.order);
            for (k, f) in all {
                o.text(t, k);
                field(o, t, parts, f);
            }
        }
        Type::Shared(p) => {
            o.int(9);
            let n = parts.number(p);
            o.int(n);
        }
        // Types of our own definitions. No cloud has them.
        Type::Size | Type::Cpu | Type::Duration | Type::Count | Type::Ref(_) | Type::Either(_) => o.int(0),
    }
}
fn handler(o: &mut Out, t: &mut Strings, h: &Option<Handler>) {
    o.int(h.as_ref().map_or(0, |h| u64::from(h.minutes) + 1));
    if let Some(h) = h {
        o.texts(t, &h.permissions);
    }
}
fn body(t: &mut Strings, d: &Definition) -> Vec<u8> {
    let mut o = Out::default();
    let c = d.cloud.as_deref().cloned().unwrap_or_default();
    o.text(t, &d.about);
    o.int(d.name_max as u64);
    o.texts(t, &c.identifier);
    o.texts(t, &c.given);
    o.texts(t, &c.list_needs);
    o.int(
        u64::from(c.we_name_it)
            | u64::from(c.tags.on_create) << 1
            | u64::from(c.tags.updatable) << 2
            | u64::from(c.tags.as_map) << 3
            | u64::from(c.read_only.is_some()) << 4
            | u64::from(c.reviewed) << 5,
    );
    o.text(t, &c.tags.property);
    if let Some(r) = &c.read_only {
        o.text(t, r);
    }
    for h in [&c.create, &c.read, &c.update, &c.delete, &c.list] {
        handler(&mut o, t, h);
    }
    o.int(place(&MATURITY, &c.maturity));
    o.int(place(&DATA, &c.data));
    o.text(t, &c.data_why);
    o.int(d.operations.len() as u64);
    for (k, op) in &d.operations {
        o.text(t, k);
        match &op.loss {
            Loss::Nothing => o.int(0),
            Loss::Data => o.int(1),
            Loss::Named(w) => {
                o.int(2);
                o.text(t, w);
            }
        }
    }
    let mut parts = Parts::default();
    field(&mut o, t, &mut parts, &d.spec);
    // Writing a part can find more of them.
    let mut n = 0;
    let mut tail = Out::default();
    while let Some(p) = parts.found.get(n).cloned() {
        let any = Field::default();
        field(&mut tail, t, &mut parts, p.0.get().unwrap_or(&any));
        n += 1;
    }
    o.int(n as u64);
    o.bytes.extend(tail.bytes);
    o.bytes
}

/// The file for these definitions. Equal input gives equal bytes.
pub fn write(head: &Head, definitions: &[Definition]) -> Vec<u8> {
    let mut t = Strings::default();
    let mut all: Vec<&Definition> = definitions.iter().collect();
    all.sort_by_key(|d| d.kind().to_owned());
    let mut bodies = Vec::new();
    let mut index = Out::default();
    index.int(all.len() as u64);
    for d in all {
        let b = body(&mut t, d);
        index.text(&mut t, d.kind());
        index.int(b.len() as u64);
        bodies.extend(b);
    }
    let mut o = Out { bytes: MAGIC.to_vec() };
    let plain = |o: &mut Out, s: &str| {
        o.int(s.len() as u64);
        o.bytes.extend(s.as_bytes());
    };
    for s in [&head.publisher, &head.version, &head.source] {
        plain(&mut o, s);
    }
    o.int(u64::from(head.unreviewed));
    o.int(t.all.len() as u64);
    t.all.iter().for_each(|s| plain(&mut o, s));
    o.bytes.extend(index.bytes);
    o.bytes.extend(bodies);
    o.bytes
}

// ---- reading ----

struct In<'a> {
    p: &'a Package,
    at: usize,
    end: usize,
    parts: Vec<Part>,
    /// Nesting left. A damaged file must not use up the stack.
    depth: u32,
}
type Got<T> = Result<T, BadPackage>;
fn int(b: &[u8], at: &mut usize, end: usize) -> Got<u64> {
    let mut n = 0u64;
    for shift in (0..64).step_by(7) {
        if *at >= end {
            return bad("it ends too early");
        }
        let x = b[*at];
        *at += 1;
        n |= u64::from(x & 0x7f) << shift;
        if x < 0x80 {
            return Ok(n);
        }
    }
    bad("a number is too long")
}
impl In<'_> {
    fn int(&mut self) -> Got<u64> {
        int(&self.p.bytes, &mut self.at, self.end)
    }
    /// A count of things that take at least one byte each.
    fn count(&mut self) -> Got<usize> {
        let n = self.int()? as usize;
        if n > self.end - self.at { bad("a count is larger than the file") } else { Ok(n) }
    }
    fn signed(&mut self) -> Got<i64> {
        let n = self.int()?;
        Ok((n >> 1) as i64 ^ -((n & 1) as i64))
    }
    fn text(&mut self) -> Got<String> {
        let n = self.int()?;
        self.p.string(n as usize).map(str::to_owned)
    }
    fn texts(&mut self) -> Got<Vec<String>> {
        (0..self.count()?).map(|_| self.text()).collect()
    }
    fn of<T: Copy>(&mut self, all: &[T]) -> Got<T> {
        let n = self.int()? as usize;
        all.get(n).copied().ok_or_else(|| BadPackage("a value is not known".into()))
    }
    fn field(&mut self) -> Got<Field> {
        self.depth = self.depth.checked_sub(1).ok_or_else(|| BadPackage("it is nested too deep".into()))?;
        let flags = self.int()?;
        let has = |n: u32| flags >> n & 1 == 1;
        let mut f = Field { required: has(0), links: has(1), readable: !has(2), ..Field::default() };
        if has(3) {
            f.on_change = Some(self.of(&ON_CHANGE)?);
        }
        if has(4) {
            let j = serde_json::from_str::<serde_json::Value>(&self.text()?);
            f.usual = Some(Value::from_json(&j.map_err(|e| BadPackage(e.to_string()))?));
        }
        if has(5) {
            f.about = self.text()?;
        }
        if has(6) {
            f.compare = self.of(&COMPARE)?;
        }
        if has(7) {
            f.smaller_loses = Some(self.text()?);
        }
        f.ty = match self.int()? {
            0 => Type::Any,
            1 => Type::Bool,
            2 => Type::Int { min: self.signed()?, max: self.signed()? },
            3 => Type::Text { max: self.int()? as usize },
            4 => Type::Enum(self.texts()?),
            5 => Type::Number,
            6 => Type::List(Box::new(self.field()?)),
            7 => Type::Map(Box::new(self.field()?)),
            8 => {
                let n = self.count()?;
                let mut m = BTreeMap::new();
                for order in 0..n {
                    let k = self.text()?;
                    let mut f = self.field()?;
                    f.order = order as u32;
                    m.insert(k, f);
                }
                Type::Object(m)
            }
            9 => {
                let n = self.int()? as usize;
                if n > 100_000 {
                    return bad("a part does not exist");
                }
                if self.parts.len() <= n {
                    self.parts.resize_with(n + 1, Part::default);
                }
                Type::Shared(self.parts[n].clone())
            }
            _ => return bad("a type is not known"),
        };
        self.depth += 1;
        Ok(f)
    }
    fn handler(&mut self) -> Got<Option<Handler>> {
        let n = self.int()?;
        if n == 0 {
            return Ok(None);
        }
        Ok(Some(Handler { minutes: (n - 1) as u32, permissions: self.texts()? }))
    }
    fn definition(&mut self, kind: &str) -> Got<Definition> {
        let about = self.text()?;
        let name_max = self.int()? as usize;
        let mut c = Cloud {
            identifier: self.texts()?,
            given: self.texts()?,
            list_needs: self.texts()?,
            ..Cloud::default()
        };
        let flags = self.int()?;
        c.we_name_it = flags & 1 != 0;
        c.tags = Tagging {
            on_create: flags & 2 != 0,
            updatable: flags & 4 != 0,
            as_map: flags & 8 != 0,
            property: self.text()?,
        };
        c.read_only = if flags & 16 != 0 { Some(self.text()?) } else { None };
        // Packages from before knew no such bit, so their types count as not signed.
        c.reviewed = flags & 32 != 0;
        c.create = self.handler()?;
        c.read = self.handler()?;
        c.update = self.handler()?;
        c.delete = self.handler()?;
        c.list = self.handler()?;
        c.maturity = self.of(&MATURITY)?;
        c.data = self.of(&DATA)?;
        c.data_why = self.text()?;
        let mut operations = BTreeMap::new();
        for _ in 0..self.count()? {
            let k = self.text()?;
            let loss = match self.int()? {
                0 => Loss::Nothing,
                2 => Loss::Named(self.text()?),
                _ => Loss::Data,
            };
            operations.insert(k, Operation { loss, since: 1 });
        }
        let spec = self.field()?;
        for i in 0..self.count()? {
            let f = self.field()?;
            let p = self.parts.get(i).ok_or_else(|| BadPackage("a part is not used".into()))?;
            let _ = p.0.set(f); // Each is set once, because `i` only rises.
        }
        Ok(Definition {
            name: format!("{}/{kind}", self.p.head.publisher),
            version: self.p.head.version.clone(),
            holds_data: c.data.counts_as_yes(),
            name_max,
            about,
            spec,
            operations,
            gives: vec![],
            cloud: Some(Box::new(c)),
        })
    }
}

impl Package {
    pub fn open(bytes: Vec<u8>) -> Result<Package, BadPackage> {
        if !bytes.starts_with(MAGIC) {
            return bad("it is not a type package of this version");
        }
        let hash = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        let end = bytes.len();
        let mut at = MAGIC.len();
        let span = |at: &mut usize| -> Got<(u32, u32)> {
            let n = int(&bytes, at, end)? as usize;
            if n > end - *at || std::str::from_utf8(&bytes[*at..*at + n]).is_err() {
                return bad("a text is damaged");
            }
            let s = (*at as u32, n as u32);
            *at += n;
            Ok(s)
        };
        let mut head = Head::default();
        for s in [&mut head.publisher, &mut head.version, &mut head.source] {
            let (a, n) = span(&mut at)?;
            *s = String::from_utf8_lossy(&bytes[a as usize..(a + n) as usize]).into();
        }
        head.unreviewed = int(&bytes, &mut at, end)? as u32;
        let n = int(&bytes, &mut at, end)? as usize;
        if n > end {
            return bad("a count is larger than the file");
        }
        let strings = (0..n).map(|_| span(&mut at)).collect::<Got<Vec<_>>>()?;
        let n = int(&bytes, &mut at, end)? as usize;
        if n > end {
            return bad("a count is larger than the file");
        }
        let mut index = Vec::with_capacity(n);
        let mut offset = 0;
        for _ in 0..n {
            let name = int(&bytes, &mut at, end)? as u32;
            let len = int(&bytes, &mut at, end)? as u32;
            if name as usize >= strings.len() || len as usize > end {
                return bad("the index is damaged");
            }
            index.push((name, offset, len));
            offset += len;
        }
        if at + offset as usize != end {
            return bad("its length is wrong");
        }
        index.iter_mut().for_each(|x| x.1 += at as u32);
        let p = Package { head, hash, bytes, strings, index };
        if !p.kinds().is_sorted() {
            return bad("the index is not sorted");
        }
        Ok(p)
    }
    fn string(&self, n: usize) -> Got<&str> {
        let (a, n) = *self.strings.get(n).ok_or_else(|| BadPackage("a text is missing".into()))?;
        Ok(std::str::from_utf8(&self.bytes[a as usize..(a + n) as usize]).expect("checked in `open`"))
    }
    pub fn kinds(&self) -> impl Iterator<Item = &str> {
        self.index.iter().map(|x| self.string(x.0 as usize).unwrap_or_default())
    }
    /// `Ok(None)`: the package has no such kind.
    pub fn get(&self, kind: &str) -> Result<Option<Definition>, BadPackage> {
        let found = self.index.binary_search_by(|x| self.string(x.0 as usize).unwrap_or_default().cmp(kind));
        let Ok(i) = found else { return Ok(None) };
        let (_, at, len) = self.index[i];
        let (at, end) = (at as usize, (at + len) as usize);
        let mut r = In { p: self, at, end, parts: vec![], depth: 60 };
        let d = r.definition(kind).map_err(|e| BadPackage(format!("{kind}: {}", e.0)))?;
        if r.at != end {
            return bad(&format!("{kind}: something is left over"));
        }
        Ok(Some(d))
    }
}

/// Everything about one field that decides what is accepted, what happens and what is lost.
fn rules(f: &Field) -> [String; 10] {
    let ty = match f.shape() {
        Type::Object(_) => "an object".into(),
        Type::List(_) => "a list".into(),
        Type::Map(_) => "a map".into(),
        t => format!("{t:?}"),
    };
    let loses =
        f.smaller_loses.as_ref().map_or("smaller loses nothing".into(), |w| format!("smaller loses {w}"));
    [
        ty,
        format!("on change {:?}", f.on_change),
        format!("readable {}", f.readable),
        format!("required {}", f.required),
        format!("may only grow {}", f.grow_only),
        loses,
        format!("default {:?}", f.default),
        format!("compared {:?}", f.compare),
        format!("usual {:?}", f.usual),
        format!("may name another object {}", f.links),
    ]
}
/// What a new package changes for the kinds that are in use. An empty list means: nothing.
pub fn changes(old: &Package, new: &Package, used: &BTreeSet<String>) -> Result<Vec<PlanLine>, BadPackage> {
    let mut out = Vec::new();
    for kind in used {
        let Some(a) = old.get(kind)? else { continue };
        let line = |path: &str, before: String, after: String| {
            let mut l = PlanLine::new(kind, Action::Change);
            (l.path, l.before, l.after) = (path.into(), before.into(), after.into());
            l.why = format!("type package {} -> {}", old.head.version, new.head.version);
            l
        };
        let Some(b) = new.get(kind)? else {
            let mut l = line("", "described".into(), "no longer described".into());
            l.certainty = Certainty::CannotCheck("objects of this kind can no longer be read".into());
            out.push(l);
            continue;
        };
        let data = |d: &Definition| d.cloud.as_ref().map_or(HoldsData::Missing, |c| c.data);
        let seen = out.len();
        if data(&a) != data(&b) {
            out.push(line("holdsData", format!("{:?}", data(&a)), format!("{:?}", data(&b))));
        }
        if a.holds_data != b.holds_data && out.len() == seen {
            out.push(line("holds data", a.holds_data.to_string(), b.holds_data.to_string()));
        }
        for k in a.operations.keys().chain(b.operations.keys()).collect::<BTreeSet<_>>() {
            let show = |d: &Definition| {
                d.operations.get(k).map_or("does not exist".into(), |o| format!("loses {:?}", o.loss))
            };
            if show(&a) != show(&b) {
                out.push(line(&format!("operation {k}"), show(&a), show(&b)));
            }
        }
        let mut pairs = vec![(String::new(), a.spec.clone(), b.spec.clone())];
        // A part can contain itself. Two parts are compared once, where they come first.
        let mut parts = BTreeSet::new();
        while let Some((at, x, y)) = pairs.pop() {
            if let (Type::Shared(p), Type::Shared(q)) = (&x.ty, &y.ty)
                && !parts.insert((Arc::as_ptr(&p.0) as usize, Arc::as_ptr(&q.0) as usize))
            {
                continue;
            }
            match (x.shape(), y.shape()) {
                (Type::Object(m), Type::Object(n)) => {
                    for k in m.keys().chain(n.keys()).collect::<BTreeSet<_>>() {
                        let p = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
                        match (m.get(k), n.get(k)) {
                            (Some(_), None) => out.push(line(&p, "a field".into(), "gone".into())),
                            (None, Some(f)) if f.required => {
                                out.push(line(&p, "not known".into(), "required".into()));
                            }
                            (Some(f), Some(g)) => {
                                for (x, y) in rules(f).into_iter().zip(rules(g)).filter(|(x, y)| x != y) {
                                    out.push(line(&p, x, y));
                                }
                                pairs.push((p, f.clone(), g.clone()));
                            }
                            _ => {}
                        }
                    }
                }
                (Type::List(f), Type::List(g)) | (Type::Map(f), Type::Map(g)) => {
                    pairs.push((format!("{at}.*"), (**f).clone(), (**g).clone()));
                }
                _ => {}
            }
        }
        // Identifiers, tags, handlers and whatever comes later: never silent.
        let rest = |mut d: Definition| {
            d.spec = Field::default(); // Compared above, and shared parts are never equal.
            d
        };
        if out.len() == seen && rest(a) != rest(b) {
            out.push(line("", "described".into(), "described in another way. Compare the schemas".into()));
        }
    }
    out.sort_by(|a, b| (&a.object, &a.path).cmp(&(&b.object, &b.path)));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definition(kind: &str) -> Definition {
        let part = Part::default();
        let text = || Field { ty: Type::Text { max: 100 }, links: true, ..Field::default() };
        let mut inner = BTreeMap::from([("Name".to_owned(), text())]);
        inner.insert("Not".into(), Field { ty: Type::Shared(part.clone()), order: 1, ..Field::default() });
        part.0.set(Field { ty: Type::Object(inner), ..Field::default() }).unwrap();
        let fields = [
            ("Statement", Field { ty: Type::Shared(part), ..Field::default() }),
            (
                "Port",
                Field {
                    ty: Type::Int { min: -1, max: i64::MAX },
                    usual: Some(Value::Int(443)),
                    on_change: Some(OnChange::Replace),
                    compare: Compare::Lower,
                    about: "Where it listens.".into(),
                    readable: false,
                    required: true,
                    ..Field::default()
                },
            ),
            (
                "Rules",
                Field {
                    ty: Type::List(Box::new(Field {
                        ty: Type::Enum(vec!["a".into(), "b".into()]),
                        ..Field::default()
                    })),
                    compare: Compare::Set,
                    ..Field::default()
                },
            ),
        ];
        let mut all = BTreeMap::new();
        for (i, (k, mut f)) in fields.into_iter().enumerate() {
            f.order = i as u32;
            all.insert(k.to_owned(), f);
        }
        let h = Handler { permissions: vec!["x:Do".into()], minutes: 120 };
        Definition {
            name: format!("test/{kind}"),
            version: "1".into(),
            holds_data: true,
            name_max: 63,
            about: "Something.".into(),
            spec: Field {
                ty: Type::Object(all),
                required: true,
                on_change: Some(OnChange::InPlace),
                ..Field::default()
            },
            operations: BTreeMap::from([(
                "zap".into(),
                Operation { loss: Loss::Named("all".into()), since: 1 },
            )]),
            gives: vec![],
            cloud: Some(Box::new(Cloud {
                identifier: vec!["Id".into()],
                given: vec!["Arn".into()],
                create: Some(h),
                data: HoldsData::Unsure,
                data_why: "nobody knows".into(),
                reviewed: true,
                ..Cloud::default()
            })),
        }
    }
    fn head() -> Head {
        Head { publisher: "test".into(), version: "1".into(), source: "s".into(), unreviewed: 7 }
    }

    #[test]
    fn round_trip_with_a_type_that_contains_itself() {
        let all = [definition("T::B"), definition("T::A")];
        let bytes = write(&head(), &all);
        assert_eq!(bytes, write(&head(), &all));
        let p = Package::open(bytes).unwrap();
        assert_eq!((p.kinds().collect::<Vec<_>>(), &p.head), (vec!["T::A", "T::B"], &head()));
        let d = p.get("T::A").unwrap().unwrap();
        let want = definition("T::A");
        assert_eq!((&d.name, &d.cloud, &d.operations), (&want.name, &want.cloud, &want.operations));
        for path in ["Port", "Rules"] {
            assert_eq!(d.spec.at(path), want.spec.at(path));
        }
        let deep = d.spec.at("Statement.Not.Not.Not.Name").unwrap();
        assert!(deep.links && matches!(deep.ty, Type::Text { max: 100 }));
        let v = Value::from_json(&serde_json::json!({"Port": 1, "Statement": {"Not": {"Nmae": "x"}}}));
        assert!(d.check(&v).unwrap_err()[0].what.contains("Did you mean `Name`"));
        assert_eq!(p.get("T::C").unwrap(), None);
    }
    #[test]
    fn damage_is_noticed_and_never_panics() {
        let bytes = write(&head(), &[definition("T::A")]);
        for end in 0..bytes.len() {
            assert!(Package::open(bytes[..end].to_vec()).is_err(), "cut at {end}");
        }
        let mut dice = 7u32;
        for _ in 0..20_000 {
            let mut b = bytes.clone();
            dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = 8 + (dice >> 8) as usize % (b.len() - 8);
            b[at] ^= 1 << (dice & 7);
            if let Ok(p) = Package::open(b) {
                assert_ne!(p.hash, Package::open(bytes.clone()).unwrap().hash);
                let all: Vec<String> = p.kinds().map(str::to_owned).collect();
                all.iter().for_each(|k| drop(p.get(k)));
            }
        }
    }
    #[test]
    fn a_new_package_shows_what_it_changes() {
        let old = Package::open(write(&head(), &[definition("T::A"), definition("T::B")])).unwrap();
        let mut d = definition("T::A");
        d.cloud.as_mut().unwrap().data = HoldsData::No;
        let Type::Object(m) = &mut d.spec.ty else { panic!() };
        m.remove("Rules");
        m.get_mut("Port").unwrap().on_change = None;
        let new = Package::open(write(&Head { version: "2".into(), ..head() }, &[d])).unwrap();
        let used = BTreeSet::from(["T::A".to_owned(), "T::B".into()]);
        let l = changes(&old, &new, &used).unwrap();
        let paths: Vec<_> = l.iter().map(|l| (l.object.as_str(), l.path.as_str())).collect();
        assert_eq!(paths, [("T::A", "Port"), ("T::A", "Rules"), ("T::A", "holdsData"), ("T::B", "")]);
        assert!(changes(&old, &old, &used).unwrap().is_empty());
    }
}
