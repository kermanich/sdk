//! What the courier offers. Secret bytes travel only in these messages.
use crate::Fault;
use kermanich_model::Id;
use serde::{Deserialize, Serialize};
use std::fmt;
use zeroize::Zeroizing;

/// Secret bytes: no way to print them, and cleared when dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct Hidden(Zeroizing<Vec<u8>>);
impl Hidden {
    pub fn new(b: Vec<u8>) -> Hidden {
        Hidden(Zeroizing::new(b))
    }
    /// The one way to the bytes. Search for this name to see every use.
    pub fn reveal(&self) -> &[u8] {
        &self.0
    }
}
impl fmt::Debug for Hidden {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("(hidden)")
    }
}
impl Serialize for Hidden {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(&self.0)
    }
}
impl<'de> Deserialize<'de> for Hidden {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Hidden, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Hidden;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("bytes")
            }
            fn visit_bytes<E: serde::de::Error>(self, b: &[u8]) -> Result<Hidden, E> {
                Ok(Hidden::new(b.to_vec()))
            }
            fn visit_byte_buf<E: serde::de::Error>(self, b: Vec<u8>) -> Result<Hidden, E> {
                Ok(Hidden::new(b))
            }
        }
        d.deserialize_byte_buf(V)
    }
}

/// Names one version of one secret. Says nothing about its content.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct VersionRef {
    pub namespace: Id,
    pub secret: Id,
    pub version: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Recipe {
    /// Random bytes, delivered as they are.
    Bytes(u32),
    /// Letters and digits.
    Password(u32),
    /// Random bytes as base64 text with padding. The number counts the bytes.
    Base64(u32),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Request {
    /// Makes a version with random content. Repeating it for the same version changes nothing.
    Generate {
        what: VersionRef,
        keys: Vec<(String, Recipe)>,
    },
    /// Stores a version that a person typed. Fails if the version exists with other content.
    Store {
        what: VersionRef,
        keys: Vec<(String, Hidden)>,
    },
    /// For an engine, bound to the object it is working on. The courier checks `access`.
    Use {
        what: VersionRef,
        for_object: Id,
    },
    /// For a node: every version that this copy may have, encrypted for the node's key.
    Envelope {
        copy: Id,
        node: Id,
    },
    /// For a node: a certificate that names the workload of this copy. The private key stays on the
    /// node. Whatever name the request contains is ignored: the courier takes it from `Placements`.
    Certificate {
        copy: Id,
        node: Id,
        /// PKCS #10, as DER.
        csr: Vec<u8>,
    },
    /// Registers the public key of a node (X25519, 32 bytes). Refused if another key is known.
    NodeKey {
        node: Id,
        public: Vec<u8>,
    },
    /// Permanently removes versions. The core sends it only after the gate.
    Forget {
        what: Vec<VersionRef>,
        permit: String,
    },
    Exists {
        what: VersionRef,
    },
    /// The OpenBao at this IP address is gone for good and counts no more. From the core only.
    RetireMember {
        address: String,
    },
    Health,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Reply {
    Ok,
    Values(Vec<(String, Hidden)>),
    Envelope(Sealed),
    Certificate(Certificate),
    Exists(bool),
    Health(Result<String, Fault>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Certificate {
    /// PEM: the certificate, then everything between it and the authority.
    pub chain: String,
    /// PEM: every authority that callers have to trust, the next one as well while it changes.
    pub ca: String,
    /// In milliseconds, by the courier's clock.
    pub from: u64,
    pub until: u64,
}

/// HPKE (X25519, HKDF-SHA256, ChaCha20-Poly1305). `bound_to` is authenticated with the content.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sealed {
    pub encapsulated: Vec<u8>,
    pub ciphertext: Vec<u8>,
    pub bound_to: Vec<u8>,
}
/// Content of an envelope once opened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opened {
    pub values: Vec<(VersionRef, Vec<(String, Hidden)>)>,
}

/// The core writes this table after each change; the courier decides from it and from nothing
/// that a request says.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Placements {
    pub revision: u64,
    pub copies: Vec<PlacedCopy>,
    /// Which objects (engines act for them) may use which version.
    pub uses: Vec<(Id, VersionRef)>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacedCopy {
    pub copy: Id,
    pub node: Id,
    pub secrets: Vec<VersionRef>,
    /// Whose name its certificates carry. `None`: it gets none.
    #[serde(default)]
    pub identity: Option<Id>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_never_prints() {
        let h = Hidden::new(b"marker".to_vec());
        assert!(
            !format!("{h:?} {:?}", Request::Use { what: v(), for_object: v().secret }).contains("marker")
        );
        assert!(!format!("{:?}", Reply::Values(vec![("k".into(), h)])).contains("marker"));
    }
    fn v() -> VersionRef {
        VersionRef { namespace: Id::from_parts(1, 1), secret: Id::from_parts(1, 2), version: 1 }
    }
}
