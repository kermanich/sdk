//! What is special about a type that a cloud describes itself: where it lives, what the cloud fills
//! in, and how two ways of writing one value are recognised as equal.
use crate::{Value, value::Map};
use serde::{Deserialize, Serialize};
use std::fmt;

/// How sure we are that the rules of a type are true.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Maturity {
    /// Taken from the cloud's own model and never tried.
    #[default]
    Generic,
    /// Tried against simulations only.
    Simulated,
    /// Every settable field was changed once in a real account.
    Verified,
}
impl Maturity {
    /// Words for plan lines.
    pub fn words(self) -> &'static str {
        match self {
            Maturity::Generic => "cloud model, unverified",
            Maturity::Simulated => "tried against simulations only",
            Maturity::Verified => "verified",
        }
    }
}

/// Whether deleting an object of a type can destroy data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HoldsData {
    /// Nobody has said anything. Counts as yes.
    #[default]
    Missing,
    /// Counts as yes.
    Unsure,
    Yes,
    No,
}
impl HoldsData {
    pub fn counts_as_yes(self) -> bool {
        self != HoldsData::No
    }
}

/// When two values that are written differently mean the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Compare {
    #[default]
    Exact,
    /// Order means nothing.
    Set,
    /// A JSON document, as text or as data.
    Document,
    Lower,
    Upper,
    /// The cloud may rewrite it in a way that we cannot compute.
    Rewritten,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Handler {
    /// Rights that the caller needs.
    pub permissions: Vec<String>,
    /// Longest time in minutes, 0 if the model says nothing.
    pub minutes: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Tagging {
    /// Property that holds the tags, such as `Tags`. Empty: it cannot be tagged.
    pub property: String,
    pub on_create: bool,
    pub updatable: bool,
    /// A map of names to values instead of a list of `{Key, Value}`.
    pub as_map: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Cloud {
    /// Properties that together name one object, in order.
    pub identifier: Vec<String>,
    /// Properties that only the cloud sets. They end up in the status.
    pub given: Vec<String>,
    /// All names in the identifier are chosen by whoever creates it.
    pub we_name_it: bool,
    pub tags: Tagging,
    pub create: Option<Handler>,
    pub read: Option<Handler>,
    pub update: Option<Handler>,
    pub delete: Option<Handler>,
    pub list: Option<Handler>,
    /// Properties that a list needs, such as the cluster of a service.
    pub list_needs: Vec<String>,
    pub maturity: Maturity,
    pub data: HoldsData,
    pub data_why: String,
    /// Why this type can only be read: the importer did not understand something.
    pub read_only: Option<String>,
    /// Somebody signed the group of the list of types that hold data in which this type stands. Without
    /// that nothing of this type is written to a real account.
    pub reviewed: bool,
}

/// Points to a value of another object: `{from: AWS::EC2::VPC/main, field: VpcId, suffix: …}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// `AWS::EC2::VPC/main`
    pub from: String,
    /// Empty: the identifier.
    pub field: String,
    /// Text behind the value, such as `/*` after the ARN of a bucket.
    pub suffix: String,
}
impl Link {
    pub fn of(v: &Value) -> Option<Link> {
        let m = v.as_map()?;
        let text = |k: &str| m.get(k).map_or(Some(""), Value::as_text).map(str::to_owned);
        let from = m.get("from")?.as_text()?;
        let (kind, name) = from.split_once('/')?;
        let known = m.keys().all(|k| matches!(k.as_str(), "from" | "field" | "suffix"));
        (known && !kind.is_empty() && !name.is_empty()).then_some(())?;
        Some(Link { from: from.into(), field: text("field")?, suffix: text("suffix")? })
    }
    pub fn value(&self) -> Value {
        let mut m = Map::from([("from".to_owned(), Value::text(&self.from))]);
        for (k, v) in [("field", &self.field), ("suffix", &self.suffix)] {
            if !v.is_empty() {
                m.insert(k.into(), Value::text(v));
            }
        }
        Value::Map(m)
    }
}
impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.from)?;
        if !self.field.is_empty() {
            write!(f, ".{}", self.field)?;
        }
        f.write_str(&self.suffix)
    }
}
/// Every link inside a value, with its path below `at`.
pub fn links(v: &Value, at: &str, out: &mut Vec<(String, Link)>) {
    if let Some(l) = Link::of(v) {
        return out.push((at.into(), l));
    }
    match v {
        Value::List(l) => l.iter().enumerate().for_each(|(i, x)| links(x, &format!("{at}.{i}"), out)),
        Value::Map(m) => m.iter().for_each(|(k, x)| links(x, &format!("{at}.{k}"), out)),
        _ => {}
    }
}

/// A document in one form: text is parsed, a list with one element becomes that element, lists whose
/// order means nothing are sorted, and the many ways to write a number or a truth value become one.
///
/// In AWS policies `"Action": "a"` and `"Action": ["a"]` are the same, and so are the account ID
/// and the full name of its root as a principal.
pub fn document(v: &Value) -> Value {
    let parsed = match v {
        Value::Text(s) if s.trim_start().starts_with(['{', '[']) => {
            serde_json::from_str(s).ok().map(|j: serde_json::Value| Value::from_json(&j))
        }
        _ => None,
    };
    plain(parsed.as_ref().unwrap_or(v), "")
}
fn plain(v: &Value, key: &str) -> Value {
    match v {
        Value::Map(m) => Value::Map(m.iter().map(|(k, x)| (k.clone(), plain(x, k))).collect()),
        Value::List(l) => {
            let mut l: Vec<Value> = l.iter().map(|x| plain(x, key)).collect();
            // The order of anything else, such as containers of a task, may mean something.
            let set = matches!(
                key,
                "Action"
                    | "NotAction"
                    | "Resource"
                    | "NotResource"
                    | "AWS"
                    | "Service"
                    | "Federated"
                    | "CanonicalUser"
                    | "Statement"
            );
            if set || l.iter().all(|x| matches!(x, Value::Text(_))) && in_condition(key) {
                l.sort();
                l.dedup();
            }
            if l.len() == 1 && (set || in_condition(key)) { l.remove(0) } else { Value::List(l) }
        }
        Value::Bool(b) if in_condition(key) => Value::text(b.to_string()),
        Value::Int(i) if in_condition(key) => Value::text(i.to_string()),
        Value::Text(s) if key == "AWS" => Value::text(account_of(s).unwrap_or(s)),
        _ => v.clone(),
    }
}
/// Keys of policy conditions look like `aws:SourceArn`.
fn in_condition(key: &str) -> bool {
    key.contains(':')
}
fn account_of(arn: &str) -> Option<&str> {
    let mut p = arn.splitn(6, ':');
    let (a, _, iam, _, account, rest) = (p.next()?, p.next()?, p.next()?, p.next()?, p.next()?, p.next()?);
    (a == "arn" && iam == "iam" && rest == "root").then_some(account)
}

/// Equal under this rule. `None`: the cloud rewrites it, so nobody can say.
pub fn same(rule: Compare, a: &Value, b: &Value) -> Option<bool> {
    if a == b || loose(a, b) {
        return Some(true);
    }
    let lower = |v: &Value| v.as_text().map(str::to_lowercase);
    match rule {
        Compare::Exact => Some(false),
        Compare::Set => Some(match (a, b) {
            (Value::List(x), Value::List(y)) => {
                let sorted = |l: &[Value]| {
                    let mut l: Vec<Value> = l.iter().map(tidy).collect();
                    l.sort();
                    l
                };
                sorted(x) == sorted(y)
            }
            _ => false,
        }),
        Compare::Document => Some(document(a) == document(b)),
        Compare::Lower | Compare::Upper => Some(lower(a).is_some() && lower(a) == lower(b)),
        Compare::Rewritten => None,
    }
}
/// `"443"` and `443`, `"true"` and `true`: the cloud answers with either.
fn loose(a: &Value, b: &Value) -> bool {
    matches!((scalar(a), scalar(b)), (Some(x), Some(y)) if x == y)
}
fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::Bool(b) => Some(b.to_string()),
        Value::Int(i) => Some(i.to_string()),
        Value::Text(s) => Some(s.clone()),
        Value::Decimal(s) => Some(if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').into()
        } else {
            s.clone()
        }),
        _ => None,
    }
}
/// The same value with every number and truth value as text, for comparing whole lists.
pub fn tidy(v: &Value) -> Value {
    match v {
        Value::Map(m) => Value::Map(m.iter().map(|(k, x)| (k.clone(), tidy(x))).collect()),
        Value::List(l) => Value::List(l.iter().map(tidy).collect()),
        _ => scalar(v).map_or_else(|| v.clone(), Value::Text),
    }
}

/// Did a line of a plan come true? `path` is without `spec.`. `None`: nobody can tell from this
/// reading.
pub fn came_true(
    d: &crate::Definition,
    path: &str,
    before: &Value,
    after: &Value,
    real: &Value,
) -> Option<bool> {
    let tags = d.cloud.as_ref().map(|c| c.tags.property.as_str()).filter(|t| !t.is_empty());
    // The owner mark is in the same list, and tools of the cloud add tags of their own.
    if tags == Some(path) {
        let pairs = |v: &Value| -> Vec<(Value, Value)> {
            match v {
                Value::List(l) => {
                    l.iter().filter_map(|t| Some((tidy(t.get("Key")?), tidy(t.get("Value")?)))).collect()
                }
                Value::Map(m) => m.iter().map(|(k, v)| (Value::text(k), tidy(v))).collect(),
                _ => vec![],
            }
        };
        let (want, old, now) = (pairs(after), pairs(before), pairs(real.get(path).unwrap_or(&Value::Null)));
        let gone = old.iter().filter(|o| !want.iter().any(|w| w.0 == o.0));
        return Some(want.iter().all(|w| now.contains(w)) && gone.into_iter().all(|o| !now.contains(o)));
    }
    if let Some(key) = tags.and_then(|t| path.strip_prefix(t)?.strip_prefix('.')) {
        let all = real.get(tags?).cloned().unwrap_or_default();
        let found = match &all {
            Value::List(l) => l
                .iter()
                .find(|t| t.get("Key").and_then(Value::as_text) == Some(key))
                .and_then(|t| t.get("Value")),
            Value::Map(m) => m.get(key),
            _ => None,
        };
        return Some(found.map_or(*after == Value::Null, |f| tidy(f) == tidy(after)));
    }
    if let Some(f) = d.spec.at(path).filter(|f| is_settings(path, f) && after.as_list().is_some()) {
        return covers(f, after, &settings(after, real.get(path).unwrap_or(&Value::Null)));
    }
    step(&d.spec, &path.split('.').collect::<Vec<_>>(), before, after, Some(real))
}
fn step(
    f: &crate::Field,
    path: &[&str],
    before: &Value,
    after: &Value,
    real: Option<&Value>,
) -> Option<bool> {
    use crate::Type;
    let Some((first, rest)) = path.split_first() else {
        let none = Value::Null;
        let real = real.unwrap_or(&none);
        // What nobody writes any more gets a value that the cloud chooses.
        return if *after == Value::Null && *real != Value::Null { None } else { covers(f, after, real) };
    };
    match (f.shape(), real) {
        (Type::Object(m), _) => {
            step(m.get(*first)?, rest, before, after, real.and_then(|r| r.as_map()?.get(*first)))
        }
        (Type::Map(i), _) => step(i, rest, before, after, real.and_then(|r| r.as_map()?.get(*first))),
        // Without an order the number of an element says nothing about where it is now.
        (Type::List(i), Some(Value::List(l))) if f.compare == Compare::Set => {
            let one = |x: &Value| step(i, rest, before, after, Some(x));
            if rest.is_empty() && *after == Value::Null {
                return Some(!l.iter().any(|x| covers(i, before, x) == Some(true)));
            }
            let all: Vec<Option<bool>> = l.iter().map(one).collect();
            if all.contains(&Some(true)) {
                Some(true)
            } else if all.contains(&None) {
                None
            } else {
                Some(false)
            }
        }
        (Type::List(i), Some(Value::List(l))) => {
            step(i, rest, before, after, l.get(first.parse::<usize>().ok()?))
        }
        (Type::List(_), _) => Some(*after == Value::Null),
        _ => None,
    }
}
/// A list of settings by name, such as `LoadBalancerAttributes`. The cloud shows all that exist, also those
/// that nobody wrote, so only the written ones are compared.
pub fn is_settings(property: &str, f: &crate::Field) -> bool {
    use crate::Type;
    let Type::List(i) = f.shape() else { return false };
    let Type::Object(m) = i.shape() else { return false };
    property.ends_with("Attributes") && m.len() == 2 && m.contains_key("Key") && m.contains_key("Value")
}
/// The settings of `real` that `wanted` names, in the order of `wanted`.
pub fn settings(wanted: &Value, real: &Value) -> Value {
    let key = |v: &Value| v.get("Key").cloned();
    let real = real.as_list().unwrap_or_default();
    let named = |w: &Value| real.iter().find(|r| key(r) == key(w)).cloned();
    Value::List(wanted.as_list().unwrap_or_default().iter().filter_map(named).collect())
}
/// Everything that is wanted is there. What the cloud adds does not count.
fn covers(f: &crate::Field, wanted: &Value, real: &Value) -> Option<bool> {
    use crate::Type;
    // What a link means is known only to who resolved it.
    if !f.readable || !wanted.is_known() || Link::of(wanted).is_some() {
        return None;
    }
    if f.compare == Compare::Document {
        let mut inside = vec![];
        links(wanted, "", &mut inside);
        return if inside.is_empty() { same(f.compare, wanted, real) } else { None };
    }
    let all = |x: Vec<Option<bool>>| {
        if x.contains(&Some(false)) {
            Some(false)
        } else if x.contains(&None) {
            None
        } else {
            Some(true)
        }
    };
    match (f.shape(), wanted, real) {
        (Type::Object(m), Value::Map(a), Value::Map(b)) => all(a
            .iter()
            .filter_map(|(k, v)| Some(covers(m.get(k)?, v, b.get(k).unwrap_or(&Value::Null))))
            .collect()),
        (Type::List(i), Value::List(a), Value::List(b)) if f.compare == Compare::Set => {
            let one = |w: &Value| {
                let x: Vec<Option<bool>> = b.iter().map(|r| covers(i, w, r)).collect();
                if x.contains(&Some(true)) {
                    Some(true)
                } else if x.contains(&None) {
                    None
                } else {
                    Some(false)
                }
            };
            if a.len() != b.len() { Some(false) } else { all(a.iter().map(one).collect()) }
        }
        (Type::List(i), Value::List(a), Value::List(b)) => {
            if a.len() != b.len() {
                Some(false)
            } else {
                all(a.iter().zip(b).map(|(x, y)| covers(i, x, y)).collect())
            }
        }
        _ => same(f.compare, wanted, real),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(s: &str) -> Value {
        Value::from_json(&serde_json::from_str(s).unwrap())
    }
    #[test]
    fn policies_are_compared_by_meaning() {
        let a = v(
            r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:Get*","s3:List*"],"Principal":{"AWS":"arn:aws:iam::123456789012:root"},"Resource":"*"}]}"#,
        );
        let b = Value::text(
            r#"{"Statement":{"Action":["s3:List*","s3:Get*"],"Resource":["*"],"Effect":"Allow","Principal":{"AWS":["123456789012"]}},"Version":"2012-10-17"}"#,
        );
        assert_eq!(same(Compare::Document, &a, &b), Some(true));
        let c = v(
            r#"{"Version":"2012-10-17","Statement":[{"Effect":"Deny","Action":["s3:Get*","s3:List*"],"Principal":{"AWS":"123456789012"},"Resource":"*"}]}"#,
        );
        assert_eq!(same(Compare::Document, &a, &c), Some(false));
        let d = v(
            r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:Get*"],"Principal":{"AWS":"123456789012"},"Resource":"*"}]}"#,
        );
        assert_eq!(same(Compare::Document, &a, &d), Some(false));
        // The order of steps in another kind of document means something.
        assert_eq!(
            same(Compare::Document, &v(r#"{"Steps":["a","b"]}"#), &v(r#"{"Steps":["b","a"]}"#)),
            Some(false)
        );
    }
    #[test]
    fn conditions_take_text_and_lists() {
        let a = v(r#"{"Condition":{"Bool":{"aws:SecureTransport":false}}}"#);
        let b = v(r#"{"Condition":{"Bool":{"aws:SecureTransport":["false"]}}}"#);
        assert_eq!(document(&a), document(&b));
    }
    #[test]
    fn rules() {
        let (a, b) =
            (v(r#"[{"FromPort":443},{"FromPort":80}]"#), v(r#"[{"FromPort":"80"},{"FromPort":443}]"#));
        assert_eq!(same(Compare::Set, &a, &b), Some(true));
        assert_eq!(same(Compare::Exact, &a, &b), Some(false));
        assert_eq!(same(Compare::Set, &v("[1,1,2]"), &v("[1,2,2]")), Some(false));
        assert_eq!(same(Compare::Lower, &Value::text("Orders"), &Value::text("orders")), Some(true));
        assert_eq!(same(Compare::Rewritten, &Value::text("7"), &Value::text("7.4")), None);
        assert_eq!(
            same(Compare::Exact, &Value::Decimal("1.50".into()), &Value::Decimal("1.5".into())),
            Some(true)
        );
    }
    #[test]
    fn links_are_strict() {
        assert!(Link::of(&v(r#"{"from":"AWS::EC2::VPC/main","field":"VpcId"}"#)).is_some());
        for no in [r#"{"from":"main"}"#, r#"{"from":"A/b","x":"1"}"#, r#"{"from":"A/b","field":1}"#, r#"{}"#]
        {
            assert_eq!(Link::of(&v(no)), None, "{no}");
        }
        let mut out = vec![];
        links(&v(r#"{"a":[{"from":"K/x","suffix":"/*"}]}"#), "spec", &mut out);
        assert_eq!(out[0].0, "spec.a.0");
        assert_eq!(out[0].1.value(), v(r#"{"from":"K/x","suffix":"/*"}"#));
    }
}
