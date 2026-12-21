//! Values that nobody should write into a file. A value in Git stays there for ever.

/// The kind of key that one line holds, if it looks like one of a known service.
pub fn known_key(line: &str) -> Option<&'static str> {
    if line.contains("-----BEGIN ") && line.contains("PRIVATE KEY") {
        return Some("a private key");
    }
    let long = |t: &str, n: usize| {
        t.len() >= n && t.bytes().take(n).all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    };
    let starts = [
        ("AKIA", 16, "an access key of AWS"),
        ("ASIA", 16, "an access key of AWS"),
        ("ghp_", 30, "a token of GitHub"),
        ("github_pat_", 30, "a token of GitHub"),
        ("ghs_", 30, "a token of GitHub"),
        ("glpat-", 18, "a token of GitLab"),
        ("xoxb-", 20, "a token of Slack"),
        ("xoxp-", 20, "a token of Slack"),
        ("sk_live_", 20, "a key of Stripe"),
        ("AIza", 30, "a key of Google"),
        ("hvs.", 20, "a token of Vault"),
    ];
    let found =
        starts.iter().find(|(p, n, _)| line.match_indices(p).any(|(i, _)| long(&line[i + p.len()..], *n)));
    found.map(|s| s.2)
}
/// An address such as `postgres://user:…@host/name`.
fn password_in_address(t: &str) -> bool {
    t.match_indices("://").any(|(i, _)| {
        let rest = &t[i + 3..];
        let host = rest.split(['/', ' ', '"', '\'', '?', '#']).next().unwrap_or_default();
        let user = host.rsplit_once('@').and_then(|(u, _)| u.split_once(':'));
        user.is_some_and(|(_, p)| !p.is_empty() && !p.starts_with(['$', '{', '<', '*']))
    })
}
/// Whether people call a secret like this: `DB_PASSWORD`, `stripeApiKey`.
pub fn secret_name(name: &str) -> bool {
    let n: String =
        name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    let about =
        ["arn", "name", "id", "path", "file", "url", "uri", "ttl", "type", "length", "expiry", "seconds"];
    ["password", "passwd", "passphrase", "secret", "token", "apikey", "accesskey", "privatekey", "credential"]
        .iter()
        .any(|w| n.contains(w))
        && !about.iter().any(|a| n.ends_with(a))
}
/// Whether text under this name is a value itself, and does not only say where the value is.
fn is_value(t: &str) -> bool {
    let t = t.trim().trim_matches(['"', '\'']);
    let points = ["arn:", "{{resolve:", "$", "/", "s3://", "ssm:", "vault:"];
    let plain = ["true", "false", "none", "null"];
    !t.is_empty() && !points.iter().any(|p| t.starts_with(p)) && !plain.contains(&&*t.to_ascii_lowercase())
}
/// Why this text should not be written down. `name` is what its place is called, where people chose that.
pub fn suspect(name: Option<&str>, text: &str) -> Option<&'static str> {
    if let Some(k) = text.lines().find_map(known_key) {
        return Some(k);
    }
    if password_in_address(text) {
        return Some("an address with a password");
    }
    (name.is_some_and(secret_name) && is_value(text)).then_some("a secret, by its name")
}
/// The same for a whole script or file of settings, where a line sets a name to a value.
pub fn suspect_in_script(text: &str) -> Option<&'static str> {
    suspect(None, text).or_else(|| {
        text.lines().find_map(|l| {
            let (k, v) = l.split_once(['=', ':'])?;
            let k = k.trim().rsplit([' ', '-', '"']).find(|w| !w.is_empty())?;
            (secret_name(k) && is_value(v)).then_some("a secret in a script, by its name")
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_looks_like_a_secret() {
        let address = format!("postgres://shop:{}@db:5432/shop", "x");
        for (n, t) in [("DB_PASSWORD", "x"), ("stripeApiKey", "x"), ("DATABASE_URL", address.as_str())] {
            assert!(suspect(Some(n), t).is_some(), "{n}={t}");
        }
        for (n, t) in [
            ("DB_PASSWORD_ARN", "arn:aws:secretsmanager:eu-central-1:1:x"),
            ("DB_PASSWORD", "arn:aws:secretsmanager:eu-central-1:1:x"),
            ("API_TOKEN", "{{resolve:secretsmanager:x}}"),
            ("TOKEN_TTL", "3600"),
            ("URL", "https://shop.example/a:b@c"),
            ("DATABASE_URL", "postgres://shop@db/shop"),
            ("MODE", "production"),
        ] {
            assert_eq!(suspect(Some(n), t), None, "{n}={t}");
        }
        let script = |v: &str| format!("#!/bin/sh\nexport DB_PASSWORD={v}\necho ok\n");
        assert!(suspect_in_script(&script("x")).is_some());
        assert_eq!(suspect_in_script(&script("$(aws ssm get-parameter x)")), None);
    }
}
