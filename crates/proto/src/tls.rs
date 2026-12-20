//! Connections between machines: TLS 1.3 in which each side is known by its own key.
//!
//! There is no authority and nothing expires. Both sides show a certificate that they signed
//! themselves, only because TLS wants one. What counts is the key in it: the caller knows which key
//! it expects, and the answering side looks the key up in its list. The handshake proves that the
//! other side holds the key.
use ring::signature::{Ed25519KeyPair, KeyPair as _};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, DistinguishedName, Error, ServerConfig,
    SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{CryptoProvider, ring as provider, verify_tls13_signature},
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime},
    server::{
        ParsedCertificate,
        danger::{ClientCertVerified, ClientCertVerifier},
    },
    version::TLS13,
};
use serde::{Deserialize, Serialize};
use std::{
    fmt, fs, io, io::Write as _, os::unix::fs::OpenOptionsExt as _, path::Path, sync::Arc, time::Duration,
};
use tokio::net::TcpStream;
use zeroize::Zeroizing;

/// For nodes and people.
pub const CORE_PORT: u16 = 14610;
/// Between members of the store.
pub const MEMBER_PORT: u16 = 14611;
const PATIENCE: Duration = Duration::from_secs(5);

/// Ed25519. Shown as `SHA256:` and the hash of its 32 bytes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PublicKey(pub [u8; 32]);
impl PublicKey {
    /// All of it, for a person to carry.
    pub fn hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }
    pub fn from_hex(t: &str) -> Option<PublicKey> {
        if t.len() != 64 || !t.is_ascii() {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&t[2 * i..2 * i + 2], 16).ok();
        let all: Option<Vec<u8>> = (0..32).map(byte).collect();
        Some(PublicKey(all?.try_into().ok()?))
    }
    pub fn fingerprint(&self) -> String {
        let hash = ring::digest::digest(&ring::digest::SHA256, &self.0);
        let hex: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        format!("SHA256:{hex}")
    }
}
impl fmt::Display for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.fingerprint())
    }
}
impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.fingerprint())
    }
}

/// The private key of a machine or a person. It never leaves the place where it was made.
#[derive(Clone)]
pub struct SecretKey(Zeroizing<[u8; 32]>);
impl SecretKey {
    pub fn fresh() -> SecretKey {
        let mut seed = Zeroizing::new([0; 32]);
        let random = ring::rand::SystemRandom::new();
        ring::rand::SecureRandom::fill(&random, &mut *seed).expect("the system gives random numbers");
        SecretKey(seed)
    }
    pub fn from_seed(seed: [u8; 32]) -> SecretKey {
        SecretKey(Zeroizing::new(seed))
    }
    /// The secret itself, to carry it to another machine of the same owner.
    pub fn seed(&self) -> Zeroizing<[u8; 32]> {
        self.0.clone()
    }
    /// Reads the key, or makes it if there is no file. A file that cannot be read as a key is an
    /// error: a new key in its place would be another machine.
    pub fn load_or_create(path: &Path) -> io::Result<SecretKey> {
        match fs::read(path).map(Zeroizing::new) {
            Ok(b) => match <[u8; 32]>::try_from(&b[..]) {
                Ok(seed) => Ok(SecretKey::from_seed(seed)),
                Err(_) => Err(io::Error::other(format!("{} holds no key", path.display()))),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let k = SecretKey::fresh();
                let new = path.with_extension("new");
                let _ = fs::remove_file(&new);
                let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
                f.write_all(&*k.0)?;
                f.sync_all()?;
                fs::rename(&new, path)?;
                if let Some(dir) = path.parent() {
                    fs::File::open(dir)?.sync_all()?;
                }
                Ok(k)
            }
            Err(e) => Err(e),
        }
    }
    fn pair(&self) -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&*self.0).expect("every 32 bytes are a key")
    }
    pub fn public(&self) -> PublicKey {
        PublicKey(self.pair().public_key().as_ref().try_into().expect("32 bytes"))
    }
    pub fn sign(&self, message: &[u8]) -> Vec<u8> {
        self.pair().sign(message).as_ref().to_vec()
    }
    fn pkcs8(&self) -> PrivatePkcs8KeyDer<'static> {
        // RFC 8410, section 7: a fixed beginning, then the 32 bytes.
        let mut der = b"\x30\x2e\x02\x01\x00\x30\x05\x06\x03\x2b\x65\x70\x04\x22\x04\x20".to_vec();
        der.extend(&*self.0);
        der.into()
    }
    fn certificate(&self) -> io::Result<CertificateDer<'static>> {
        let pair = rcgen::KeyPair::try_from(&self.pkcs8()).map_err(io::Error::other)?;
        let p = rcgen::CertificateParams::new(vec![NAME.into()]).map_err(io::Error::other)?;
        Ok(p.self_signed(&pair).map_err(io::Error::other)?.into())
    }
}
impl PublicKey {
    /// Was this signed with the private half?
    pub fn signed(&self, message: &[u8], signature: &[u8]) -> bool {
        let key = ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &self.0);
        key.verify(message, signature).is_ok()
    }
}

/// The same library that node and postgres use already. It has no key exchange that a future quantum
/// computer cannot break; the one that has needs a C build chain for every platform.
#[allow(deprecated)]
fn suite() -> Arc<CryptoProvider> {
    Arc::new(provider::default_provider())
}

const NAME: &str = "kermanich.internal";

/// What a connection is for. Both sides must mean the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Node,
    Person,
    Member,
    /// From a node to the courier on a core's machine. The core passes it on unchanged.
    Courier,
}
impl Purpose {
    const ALL: [Purpose; 4] = [Purpose::Node, Purpose::Person, Purpose::Member, Purpose::Courier];
    fn name(self) -> &'static [u8] {
        match self {
            Purpose::Node => b"kermanich-node/1",
            Purpose::Person => b"kermanich-person/1",
            Purpose::Member => b"kermanich-member/1",
            Purpose::Courier => b"kermanich-courier/1",
        }
    }
}

fn key_in(cert: &CertificateDer<'_>) -> Result<PublicKey, Error> {
    let info = ParsedCertificate::try_from(cert)?.subject_public_key_info();
    // RFC 8410, section 4: the algorithm, then a bit string of 32 bytes.
    let key = info.strip_prefix(b"\x30\x2a\x30\x05\x06\x03\x2b\x65\x70\x03\x21\x00".as_slice());
    let key = key.and_then(|k| <[u8; 32]>::try_from(k).ok());
    key.map(PublicKey).ok_or(Error::InvalidCertificate(CertificateError::BadEncoding))
}

#[derive(Debug)]
struct ByKey {
    /// Keys that the caller expects. Empty for the answering side, which looks afterwards.
    expect: Vec<PublicKey>,
    suite: Arc<CryptoProvider>,
}
impl ByKey {
    fn proof(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, dss, &self.suite.signature_verification_algorithms)
    }
}
fn only_tls13() -> Result<HandshakeSignatureValid, Error> {
    Err(Error::General("only TLS 1.3 is spoken here".into()))
}
impl ServerCertVerifier for ByKey {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        match self.expect.contains(&key_in(cert)?) {
            true => Ok(ServerCertVerified::assertion()),
            false => Err(Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure)),
        }
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        only_tls13()
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.proof(message, cert, dss)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
}
impl ClientCertVerifier for ByKey {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    fn verify_client_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> Result<ClientCertVerified, Error> {
        key_in(cert).map(|_| ClientCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        only_tls13()
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.proof(message, cert, dss)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
}

pub type Dialed = tokio_rustls::client::TlsStream<TcpStream>;
pub type Accepted = tokio_rustls::server::TlsStream<TcpStream>;

/// A machine that lost its power says no farewell. Whoever only listens would wait for ever, so the kernel
/// asks: after 10 s of silence, and three times more within 15 s.
fn tune(tcp: &TcpStream) -> io::Result<()> {
    tcp.set_nodelay(true)?;
    let ask = socket2::TcpKeepalive::new().with_time(Duration::from_secs(10));
    let ask = ask.with_interval(Duration::from_secs(5)).with_retries(3);
    socket2::SockRef::from(tcp).set_tcp_keepalive(&ask)
}
/// Makes connections under one key.
#[derive(Clone)]
pub struct Dialer {
    cert: CertificateDer<'static>,
    key: SecretKey,
    suite: Arc<CryptoProvider>,
}
impl Dialer {
    pub fn new(key: &SecretKey) -> io::Result<Dialer> {
        let suite = suite();
        Ok(Dialer { cert: key.certificate()?, key: key.clone(), suite })
    }
    /// Connects to `address` (`host:port`). It fails unless the other side proves one of the keys.
    pub async fn dial(&self, address: &str, expect: &[PublicKey], purpose: Purpose) -> io::Result<Dialed> {
        let check = ByKey { expect: expect.to_vec(), suite: self.suite.clone() };
        let mut c = ClientConfig::builder_with_provider(self.suite.clone())
            .with_protocol_versions(&[&TLS13])
            .and_then(|b| {
                b.dangerous()
                    .with_custom_certificate_verifier(Arc::new(check))
                    .with_client_auth_cert(vec![self.cert.clone()], PrivateKeyDer::Pkcs8(self.key.pkcs8()))
            })
            .map_err(io::Error::other)?;
        c.alpn_protocols = vec![purpose.name().to_vec()];
        // An old session would skip the proof of the key.
        c.resumption = rustls::client::Resumption::disabled();
        let name = ServerName::try_from(NAME).expect("a fixed name");
        let connect = async {
            let tcp = TcpStream::connect(address).await?;
            tune(&tcp)?;
            tokio_rustls::TlsConnector::from(Arc::new(c)).connect(name, tcp).await
        };
        let late = || io::Error::new(io::ErrorKind::TimedOut, format!("{address} does not answer"));
        tokio::time::timeout(PATIENCE, connect).await.map_err(|_| late())?
    }
}
/// Answers connections under one key.
#[derive(Clone)]
pub struct Answerer(tokio_rustls::TlsAcceptor);
impl Answerer {
    pub fn new(key: &SecretKey, purposes: &[Purpose]) -> io::Result<Answerer> {
        let suite = suite();
        let check = ByKey { expect: vec![], suite: suite.clone() };
        let cert = key.certificate()?;
        let mut c = ServerConfig::builder_with_provider(suite)
            .with_protocol_versions(&[&TLS13])
            .and_then(|b| {
                b.with_client_cert_verifier(Arc::new(check))
                    .with_single_cert(vec![cert], PrivateKeyDer::Pkcs8(key.pkcs8()))
            })
            .map_err(io::Error::other)?;
        c.alpn_protocols = purposes.iter().map(|p| p.name().to_vec()).collect();
        c.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
        c.send_tls13_tickets = 0;
        Ok(Answerer(Arc::new(c).into()))
    }
    /// The handshake of one connection. The key is proven; whether it may do anything is for the
    /// caller to decide.
    pub async fn accept(&self, tcp: TcpStream) -> io::Result<(Accepted, PublicKey, Purpose)> {
        tune(&tcp)?;
        let late = || io::Error::new(io::ErrorKind::TimedOut, "the handshake took too long");
        let s = tokio::time::timeout(PATIENCE, self.0.accept(tcp)).await.map_err(|_| late())??;
        let state = s.get_ref().1;
        let cert = state.peer_certificates().and_then(|c| c.first());
        let key = cert.ok_or_else(|| io::Error::other("no key was shown"))?;
        let key = key_in(key).map_err(io::Error::other)?;
        let purpose = Purpose::ALL.into_iter().find(|p| Some(p.name()) == state.alpn_protocol());
        let purpose = purpose.ok_or_else(|| io::Error::other("nobody said what this is for"))?;
        Ok((s, key, purpose))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire;
    use tokio::net::TcpListener;

    async fn pair(
        expect_right: bool,
        purpose: Purpose,
    ) -> (io::Result<u32>, io::Result<PublicKey>, PublicKey) {
        let (a, b) = (SecretKey::fresh(), SecretKey::fresh());
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = l.local_addr().unwrap().to_string();
        let answer = Answerer::new(&b, &[Purpose::Node, Purpose::Person]).unwrap();
        let server = tokio::spawn(async move {
            let (mut s, who, p) = answer.accept(l.accept().await?.0).await?;
            assert_eq!(p, Purpose::Node);
            let n: Option<u32> = wire::receive(&mut s).await?;
            wire::send(&mut s, &(n.unwrap() + 1)).await?;
            Ok(who)
        });
        let expect = if expect_right { b.public() } else { SecretKey::fresh().public() };
        let client = async {
            let mut s = Dialer::new(&a)?.dial(&at, &[expect], purpose).await?;
            wire::send(&mut s, &41u32).await?;
            Ok(wire::receive(&mut s).await?.unwrap_or_default())
        };
        let got: io::Result<u32> = client.await;
        (got, server.await.unwrap(), a.public())
    }
    #[tokio::test]
    async fn both_sides_know_each_other_by_key() {
        let (got, who, a) = pair(true, Purpose::Node).await;
        assert_eq!((got.unwrap(), who.unwrap()), (42, a));
    }
    #[tokio::test]
    async fn another_key_or_purpose_is_refused() {
        let (got, who, _) = pair(false, Purpose::Node).await;
        assert!(got.is_err() && who.is_err());
        let (got, who, _) = pair(true, Purpose::Member).await;
        assert!(got.is_err() && who.is_err());
    }
    #[test]
    fn a_key_stays_the_same_and_signs() {
        let p = std::env::temp_dir().join(format!("kerm-key-{}", std::process::id()));
        let _ = fs::remove_file(&p);
        let k = SecretKey::load_or_create(&p).unwrap();
        assert_eq!(SecretKey::load_or_create(&p).unwrap().public(), k.public());
        let s = k.sign(b"hello");
        assert!(k.public().signed(b"hello", &s) && !k.public().signed(b"hullo", &s));
        assert!(k.public().to_string().starts_with("SHA256:"));
        // What is there but is no key must not be replaced by a new one.
        fs::write(&p, b"short").unwrap();
        assert!(SecretKey::load_or_create(&p).is_err());
        assert_eq!(fs::read(&p).unwrap(), b"short");
        fs::remove_file(&p).unwrap();
    }
}
