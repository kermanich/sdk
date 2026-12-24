//! What the courier offers. Secret bytes travel only in these messages.
use crate::Fault;
use kermanich_model::{Id, Object, Value};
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
impl VersionRef {
    /// The version whose value an object of the kind `Secret` gives now, once it has one. This is what `Use` takes. A
    /// `Connection` names the object itself, and the core finds the value.
    pub fn of(secret: &Object) -> Option<VersionRef> {
        let version = secret.status.get("version")?.as_int()?;
        let version = u64::try_from(version).ok().filter(|v| *v > 0)?;
        let own = VersionRef { namespace: secret.namespace.clone(), secret: secret.id.clone(), version };
        Some(VersionRef::held(secret).unwrap_or(own))
    }
    /// In a test environment a secret has no value of its own. The core wrote here which one of the capture it gives.
    pub fn held(secret: &Object) -> Option<VersionRef> {
        secret.engine_state.get("from")?.parse().ok()
    }
    pub fn hold(&self, secret: &mut Object) {
        let to = Value::from_typed(self).expect("a reference is plain data");
        match &mut secret.engine_state {
            Value::Map(m) => drop(m.insert("from".into(), to)),
            none => *none = Value::map([("from", to)]),
        }
    }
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

/// What a key pair is for. One made for the first can never be used for the second, or the other way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyUse {
    /// Signs what we ask an authority for certificates.
    Account,
    /// Belongs to a certificate. A node gets it in an envelope.
    Certificate,
}
/// The chain of a certificate that a person brought, as PEM.
pub const CERTIFICATE_CHAIN: &str = "tls.crt";
/// Under these names a version holds the keys, as PEM.
pub const ACCOUNT_KEY: &str = "account.key";
pub const CERTIFICATE_KEY: &str = "tls.key";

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
    /// Only in test installations: `to` gets the values of `from`, for a capture. Nobody sees them, and no permission
    /// follows from it. Repeating it changes nothing. From the core only.
    Copy {
        from: VersionRef,
        to: VersionRef,
    },
    /// Only in test installations: the values, for whoever has the environment that uses them. The core looks at who that
    /// is. From the core only.
    Show {
        what: VersionRef,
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
    /// For a node: a signed statement who the copy is, for one audience that `Placements` has for it.
    Token {
        copy: Id,
        node: Id,
        audience: String,
    },
    /// The public halves of the keys that sign tokens.
    TokenKeys,
    /// Makes one more key for tokens. Nothing is signed with it before `Placements` names it.
    NewTokenKey,
    /// Removes all keys for tokens before this one. Tokens that they signed count nowhere any more.
    DropTokenKeys {
        before: u32,
    },
    /// Registers the public key of a node (X25519, 32 bytes). Refused if another key is known, unless the
    /// node also has another identity than then: its keys were replaced.
    NodeKey {
        node: Id,
        public: Vec<u8>,
        /// Who the node is in TLS. The core writes here what it has checked, whatever the node says.
        #[serde(default)]
        identity: Option<crate::tls::PublicKey>,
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
        /// Where OpenBao takes connections now: the courier has no network to find out. It refuses if the votes that
        /// remain have no majority there. `None`: from an older core, and nothing is checked.
        #[serde(default)]
        up: Option<Vec<String>>,
    },
    Health,
    /// How far this member's OpenBao is. From the core or root. It says so also when nobody leads there.
    Standing,
    /// Makes a key pair (ECDSA P-256) as this version. Repeating it gives the same one. From the core only,
    /// like the next two.
    KeyPair {
        what: VersionRef,
        purpose: KeyUse,
    },
    /// ES256 over these bytes with an account key.
    SignAs {
        what: VersionRef,
        text: Vec<u8>,
    },
    /// PKCS #10 for a certificate key and one name.
    SigningRequest {
        what: VersionRef,
        name: String,
    },
    /// For the program that lends credentials of AWS: a certificate for an hour with the name [`BROKER`], and
    /// with no other, whatever the request says.
    BrokerCertificate {
        /// PKCS #10, as DER.
        csr: Vec<u8>,
    },
    /// The authority for the names of workloads. AWS is told to trust it. Nothing in the answer is secret.
    Authority,
    /// Makes an authority for web pages as this version, once. Its key never leaves the courier. From the core
    /// only, like the next one.
    PageAuthority {
        what: VersionRef,
        name: String,
        /// The names below which it counts. Empty: everywhere.
        only: Vec<String>,
    },
    /// A certificate of this authority for the certificate key `what`.
    SignPage {
        authority: VersionRef,
        what: VersionRef,
        hosts: Vec<String>,
        days: u32,
    },
    /// Whether a certificate that a person brought (`tls.crt` and `tls.key` in this version) can serve `name`. The
    /// table has to say that `object` may use it. What is wrong with it comes back as `BadCertificate`.
    CheckPage {
        what: VersionRef,
        object: Id,
        name: String,
    },
    /// HMAC with the value `key` of this version (base64), for a signed message to a name server. The table has to say
    /// that `object` may use it. `algorithm`: `hmac-sha256`, `hmac-sha384` or `hmac-sha512`.
    Mac {
        what: VersionRef,
        object: Id,
        algorithm: String,
        text: Vec<u8>,
    },
    /// Whether this is an installation for tests, as OpenBao and the file here say it.
    Mode,
    /// For a node: one request about one file in the backups of a volume, signed with the login of the place, which the
    /// node never gets. `Placements` says whether it may.
    BackupFile {
        node: Id,
        volume: Id,
        number: u32,
        ask: crate::backup::Ask,
    },
}
/// Name of the program that lends credentials of AWS. No workload can have it: their names are IDs.
pub const BROKER: &str = "kermanich-broker-aws";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Reply {
    Ok,
    Values(Vec<(String, Hidden)>),
    Envelope(Sealed),
    Certificate(Certificate),
    Token(Token),
    TokenKeys(Vec<TokenKey>),
    Exists(bool),
    Health(Result<String, Fault>),
    /// The public half: a point of P-256, 65 bytes.
    Public(Vec<u8>),
    /// 64 bytes, as a JSON web signature wants them.
    Signature(Vec<u8>),
    /// DER.
    SigningRequest(Vec<u8>),
    Authority {
        /// PEM.
        ca: String,
        /// The full name in certificates for [`BROKER`].
        broker: String,
    },
    PageAuthority {
        /// PEM: what callers have to trust.
        root: String,
        /// As it was made, which may be longer ago.
        only: Vec<String>,
    },
    Issued(Issued),
    /// PEM: the chain as the person brought it, and nothing else of the version.
    Page(String),
    Mac(Vec<u8>),
    Mode(crate::mode::Says),
    Standing(Standing),
    BackupFile(crate::backup::Signed),
}

/// What OpenBao says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    /// It is the one that writes.
    pub active: bool,
    /// The last record that it has applied. The same number means the same content on every member.
    pub applied: u64,
    /// IP addresses of those with a vote. Only the active one says it: the others may have an old list.
    pub votes: Vec<String>,
    /// It reaches one that leads, or is that one. One that is cut off goes on calling itself a good standby.
    #[serde(default)]
    pub led: bool,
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

/// For a web page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issued {
    /// PEM.
    pub chain: String,
    /// In milliseconds, by the courier's clock.
    pub from: u64,
    pub until: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Token {
    /// A JWT. Whoever has it is the workload for its audience until it ends.
    pub jwt: Hidden,
    /// In milliseconds, by the courier's clock.
    pub from: u64,
    pub until: u64,
}
/// The public half, as a JSON Web Key has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenKey {
    pub version: u32,
    /// `kid`: the thumbprint of RFC 7638.
    pub id: String,
    pub n: String,
    pub e: String,
    /// In milliseconds.
    pub made: u64,
}
/// Who signs tokens for the outside, and with which key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenIssuer {
    /// `https://…`, where outsiders find the public keys.
    pub address: String,
    pub key: u32,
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
    /// `None`: no tokens are signed.
    #[serde(default)]
    pub tokens: Option<TokenIssuer>,
    /// Which node may do what with the backups of which volume.
    #[serde(default)]
    pub backups: Vec<PlacedBackup>,
}
/// It stands there only as long as the core wants this work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacedBackup {
    pub node: Id,
    pub volume: Id,
    /// Counts the histories of this volume. Each has a repository of its own.
    pub number: u32,
    pub rights: crate::backup::Rights,
    /// Where that one lies, such as `s3://example-backup/a`. Empty: a core from before this, so where new ones go.
    #[serde(default)]
    pub place: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacedCopy {
    pub copy: Id,
    pub node: Id,
    pub secrets: Vec<VersionRef>,
    /// Whose name its certificates carry. `None`: it gets none.
    #[serde(default)]
    pub identity: Option<Id>,
    /// For whom it may have tokens.
    #[serde(default)]
    pub audiences: Vec<String>,
    /// Such as `/shop/Service/orders`. For people who read a log, never to decide on.
    #[serde(default)]
    pub workload: String,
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
