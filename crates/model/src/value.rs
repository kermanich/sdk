//! The one value type used in files, the store and on the wire.
use crate::Id;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;

pub type Map = BTreeMap<String, Value>;

/// There is no floating point on purpose: two programs may print one number differently.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    /// Exact decimal number as text, such as `0.25`.
    Decimal(String),
    Text(String),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Map(Map),
    /// Known only after something else exists.
    Unknown {
        until: String,
        why: String,
    },
    /// Points to a secret. A secret value itself can never be a `Value`.
    Secret {
        secret: Id,
        version: u64,
        key: String,
    },
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConvertError {
    #[error("{0} cannot be written as plain data")]
    NotPlain(&'static str),
    #[error("{0}")]
    Shape(String),
}

impl Value {
    pub fn text(s: impl Into<String>) -> Value {
        Value::Text(s.into())
    }
    pub fn map<K: Into<String>>(items: impl IntoIterator<Item = (K, Value)>) -> Value {
        Value::Map(items.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_map(&self) -> Option<&Map> {
        match self {
            Value::Map(m) => Some(m),
            _ => None,
        }
    }
    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(l) => Some(l),
            _ => None,
        }
    }
    /// Looks up a dotted path; list elements by index: `rules.0.to`.
    pub fn get(&self, path: &str) -> Option<&Value> {
        if path.is_empty() {
            return Some(self);
        }
        path.split('.').try_fold(self, |v, part| match v {
            Value::Map(m) => m.get(part),
            Value::List(l) => part.parse::<usize>().ok().and_then(|i| l.get(i)),
            _ => None,
        })
    }
    /// True when nothing inside is `Unknown`.
    pub fn is_known(&self) -> bool {
        match self {
            Value::Unknown { .. } => false,
            Value::List(l) => l.iter().all(Value::is_known),
            Value::Map(m) => m.values().all(Value::is_known),
            _ => true,
        }
    }
    /// Short hash of the deterministic encoding. Equal values have equal hashes.
    pub fn digest(&self) -> String {
        use sha2::{Digest, Sha256};
        let full = Sha256::digest(crate::cbor::encode(self));
        full.iter().take(16).map(|b| format!("{b:02x}")).collect()
    }

    pub fn to_json(&self) -> Result<serde_json::Value, ConvertError> {
        use serde_json::Value as J;
        Ok(match self {
            Value::Null => J::Null,
            Value::Bool(b) => J::Bool(*b),
            Value::Int(i) => J::from(*i),
            Value::Decimal(s) | Value::Text(s) => J::String(s.clone()),
            Value::Bytes(_) => return Err(ConvertError::NotPlain("bytes")),
            Value::List(l) => J::Array(l.iter().map(Value::to_json).collect::<Result<_, _>>()?),
            Value::Map(m) => J::Object(
                m.iter().map(|(k, v)| Ok((k.clone(), v.to_json()?))).collect::<Result<_, ConvertError>>()?,
            ),
            Value::Unknown { .. } => return Err(ConvertError::NotPlain("an unknown value")),
            Value::Secret { .. } => return Err(ConvertError::NotPlain("a secret")),
        })
    }
    pub fn from_json(j: &serde_json::Value) -> Value {
        use serde_json::Value as J;
        match j {
            J::Null => Value::Null,
            J::Bool(b) => Value::Bool(*b),
            J::Number(n) => n.as_i64().map_or_else(|| Value::Decimal(n.to_string()), Value::Int),
            J::String(s) => Value::Text(s.clone()),
            J::Array(a) => Value::List(a.iter().map(Value::from_json).collect()),
            J::Object(o) => Value::Map(o.iter().map(|(k, v)| (k.clone(), Value::from_json(v))).collect()),
        }
    }
    /// Reads a typed struct out of plain data.
    pub fn parse<T: DeserializeOwned>(&self) -> Result<T, ConvertError> {
        serde_json::from_value(self.to_json()?).map_err(|e| ConvertError::Shape(e.to_string()))
    }
    pub fn from_typed<T: Serialize>(t: &T) -> Result<Value, ConvertError> {
        let j = serde_json::to_value(t).map_err(|e| ConvertError::Shape(e.to_string()))?;
        Ok(Value::from_json(&j))
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Text(s.into())
    }
}
impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::Text(s)
    }
}
impl From<i64> for Value {
    fn from(i: i64) -> Self {
        Value::Int(i)
    }
}
impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}
