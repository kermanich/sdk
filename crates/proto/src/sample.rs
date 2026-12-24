//! Makes examples of a message or row: every variant of every enum in it at least once, and every field.
//! They are kept as files, so that each later version can show that it still reads what stood in them.
//!
//! `write` is run by the old programs (see `compat/README.md` in the core repository), `read` by the new.
use crate::wire;
use serde::{
    Serialize,
    de::{self, DeserializeOwned, IntoDeserializer, Visitor},
};
use serde_json::Value as Json;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, fs,
    path::Path,
};

/// Text that types with rules of their own accept.
const TEXTS: [&str; 5] = ["shop", "01jfk3v8m2000000000000000a", "10.0.0.7:7443", "10.0.0.7", "10.0.0.0/24"];

#[derive(Debug)]
struct Error(String);
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
impl de::Error for Error {
    fn custom<T: fmt::Display>(t: T) -> Error {
        Error(t.to_string())
    }
}

#[derive(Clone, Default)]
struct Maker {
    /// Variants that were made.
    used: BTreeSet<(&'static str, usize)>,
    known: BTreeSet<(&'static str, usize)>,
    /// `Role::Tester` for each variant, and `GrantRow.role` or `VolumeWant::Exists.backup` for each field.
    names: BTreeSet<String>,
    /// The variants that are being made, and which enums were met inside of each.
    path: Vec<(&'static str, usize)>,
    holds: BTreeMap<(&'static str, usize), BTreeSet<&'static str>>,
    /// Which text a place takes.
    texts: BTreeMap<String, usize>,
    place: String,
    last_text: Option<String>,
    /// Numbers differ, so that two fields that were swapped are noticed.
    number: u64,
    depth: usize,
    /// How many examples in a row brought nothing new. Each one goes another way.
    stuck: usize,
}
impl Maker {
    fn next(&mut self) -> u64 {
        self.number = self.number % 120 + 1;
        self.number
    }
    fn items(&self) -> usize {
        match self.depth {
            0..6 => 2,
            6..10 => 1,
            _ => 0,
        }
    }
}
/// One value after another from the same maker.
struct Each<'a> {
    m: &'a mut Maker,
    left: usize,
    names: &'static [&'static str],
}
fn inside<T>(m: &mut Maker, f: impl FnOnce(&mut Maker) -> T) -> T {
    m.depth += 1;
    let r = f(m);
    m.depth -= 1;
    r
}
impl<'de> de::SeqAccess<'de> for Each<'_> {
    type Error = Error;
    fn next_element_seed<T: de::DeserializeSeed<'de>>(&mut self, s: T) -> Result<Option<T::Value>, Error> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        s.deserialize(&mut *self.m).map(Some)
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.left)
    }
}
impl<'de> de::MapAccess<'de> for Each<'_> {
    type Error = Error;
    fn next_key_seed<K: de::DeserializeSeed<'de>>(&mut self, s: K) -> Result<Option<K::Value>, Error> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        match self.names.get(self.names.len().wrapping_sub(self.left + 1)) {
            Some(n) => {
                let base = self.m.place.split('.').next().unwrap_or_default().to_owned();
                self.m.place = format!("{base}.{n}");
                s.deserialize((*n).into_deserializer()).map(Some)
            }
            None => {
                let place = std::mem::take(&mut self.m.place);
                self.m.place = format!("{place}/key");
                let r = s.deserialize(&mut *self.m);
                self.m.place = place;
                r.map(Some)
            }
        }
    }
    fn next_value_seed<V: de::DeserializeSeed<'de>>(&mut self, s: V) -> Result<V::Value, Error> {
        let place = self.m.place.clone();
        let r = s.deserialize(&mut *self.m);
        self.m.place = place;
        r
    }
}
struct Variant<'a> {
    m: &'a mut Maker,
    index: usize,
    name: &'static str,
}
impl<'de, 'a> de::EnumAccess<'de> for Variant<'a> {
    type Error = Error;
    type Variant = Variant<'a>;
    fn variant_seed<V: de::DeserializeSeed<'de>>(self, s: V) -> Result<(V::Value, Variant<'a>), Error> {
        let v = s.deserialize(de::value::StrDeserializer::<Error>::new(self.name))?;
        Ok((v, self))
    }
}
impl<'de> de::VariantAccess<'de> for Variant<'_> {
    type Error = Error;
    fn unit_variant(self) -> Result<(), Error> {
        Ok(())
    }
    fn newtype_variant_seed<T: de::DeserializeSeed<'de>>(self, s: T) -> Result<T::Value, Error> {
        self.m.place = format!("{}{}", self.name, self.index);
        inside(self.m, |m| s.deserialize(m))
    }
    fn tuple_variant<V: Visitor<'de>>(self, len: usize, v: V) -> Result<V::Value, Error> {
        self.m.place = format!("{}{}", self.name, self.index);
        inside(self.m, |m| v.visit_seq(Each { m, left: len, names: &[] }))
    }
    fn struct_variant<V: Visitor<'de>>(
        self,
        names: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, Error> {
        let own = self.m.path.last().map(|p| format!("{}::{}", p.0, self.name)).unwrap_or_default();
        self.m.names.extend(names.iter().map(|n| format!("{own}.{n}")));
        self.m.place = format!("{}{}", self.name, self.index);
        inside(self.m, |m| v.visit_map(Each { m, left: names.len(), names }))
    }
}

macro_rules! numbers {
    ($($f:ident $visit:ident $t:ty),*) => {
        $(fn $f<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
            v.$visit(self.next() as $t)
        })*
    };
}
impl<'de> de::Deserializer<'de> for &mut Maker {
    type Error = Error;
    numbers! {
        deserialize_u8 visit_u8 u8, deserialize_u16 visit_u16 u16, deserialize_u32 visit_u32 u32,
        deserialize_u64 visit_u64 u64, deserialize_i8 visit_i8 i8, deserialize_i16 visit_i16 i16,
        deserialize_i32 visit_i32 i32, deserialize_i64 visit_i64 i64, deserialize_f32 visit_f32 f32,
        deserialize_f64 visit_f64 f64
    }
    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
        Err(Error(format!("{} does not say what it wants", self.place)))
    }
    fn deserialize_bool<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_bool(true)
    }
    fn deserialize_char<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_char('x')
    }
    fn deserialize_str<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        self.deserialize_string(v)
    }
    fn deserialize_string<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        let i = *self.texts.entry(self.place.clone()).or_default();
        self.last_text = Some(self.place.clone());
        let t = match i {
            // Two entries of a map need two names.
            0 => format!("{}-{}", TEXTS[0], self.next()),
            1 => {
                let n = self.next();
                let end = |i: u64| b"0123456789abcdefghjkmnpqrstvwxyz"[(n >> (5 * i)) as usize & 31] as char;
                format!("{}{}{}", &TEXTS[1][..24], end(1), end(0))
            }
            i => TEXTS[i].to_owned(),
        };
        v.visit_string(t)
    }
    fn deserialize_bytes<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        self.deserialize_byte_buf(v)
    }
    fn deserialize_byte_buf<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_byte_buf((0..32).collect())
    }
    fn deserialize_option<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        if self.depth > 14 { v.visit_none() } else { v.visit_some(self) }
    }
    fn deserialize_unit<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_unit()
    }
    fn deserialize_unit_struct<V: Visitor<'de>>(self, _: &'static str, v: V) -> Result<V::Value, Error> {
        v.visit_unit()
    }
    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _: &'static str, v: V) -> Result<V::Value, Error> {
        v.visit_newtype_struct(self)
    }
    fn deserialize_seq<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        let left = self.items();
        inside(self, |m| v.visit_seq(Each { m, left, names: &[] }))
    }
    fn deserialize_tuple<V: Visitor<'de>>(self, len: usize, v: V) -> Result<V::Value, Error> {
        inside(self, |m| v.visit_seq(Each { m, left: len, names: &[] }))
    }
    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        len: usize,
        v: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_tuple(len, v)
    }
    fn deserialize_map<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        let left = self.items();
        inside(self, |m| v.visit_map(Each { m, left, names: &[] }))
    }
    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        names: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, Error> {
        self.names.extend(names.iter().map(|n| format!("{name}.{n}")));
        self.place = name.to_owned();
        inside(self, |m| v.visit_map(Each { m, left: names.len(), names }))
    }
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, Error> {
        self.known.extend((0..variants.len()).map(|i| (name, i)));
        self.names.extend(variants.iter().map(|v| format!("{name}::{v}")));
        for p in &self.path {
            self.holds.entry(*p).or_default().insert(name);
        }
        let all = 0..variants.len();
        let fresh = all.clone().find(|i| !self.used.contains(&(name, *i)));
        // Otherwise one that leads to a variant which is still missing.
        let open: BTreeSet<_> = self.known.difference(&self.used).map(|k| k.0).collect();
        let leads = |i: &usize| self.holds.get(&(name, *i)).is_some_and(|h| !h.is_disjoint(&open));
        // The first one may be a dead end, because it lies too deep there. Then it is the turn of the next.
        let ways: Vec<usize> = all.filter(leads).collect();
        let turn = self.stuck.wrapping_mul(2_654_435_761 + 40_502 * self.path.len()) >> 8;
        let way = || ways.get(turn % ways.len().max(1)).copied();
        let index = fresh.or_else(way).filter(|_| self.depth < 24).unwrap_or(0);
        self.used.insert((name, index));
        self.path.push((name, index));
        let r = v.visit_enum(Variant { m: &mut *self, index, name: variants[index] });
        self.path.pop();
        r
    }
    fn deserialize_identifier<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        self.deserialize_string(v)
    }
    fn deserialize_ignored_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_unit()
    }
    fn is_human_readable(&self) -> bool {
        false
    }
}

/// As few examples as possible with every variant of every enum.
pub fn all<T: DeserializeOwned>() -> Vec<T> {
    make().0
}
/// All variants and fields that this type can have, as `words` names them.
pub fn words<T: DeserializeOwned>() -> BTreeSet<String> {
    make::<T>().1
}
fn make<T: DeserializeOwned>() -> (Vec<T>, BTreeSet<String>) {
    let (mut m, mut out) = (Maker::default(), vec![]);
    loop {
        let before = m.used.len();
        let mut tries = 0;
        let made = loop {
            let mut t = m.clone();
            match T::deserialize(&mut t) {
                Ok(v) => break (v, t),
                Err(e) => {
                    // The last text was not what its type wants. This place takes another one from now on.
                    let p = t.last_text.clone().unwrap_or_else(|| panic!("no example: {e}"));
                    let i = t.texts[&p] + 1;
                    tries += 1;
                    assert!(i < TEXTS.len() && tries < 1000, "no text fits {p}: {e}");
                    m.texts.insert(p, i);
                }
            }
        };
        m = made.1;
        if !out.is_empty() && m.used.len() == before {
            if m.known.len() == m.used.len() || m.stuck == 200 {
                break;
            }
            (m.depth, m.place, m.stuck) = (0, String::new(), m.stuck + 1);
            continue;
        }
        (m.depth, m.place, m.stuck) = (0, String::new(), 0);
        out.push(made.0);
    }
    let never: Vec<_> = m.known.difference(&m.used).collect();
    assert!(never.is_empty(), "no example for {never:?}");
    (out, m.names)
}
/// Writes the examples of this version: as they go over a wire, and as text to compare with.
pub fn write<T: DeserializeOwned + Serialize>(to: &Path, name: &str) {
    for (i, x) in all::<T>().iter().enumerate() {
        fs::create_dir_all(to).unwrap();
        fs::write(to.join(format!("{name}.{i:03}.cbor")), wire::encode(x).unwrap()).unwrap();
        fs::write(to.join(format!("{name}.{i:03}.json")), format!("{:#}\n", serde_json::json!(x))).unwrap();
    }
}
/// Reads the examples of another version. What they say has to be there, and more may be. Returns how many
/// were read, and what could not be.
pub fn read<T: DeserializeOwned + Serialize>(from: &Path, name: &str) -> (usize, Vec<String>) {
    let (mut good, mut bad) = (0, vec![]);
    let mut files: Vec<_> = fs::read_dir(from).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    let mine = |p: &&std::path::PathBuf| {
        let n = p.file_name().unwrap().to_string_lossy();
        n.ends_with(".cbor") && n.strip_prefix(name).is_some_and(|r| r.len() == ".000.cbor".len())
    };
    for p in files.iter().filter(mine) {
        let want: Json = serde_json::from_slice(&fs::read(p.with_extension("json")).unwrap()).unwrap();
        let r = match wire::decode::<T>(&fs::read(p).unwrap()) {
            Ok(x) => lacks(&want, &serde_json::json!(x), String::new()),
            Err(e) => Some(e.to_string()),
        };
        match r {
            None => good += 1,
            Some(e) => bad.push(format!("{}: {e}", p.display())),
        }
    }
    (good, bad)
}
/// The first thing in `want` that `is` does not say.
fn lacks(want: &Json, is: &Json, at: String) -> Option<String> {
    match (want, is) {
        (Json::Object(a), Json::Object(b)) => a.iter().find_map(|(k, v)| match b.get(k) {
            Some(x) => lacks(v, x, format!("{at}.{k}")),
            None => Some(format!("{at}.{k} is lost")),
        }),
        (Json::Array(a), Json::Array(b)) if a.len() == b.len() => {
            a.iter().zip(b).enumerate().find_map(|(i, (a, b))| lacks(a, b, format!("{at}[{i}]")))
        }
        (a, b) if a == b => None,
        (a, b) => Some(format!("{at} was {a} and is {b}")),
    }
}

/// Calls a function for each message that goes over a socket or a wire between programs.
#[macro_export]
macro_rules! each_message {
    ($f:ident, $($args:tt)*) => {{
        use $crate::*;
        $f::<client::Request>($($args)*, "client-request");
        $f::<client::Reply>($($args)*, "client-reply");
        $f::<client::Input>($($args)*, "client-input");
        $f::<node::FromNode>($($args)*, "from-node");
        $f::<node::ToNode>($($args)*, "to-node");
        $f::<secrets::Request>($($args)*, "courier-request");
        $f::<secrets::Reply>($($args)*, "courier-reply");
        $f::<engine::Request>($($args)*, "engine-request");
        $f::<engine::Reply>($($args)*, "engine-reply");
        $f::<cloud::BrokerRequest>($($args)*, "broker-request");
        $f::<cloud::BrokerReply>($($args)*, "broker-reply");
        $f::<cloud::BudgetRequest>($($args)*, "budget-request");
        $f::<cloud::BudgetReply>($($args)*, "budget-reply");
        $f::<web::Request>($($args)*, "web-request");
        $f::<web::Reply>($($args)*, "web-reply");
        $f::<cluster::MemberToken>($($args)*, "member-token");
        $f::<join::JoinToken>($($args)*, "join-token");
        $f::<join::JoinRequest>($($args)*, "join-request");
        $f::<join::JoinAnswer>($($args)*, "join-answer");
        $f::<exchange::RunFile>($($args)*, "exchange-run");
        $f::<exchange::RequestFile>($($args)*, "exchange-request");
        $f::<exchange::ResultFile>($($args)*, "exchange-result");
        $f::<exchange::PlanFile>($($args)*, "exchange-plan");
        $f::<exchange::Status>($($args)*, "exchange-status");
    }};
}
