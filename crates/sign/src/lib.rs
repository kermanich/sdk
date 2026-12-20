//! SSH signatures over files (`SSHSIG`), as `ssh-keygen -Y sign` makes them.
//!
//! Format: `PROTOCOL.sshsig` and `PROTOCOL.u2f` of OpenSSH. Only Ed25519 is read, as a plain key and
//! on a security key. Everything else is refused, so there is little here that could be wrong.
use base64::{Engine, engine::general_purpose::STANDARD, engine::general_purpose::STANDARD_NO_PAD};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256, Sha512};

const MAGIC: &[u8] = b"SSHSIG";
const PLAIN: &str = "ssh-ed25519";
const HARDWARE: &str = "sk-ssh-ed25519@openssh.com";
const BEGIN: &str = "-----BEGIN SSH SIGNATURE-----";
const END: &str = "-----END SSH SIGNATURE-----";
/// Bit of the flags of a security key: somebody touched it.
const TOUCHED: u8 = 1;

/// A public key as in a `.pub` file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Public {
    blob: Vec<u8>,
    key: [u8; 32],
    /// For security keys: what the key believes it signs for.
    application: Option<String>,
}

impl Public {
    /// `ssh-ed25519 AAAA… comment`
    pub fn parse(line: &str) -> Result<Public, String> {
        let mut words = line.split_whitespace();
        let (Some(kind), Some(data)) = (words.next(), words.next()) else {
            return Err("a public key has a type and a value, as in a `.pub` file".into());
        };
        let blob = STANDARD.decode(data).map_err(|_| "the public key is no base64")?;
        let p = Public::from_blob(&blob)?;
        if p.kind() != kind {
            Err("the type of the public key is not the one inside it".into())
        } else {
            Ok(p)
        }
    }
    fn from_blob(b: &[u8]) -> Result<Public, String> {
        let mut r = Reader(b);
        let kind = r.text()?;
        if kind != PLAIN && kind != HARDWARE {
            return Err(format!("keys of type {kind} are not read: use ssh-ed25519 or {HARDWARE}"));
        }
        let key = r.string()?.try_into().map_err(|_| "the public key has another length")?;
        let application = if kind == HARDWARE { Some(r.text()?) } else { None };
        r.end()?;
        Ok(Public { blob: b.into(), key, application })
    }
    pub fn from_key(k: &SigningKey) -> Public {
        let key = k.verifying_key().to_bytes();
        let mut blob = vec![];
        put(&mut blob, PLAIN.as_bytes());
        put(&mut blob, &key);
        Public { blob, key, application: None }
    }
    pub fn is_hardware(&self) -> bool {
        self.application.is_some()
    }
    fn kind(&self) -> &'static str {
        if self.is_hardware() { HARDWARE } else { PLAIN }
    }
    /// Without a comment, so that two lines with the same key are equal.
    pub fn line(&self) -> String {
        format!("{} {}", self.kind(), STANDARD.encode(&self.blob))
    }
    /// As `ssh-keygen -l` shows it.
    pub fn fingerprint(&self) -> String {
        format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(&self.blob)))
    }
}

/// Checks an armoured signature over `message`, made for `namespace`, and returns whose key it was.
/// The caller decides whether that key may do anything.
pub fn verify(message: &[u8], namespace: &str, armoured: &str) -> Result<Public, String> {
    let body = armoured
        .trim()
        .strip_prefix(BEGIN)
        .and_then(|s| s.strip_suffix(END))
        .ok_or("this is no SSH signature: it starts with -----BEGIN SSH SIGNATURE-----")?;
    let body: String = body.split_whitespace().collect();
    let b = STANDARD.decode(body).map_err(|_| "the signature is damaged: copy all of its lines")?;
    let mut r = Reader(&b);
    if r.take(MAGIC.len())? != MAGIC || r.take(4)? != [0, 0, 0, 1] {
        return Err("this is no SSH signature of version 1".into());
    }
    let key = Public::from_blob(r.string()?)?;
    let made_for = r.text()?;
    let reserved = r.string()?;
    let hash = r.text()?;
    let signature = r.string()?;
    r.end()?;
    if made_for != namespace {
        return Err(format!("the signature was made for `{made_for}`, not for `{namespace}`"));
    }
    let signed = signed_data(message, namespace, reserved, &hash)?;

    let mut s = Reader(signature);
    if s.text()? != key.kind() {
        return Err("the signature is of another type than its key".into());
    }
    let raw: [u8; 64] = s.string()?.try_into().map_err(|_| "the signature has another length")?;
    let data = match &key.application {
        None => signed,
        Some(application) => {
            let flags = s.take(1)?[0];
            let counter = s.take(4)?;
            if flags & TOUCHED == 0 {
                return Err("the security key says that nobody touched it".into());
            }
            let mut d = Sha256::digest(application.as_bytes()).to_vec();
            d.push(flags);
            d.extend(counter);
            d.extend(Sha256::digest(&signed));
            d
        }
    };
    s.end()?;
    VerifyingKey::from_bytes(&key.key)
        .and_then(|k| k.verify_strict(&data, &Signature::from_bytes(&raw)))
        .map_err(|_| "the signature does not belong to this content")?;
    Ok(key)
}

/// Signs with a plain key that this program holds, such as an installation's own.
pub fn sign(message: &[u8], namespace: &str, key: &SigningKey) -> String {
    let data = signed_data(message, namespace, b"", "sha512").expect("sha512 is known");
    let mut signature = vec![];
    put(&mut signature, PLAIN.as_bytes());
    put(&mut signature, &key.sign(&data).to_bytes());
    let mut b = MAGIC.to_vec();
    b.extend(1u32.to_be_bytes());
    for part in [&Public::from_key(key).blob[..], namespace.as_bytes(), b"", b"sha512", &signature] {
        put(&mut b, part);
    }
    let text = STANDARD.encode(b);
    let lines: Vec<&str> = text.as_bytes().chunks(70).filter_map(|c| std::str::from_utf8(c).ok()).collect();
    format!("{BEGIN}\n{}\n{END}\n", lines.join("\n"))
}

fn signed_data(message: &[u8], namespace: &str, reserved: &[u8], hash: &str) -> Result<Vec<u8>, String> {
    let digest = match hash {
        "sha512" => Sha512::digest(message).to_vec(),
        "sha256" => Sha256::digest(message).to_vec(),
        _ => return Err(format!("the hash {hash} is not read")),
    };
    let mut d = MAGIC.to_vec();
    for part in [namespace.as_bytes(), reserved, hash.as_bytes(), &digest] {
        put(&mut d, part);
    }
    Ok(d)
}

fn put(out: &mut Vec<u8>, b: &[u8]) {
    out.extend((b.len() as u32).to_be_bytes());
    out.extend(b);
}
struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (a, b) = self.0.split_at_checked(n).ok_or("the signature or key is cut off")?;
        self.0 = b;
        Ok(a)
    }
    fn string(&mut self) -> Result<&'a [u8], String> {
        let n = u32::from_be_bytes(self.take(4)?.try_into().expect("four bytes"));
        self.take(n as usize)
    }
    fn text(&mut self) -> Result<String, String> {
        String::from_utf8(self.string()?.into()).map_err(|_| "the signature or key is damaged".into())
    }
    fn end(&self) -> Result<(), String> {
        if self.0.is_empty() { Ok(()) } else { Err("the signature or key goes on after its end".into()) }
    }
}

#[cfg(test)]
mod tests;
