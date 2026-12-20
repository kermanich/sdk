use super::*;
use std::path::Path;
use std::process::{Command, Stdio};

const NS: &str = "kermanich-approval";

/// A signature as a security key makes it, with a key that the test knows.
fn hardware(message: &[u8], k: &SigningKey, flags: u8) -> (Public, String) {
    let mut blob = vec![];
    put(&mut blob, HARDWARE.as_bytes());
    put(&mut blob, &k.verifying_key().to_bytes());
    put(&mut blob, b"ssh:");
    let signed = signed_data(message, NS, b"", "sha512").unwrap();
    let mut d = Sha256::digest(b"ssh:").to_vec();
    d.push(flags);
    d.extend(7u32.to_be_bytes());
    d.extend(Sha256::digest(&signed));
    let mut s = vec![];
    put(&mut s, HARDWARE.as_bytes());
    put(&mut s, &k.sign(&d).to_bytes());
    s.push(flags);
    s.extend(7u32.to_be_bytes());
    let mut b = MAGIC.to_vec();
    b.extend(1u32.to_be_bytes());
    for p in [&blob[..], NS.as_bytes(), b"", b"sha512", &s] {
        put(&mut b, p);
    }
    (Public::from_blob(&blob).unwrap(), format!("{BEGIN}\n{}\n{END}\n", STANDARD.encode(b)))
}
fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}
/// What the real `ssh-keygen` says about a signature.
fn real_verify(dir: &Path, p: &Public, message: &[u8], sig: &str) -> bool {
    std::fs::write(dir.join("allowed"), format!("ann {}\n", p.line())).unwrap();
    std::fs::write(dir.join("s.sig"), sig).unwrap();
    std::fs::write(dir.join("m"), message).unwrap();
    Command::new("ssh-keygen")
        .args(["-Y", "verify", "-I", "ann", "-n", NS, "-f"])
        .arg(dir.join("allowed"))
        .arg("-s")
        .arg(dir.join("s.sig"))
        .stdin(std::fs::File::open(dir.join("m")).unwrap())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}
fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("kermanich-sign-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn agrees_with_ssh_keygen() {
    let d = scratch("real");
    let run = |args: &[&str]| {
        let s = Command::new("ssh-keygen").args(args).current_dir(&d).output().unwrap();
        assert!(s.status.success(), "{args:?}: {}", String::from_utf8_lossy(&s.stderr));
    };
    run(&["-q", "-t", "ed25519", "-N", "", "-C", "ann", "-f", "k"]);
    std::fs::write(d.join("file"), b"content").unwrap();
    run(&["-Y", "sign", "-n", NS, "-f", "k", "file"]);
    let p = Public::parse(&std::fs::read_to_string(d.join("k.pub")).unwrap()).unwrap();
    let sig = std::fs::read_to_string(d.join("file.sig")).unwrap();
    assert_eq!(verify(b"content", NS, &sig), Ok(p.clone()));
    assert!(verify(b"Content", NS, &sig).is_err());
    assert!(verify(b"content", "git", &sig).unwrap_err().contains("made for"));
    let shown = Command::new("ssh-keygen").args(["-l", "-f"]).arg(d.join("k.pub")).output().unwrap();
    assert!(String::from_utf8_lossy(&shown.stdout).contains(&p.fingerprint()));

    let mine = sign(b"content", NS, &key(1));
    assert!(real_verify(&d, &Public::from_key(&key(1)), b"content", &mine));
    assert!(!real_verify(&d, &Public::from_key(&key(1)), b"other", &mine));
    let (p, sig) = hardware(b"content", &key(2), TOUCHED);
    assert!(
        p.is_hardware() && real_verify(&d, &p, b"content", &sig),
        "the test's security key is real enough"
    );
    assert_eq!(verify(b"content", NS, &sig), Ok(p));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn needs_a_touch() {
    let (_, sig) = hardware(b"x", &key(2), 0);
    assert!(verify(b"x", NS, &sig).unwrap_err().contains("touched"));
}

#[test]
fn every_damaged_bit_is_refused() {
    let (_, hard) = hardware(b"x", &key(2), TOUCHED);
    for sig in [sign(b"x", NS, &key(1)), hard] {
        let good = verify(b"x", NS, &sig).unwrap();
        let body: String = sig.lines().filter(|l| !l.starts_with('-')).collect();
        let b = STANDARD.decode(body).unwrap();
        for i in 0..b.len() * 8 {
            let mut x = b.clone();
            x[i / 8] ^= 1 << (i % 8);
            let t = format!("{BEGIN}\n{}\n{END}", STANDARD.encode(x));
            assert!(verify(b"x", NS, &t).is_err(), "bit {i} of {}", good.line());
        }
        for n in 0..b.len() {
            let t = format!("{BEGIN}\n{}\n{END}", STANDARD.encode(&b[..n]));
            assert!(verify(b"x", NS, &t).is_err());
        }
    }
    for t in ["", "x", BEGIN, "ssh-rsa AAAA"] {
        assert!(verify(b"x", NS, t).is_err() && Public::parse(t).is_err());
    }
}
