//! How a machine becomes a node, and where the cores are.
use crate::{node::Hello, proof::CloudProof, tls::PublicKey};
use kermanich_model::Id;
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, SocketAddr};

pub const CORE_PORT: u16 = 14610;
pub const MEMBER_PORT: u16 = 14611;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreAt {
    pub address: SocketAddr,
    /// The key that this core proves in TLS.
    pub key: PublicKey,
}
/// What `kermanich node add` prints, as `kj1.` and base64 of CBOR. Good for one node, once, for 15
/// minutes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinToken {
    pub cores: Vec<CoreAt>,
    pub name: String,
    pub secret: String,
}
const MARK: &str = "kj1.";
impl JoinToken {
    pub fn write(&self) -> std::io::Result<String> {
        Ok(format!("{MARK}{}", base64(&crate::wire::encode(self)?)))
    }
    pub fn read(text: &str) -> Option<JoinToken> {
        crate::wire::decode(&unbase64(text.trim().strip_prefix(MARK)?)?).ok()
    }
}

/// First message of a machine that is no node yet, instead of `Hello`. TLS has proven its key.
/// Asking again with the same key is the same request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinRequest {
    /// The secret of the token.
    pub secret: String,
    pub name: String,
    /// `node` and `address` mean nothing yet.
    pub facts: Hello,
    /// Routes of the machine, to find ranges that overlap with ours.
    pub routes: Vec<String>,
    /// Of a machine that a group made. Then `secret` and `name` are empty, and the core knows its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<CloudProof>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum JoinAnswer {
    /// Waits for a person who compares this fingerprint of the node's key.
    Pending {
        fingerprint: String,
        /// Only for a machine of a group: what is still missing.
        #[serde(default)]
        why: String,
        /// The clock of the core, in milliseconds since 1970, for a machine whose own is wrong. 0: not said.
        #[serde(default)]
        now: u64,
    },
    Accepted(Box<Accepted>),
    Refused {
        why: String,
    },
}
/// Everything that a node has to keep.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Accepted {
    pub node: Id,
    pub name: String,
    pub installation: String,
    pub cores: Vec<CoreAt>,
    /// First address of its range of 256 for copies: `100.64.3.1`.
    pub address: Ipv4Addr,
    pub packet_size: u32,
    /// `test` for an installation for tests, or empty.
    #[serde(default)]
    pub mode: String,
}

const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
/// The variant for URLs, without padding, so that a double click selects all of it.
pub fn base64(b: &[u8]) -> String {
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = c.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - c.len()));
        out.extend((0..=c.len()).map(|i| ABC[(n >> (18 - 6 * i) & 63) as usize] as char));
    }
    out
}
pub fn unbase64(t: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for c in t.as_bytes().chunks(4) {
        let mut n = 0u32;
        for b in c {
            n = n << 6 | ABC.iter().position(|a| a == b)? as u32;
        }
        n <<= 6 * (4 - c.len());
        match c.len() {
            1 => return None,
            l => out.extend_from_slice(&n.to_be_bytes()[1..l]),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tokens_survive_paper() {
        for n in 0..20u8 {
            let b: Vec<u8> = (0..n).map(|i| i.wrapping_mul(97)).collect();
            assert_eq!(unbase64(&base64(&b)), Some(b));
        }
        let core = CoreAt { address: "10.0.0.1:14610".parse().unwrap(), key: PublicKey([7; 32]) };
        let t = JoinToken { cores: vec![core], name: "n2".into(), secret: "s".into() };
        let text = t.write().unwrap();
        assert_eq!(JoinToken::read(&format!(" {text}\n")), Some(t));
        for bad in ["", "kj1.", "kj1.a", "kj1.%%%%", "kj2.AAAA", &text[..text.len() - 3]] {
            assert_eq!(JoinToken::read(bad), None, "{bad}");
        }
    }
}
