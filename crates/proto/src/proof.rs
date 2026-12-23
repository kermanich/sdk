//! How a machine that nobody watches shows who it is: its cloud says which instance has signed a text about exactly
//! these keys. `core/spec4.md`, section 21, "Machines of a group that join by themselves".
//!
//! The machine signs a call of `GetCallerIdentity` with the keys of its role and does not send it. The engine sends it,
//! so the machine never says where to, and AWS answers whose keys they are.
use crate::{
    cloud::InCloud,
    join::{CoreAt, base64, unbase64},
    secrets::Hidden,
    tls::PublicKey,
};
use ring::{digest, hmac};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

pub const JOIN: &str = "x-kermanich-join";
/// The whole body, always the same.
pub const BODY: &str = "Action=GetCallerIdentity&Version=2011-06-15";
pub const FORM: &str = "application/x-www-form-urlencoded; charset=utf-8";
/// How far the time in a signature may be from the clock of the core that leads.
pub const FRESH_MS: u64 = 5 * 60_000;
/// In this order, which is that of their names, as the signature wants it.
const SIGNED: &str = "content-type;host;x-amz-date;x-amz-security-token;x-kermanich-join";
const SENT: [&str; 4] = ["authorization", "x-amz-date", "x-amz-security-token", JOIN];
const LONGEST: usize = 8 * 1024;

/// Where a machine of a group finds its installation. Lies in the launch template, where every program on the machine
/// can read it, so nothing in it is secret. `kg1.` and base64 of CBOR.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupToken {
    pub cores: Vec<CoreAt>,
    pub installation: String,
    /// The permanent ID of the `NodeGroup`.
    pub group: String,
    /// `aws`
    pub cloud: String,
    pub region: String,
}
const MARK: &str = "kg1.";
impl GroupToken {
    pub fn write(&self) -> std::io::Result<String> {
        Ok(format!("{MARK}{}", base64(&crate::wire::encode(self)?)))
    }
    pub fn read(text: &str) -> Option<GroupToken> {
        crate::wire::decode(&unbase64(text.trim().strip_prefix(MARK)?)?).ok()
    }
}

/// In a `JoinRequest`, instead of the secret of a token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudProof {
    pub cloud: String,
    pub installation: String,
    pub group: String,
    pub region: String,
    /// Those of `SENT`, each once.
    pub headers: Vec<(String, String)>,
}
/// Keys of the role of a machine, from its metadata service.
pub struct RoleKeys<'a> {
    pub id: &'a str,
    pub secret: &'a Hidden,
    pub session: &'a str,
}
/// For the engine: whose signature is this, and what is that instance? It changes nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vouch {
    /// The account and region of the group, with the right to read.
    pub cloud: InCloud,
    pub proof: CloudProof,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Vouched {
    By(Box<Instance>),
    /// The cloud says that this signature is not good.
    Refused(String),
    /// Nobody could tell now. Never the same as no.
    Unclear(String),
}
/// What the cloud says about the one that has signed. Whether that is enough is for the core.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instance {
    pub account: String,
    /// The name of its role.
    pub role: String,
    /// `i-0abc`: the name of the session.
    pub instance: String,
    pub running: bool,
    /// `eu-north-1a`, for the label of the machine. Empty: not said.
    #[serde(default)]
    pub zone: String,
    /// All its addresses, private and public.
    pub addresses: Vec<IpAddr>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}
fn sha256(b: &[u8]) -> String {
    hex(digest::digest(&digest::SHA256, b).as_ref())
}
/// Binds a signature to one machine, one group and one installation.
pub fn hash(installation: &str, group: &str, node: &PublicKey, tunnel: &str) -> String {
    let all = ("kermanich: a node of a group, 1", installation, group, node, tunnel);
    sha256(&crate::wire::encode(&all).expect("text and bytes can always be written"))
}
/// The address of the service, from a region and never from a machine. `None`: this is no name of a region.
pub fn host(region: &str) -> Option<String> {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    let good = (5..=30).contains(&region.len()) && region.chars().all(plain);
    good.then(|| format!("sts.{region}.amazonaws.com"))
}

/// `20261222T003000Z`, from milliseconds since 1970.
fn stamp(ms: u64) -> String {
    let (days, s) = (ms / 86_400_000, ms / 1000 % 86_400);
    // Days since 0000-03-01, in eras of 400 years: "chrono-Compatible Low-Level Date Algorithms", H. Hinnant.
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + u64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z", s / 3600, s / 60 % 60, s % 60)
}
fn at(stamp: &str) -> Option<u64> {
    let b = stamp.as_bytes();
    if b.len() != 16 || b[8] != b'T' || b[15] != b'Z' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| {
        let t = &b[r];
        t.iter().all(u8::is_ascii_digit).then(|| t.iter().fold(0u64, |n, c| n * 10 + u64::from(c - b'0')))
    };
    let (y, m, d) = (n(0..4)?, n(4..6)?, n(6..8)?);
    let (h, min, s) = (n(9..11)?, n(11..13)?, n(13..15)?);
    if y < 1970 || !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || min > 59 || s > 59 {
        return None;
    }
    let y = y - u64::from(m <= 2);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let yoe = y % 400;
    let days = y / 400 * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(((days * 24 + h) * 60 + min) * 60_000 + s * 1000)
}
fn mac(key: &[u8], text: &str) -> hmac::Tag {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), text.as_bytes())
}

impl CloudProof {
    /// Signed for these keys, as of `now`. "Create a signed AWS API request" in the user guide of IAM.
    pub fn sign(
        t: &GroupToken,
        k: &RoleKeys,
        node: &PublicKey,
        tunnel: &str,
        now: u64,
    ) -> Option<CloudProof> {
        let (time, host) = (stamp(now), host(&t.region)?);
        let hash = hash(&t.installation, &t.group, node, tunnel);
        let canonical = format!(
            "POST\n/\n\ncontent-type:{FORM}\nhost:{host}\nx-amz-date:{time}\nx-amz-security-token:{}\n{JOIN}:{hash}\n\n\
             {SIGNED}\n{}",
            k.session,
            sha256(BODY.as_bytes())
        );
        let scope = format!("{}/{}/sts/aws4_request", &time[..8], t.region);
        let text = format!("AWS4-HMAC-SHA256\n{time}\n{scope}\n{}", sha256(canonical.as_bytes()));
        let first = zeroize::Zeroizing::new([b"AWS4", k.secret.reveal()].concat());
        let mut key = mac(&first, &time[..8]);
        for part in [t.region.as_str(), "sts", "aws4_request"] {
            key = mac(key.as_ref(), part);
        }
        let signature = hex(mac(key.as_ref(), &text).as_ref());
        let authorization = format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={SIGNED}, Signature={signature}",
            k.id
        );
        let values = [authorization, time, k.session.to_owned(), hash];
        Some(CloudProof {
            cloud: t.cloud.clone(),
            installation: t.installation.clone(),
            group: t.group.clone(),
            region: t.region.clone(),
            headers: SENT.iter().map(|n| (*n).to_owned()).zip(values).collect(),
        })
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
    /// Everything that can be told without the cloud: that this may be sent there, and that it is about these keys.
    /// The core asks this, and the engine once more. `Err` says what is wrong.
    pub fn check(&self, node: &PublicKey, tunnel: &str) -> Result<(), &'static str> {
        self.shape()?;
        let fits = self.header(JOIN) == Some(&hash(&self.installation, &self.group, node, tunnel));
        if fits { Ok(()) } else { Err("it was signed for another machine, group or installation") }
    }
    /// That it is this one call and nothing else, whoever has signed it.
    pub fn shape(&self) -> Result<(), &'static str> {
        if self.cloud != "aws" || host(&self.region).is_none() {
            return Err("it is of a cloud or a region that is not known here");
        }
        let names: Vec<&str> = self.headers.iter().map(|(n, _)| n.as_str()).collect();
        if names.len() != SENT.len() || SENT.iter().any(|n| !names.contains(n)) {
            return Err("it has other headers than the four that belong to it");
        }
        let all: usize = self.headers.iter().map(|(n, v)| n.len() + v.len()).sum();
        let plain = |v: &String| !v.is_empty() && v.bytes().all(|b| (b' '..=b'~').contains(&b));
        if all > LONGEST || !self.headers.iter().all(|(_, v)| plain(v)) {
            return Err("a header is empty, too long, or has signs that do not belong there");
        }
        let time = self.header("x-amz-date").unwrap_or_default();
        if at(time).is_none() {
            return Err("it has no time that can be read");
        }
        // Exactly as `sign` writes it, so that nobody has to wonder how AWS reads another form.
        let a = self.header("authorization").unwrap_or_default();
        let scope =
            format!("/{}/{}/sts/aws4_request, SignedHeaders={SIGNED}, Signature=", &time[..8], self.region);
        let word = |t: &str, n: usize| {
            (n == 0 || t.len() == n) && !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric())
        };
        let good = a
            .strip_prefix("AWS4-HMAC-SHA256 Credential=")
            .and_then(|a| a.split_once(&scope))
            .is_some_and(|(id, signature)| word(id, 0) && word(signature, 64));
        if good { Ok(()) } else { Err("not all of it is signed, or for another region or service") }
    }
    /// When it was signed, by the clock of whoever signed it.
    pub fn signed_at(&self) -> Option<u64> {
        at(self.header("x-amz-date")?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: u64 = 1_798_000_000_000;
    fn token() -> GroupToken {
        let cores = vec![CoreAt { address: "192.0.2.1:14610".parse().unwrap(), key: PublicKey([7; 32]) }];
        GroupToken {
            cores,
            installation: "test".into(),
            group: "g-1".into(),
            cloud: "aws".into(),
            region: "eu-north-1".into(),
        }
    }
    fn proof() -> CloudProof {
        let secret = Hidden::new(b"not a real one".to_vec());
        let k = RoleKeys { id: "EXAMPLE", secret: &secret, session: "session/+=" };
        CloudProof::sign(&token(), &k, &PublicKey([1; 32]), "tunnel", NOW).unwrap()
    }
    #[test]
    fn times_there_and_back() {
        assert_eq!(stamp(1_440_938_160_000), "20150830T123600Z");
        assert_eq!(stamp(0), "19700101T000000Z");
        // Every day of 60 years, with their leap days.
        for d in (0..22_000u64).map(|d| d * 86_400_000 + 3_723_000) {
            assert_eq!(at(&stamp(d)), Some(d));
        }
        for bad in
            ["", "20261322T000000Z", "20261222T250000Z", "2026-12-22T00:00", "20261222T0000+0Z", "éééééééé"]
        {
            assert_eq!(at(bad), None, "{bad}");
        }
    }
    #[test]
    fn a_proof_is_for_one_machine() {
        let p = proof();
        assert_eq!((p.check(&PublicKey([1; 32]), "tunnel"), p.signed_at()), (Ok(()), Some(NOW)));
        assert!(p.check(&PublicKey([2; 32]), "tunnel").is_err());
        assert!(p.check(&PublicKey([1; 32]), "other").is_err());
        for f in
            [|p: &mut CloudProof| p.group = "g-2".into(), |p: &mut CloudProof| p.installation = "x".into()]
        {
            let mut p = proof();
            f(&mut p);
            assert!(p.shape().is_ok() && p.check(&PublicKey([1; 32]), "tunnel").is_err());
        }
    }
    /// What must never reach the cloud with our name on it.
    #[test]
    fn only_this_call_in_this_form() {
        let set = |n: &str, f: &dyn Fn(&str) -> String| {
            let mut p = proof();
            let h = p.headers.iter_mut().find(|(k, _)| k == n).unwrap();
            h.1 = f(&h.1);
            p.shape()
        };
        assert!(set(JOIN, &str::to_owned).is_ok());
        assert!(set(JOIN, &|v| format!("{v}\r\nhost: example.com")).is_err());
        assert!(set("x-amz-security-token", &|_| "x".repeat(9000)).is_err());
        assert!(set("x-amz-security-token", &|_| String::new()).is_err());
        assert!(set("x-amz-date", &|_| "20270101T000000Z".into()).is_err(), "not the day of the signature");
        for (from, to) in [
            ("/sts/", "/iam/"),
            ("eu-north-1", "us-east-1"),
            (";x-kermanich-join", ""),
            ("host;", ""),
            ("AWS4-HMAC-SHA256", "AWS4-HMAC-SHA1"),
            ("Signature=", "Signature=0"),
        ] {
            assert!(set("authorization", &|v| v.replace(from, to)).is_err(), "{from}");
        }
        let mut p = proof();
        p.headers.push(("host".into(), "example.com".into()));
        assert!(p.shape().is_err());
        let mut p = proof();
        p.headers[1] = p.headers[0].clone();
        assert!(p.shape().is_err(), "one twice and one missing");
        for bad in ["eu-north-1.example.com/", "", "x/y-z", "EU-NORTH-1"] {
            assert!(CloudProof { region: bad.into(), ..proof() }.shape().is_err(), "{bad}");
        }
    }
    #[test]
    fn a_token_of_a_group_is_no_other_token() {
        let t = token().write().unwrap();
        assert_eq!(GroupToken::read(&t), Some(token()));
        assert!(crate::join::JoinToken::read(&t).is_none() && GroupToken::read("kj1.AAAA").is_none());
    }
}
