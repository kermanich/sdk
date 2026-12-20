//! What a person signs before something is lost.
//!
//! The content is deterministic CBOR, so there is one way to write it, and the signer's machine
//! shows what it decoded from the very bytes that it signs.
use kermanich_model::{Id, Value, cbor};
use serde::{Deserialize, Serialize};

pub const PURPOSE: &str = "kermanich-approval-2";
/// Namespace of the SSH signature. A signature made for something else has another one.
pub const NAMESPACE: &str = "kermanich-approval";
pub const LONGEST_MS: u64 = 24 * 3_600_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lost {
    pub object: Id,
    /// Path of its namespace when the content was made. Decides who may sign.
    #[serde(default)]
    pub namespace: String,
    pub kind: String,
    pub name: String,
    pub what: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Content {
    /// Fingerprint of the installation's key.
    pub installation: String,
    pub operation: String,
    pub plan_hash: String,
    pub lost: Vec<Lost>,
    pub not_before: u64,
    pub not_after: u64,
}

impl Content {
    pub fn encode(&self) -> Vec<u8> {
        let lost = |l: &Lost| {
            Value::List(vec![
                l.object.as_str().into(),
                l.namespace.as_str().into(),
                l.kind.as_str().into(),
                l.name.as_str().into(),
                l.what.as_str().into(),
            ])
        };
        cbor::encode(&Value::List(vec![
            PURPOSE.into(),
            self.installation.as_str().into(),
            self.operation.as_str().into(),
            self.plan_hash.as_str().into(),
            Value::List(self.lost.iter().map(lost).collect()),
            Value::Int(self.not_before as i64),
            Value::Int(self.not_after as i64),
        ]))
    }
    /// Refuses everything that `encode` would not write.
    pub fn decode(b: &[u8]) -> Result<Content, String> {
        let v = cbor::decode(b).map_err(|e| e.to_string())?;
        let odd = || "this is not the content of an approval".to_owned();
        let text = |v: &Value| v.as_text().map(str::to_owned).ok_or_else(odd);
        let time = |v: &Value| v.as_int().and_then(|i| u64::try_from(i).ok()).ok_or_else(odd);
        let Some([purpose, installation, operation, plan, lost, from, to]) = v.as_list() else {
            return Err(odd());
        };
        if purpose.as_text() != Some(PURPOSE) {
            return Err("this was made for another purpose".into());
        }
        let one = |l: &Value| {
            let Some([object, namespace, kind, name, what]) = l.as_list() else { return Err(odd()) };
            let object = object.as_text().and_then(Id::parse).ok_or_else(odd)?;
            let (namespace, kind) = (text(namespace)?, text(kind)?);
            Ok(Lost { object, namespace, kind, name: text(name)?, what: text(what)? })
        };
        let c = Content {
            installation: text(installation)?,
            operation: text(operation)?,
            plan_hash: text(plan)?,
            lost: lost.as_list().ok_or_else(odd)?.iter().map(one).collect::<Result<_, _>>()?,
            not_before: time(from)?,
            not_after: time(to)?,
        };
        if c.encode() == b { Ok(c) } else { Err(odd()) }
    }
}

/// Somebody whose signature lets data go.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approver {
    pub name: String,
    /// As in a `.pub` file: type and key.
    pub key: String,
    /// `/shop` stands for everything below it, `/` for all.
    pub namespaces: Vec<String>,
    /// Only keys that show that a person touched them.
    pub hardware: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_encoding_and_nothing_else() {
        let l = Lost {
            object: Id::from_parts(1, 2),
            namespace: "/shop".into(),
            kind: "Volume".into(),
            name: "x".into(),
            what: "all".into(),
        };
        let c = Content {
            installation: "SHA256:abc".into(),
            operation: "op-1".into(),
            plan_hash: "p".into(),
            lost: vec![l],
            not_before: 5,
            not_after: 9,
        };
        let b = c.encode();
        assert_eq!(Content::decode(&b), Ok(c.clone()));
        // Every change of one bit gives another content or none.
        for i in 0..b.len() * 8 {
            let mut x = b.clone();
            x[i / 8] ^= 1 << (i % 8);
            assert_ne!(Content::decode(&x), Ok(c.clone()), "bit {i}");
        }
        let longer = [b.as_slice(), &[0]].concat();
        assert!(Content::decode(&longer).is_err() && Content::decode(&b[..b.len() - 1]).is_err());
    }
}
