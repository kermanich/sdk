//! Names of images and of the registries that they come from.

/// Registry and repository of an image, with the short names of Docker Hub written out.
pub fn repository(image: &str) -> (String, String) {
    let name = image.split_once('@').map_or(image, |x| x.0);
    // A tag is behind the last slash. Before it a colon belongs to a port.
    let name = match name.rsplit_once(':') {
        Some((n, tag)) if !tag.contains('/') => n,
        _ => name,
    };
    let (host, rest) = match name.split_once('/') {
        Some((h, r)) if h.contains(['.', ':']) || h == "localhost" => (h.to_ascii_lowercase(), r.to_owned()),
        _ => ("docker.io".into(), name.to_owned()),
    };
    match host.as_str() {
        "docker.io" | "index.docker.io" | "registry-1.docker.io" => {
            ("docker.io".into(), if rest.contains('/') { rest } else { format!("library/{rest}") })
        }
        _ => (host, rest),
    }
}
/// How many characters of the repository a login for `registry` names, or `None` when it is for another place.
/// The longest one is the right one.
pub fn fits(registry: &str, (host, repository): &(String, String)) -> Option<usize> {
    let (h, path) = registry.split_once('/').unwrap_or((registry, ""));
    let below = || repository.strip_prefix(path).is_some_and(|r| r.is_empty() || r.starts_with('/'));
    (h == host && (path.is_empty() || below())).then_some(path.len())
}
/// What is wrong with the `registry` of a secret.
pub fn problem(registry: &str) -> Option<&'static str> {
    let (host, path) = registry.split_once('/').map_or((registry, None), |(h, p)| (h, Some(p)));
    let (name, port) = host.split_once(':').map_or((host, None), |(n, p)| (n, Some(p)));
    let plain = |s: &str, more: &str| {
        !s.is_empty()
            && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || more.as_bytes().contains(&b))
    };
    let good = plain(name, ".-")
        && (name.contains('.') || port.is_some() || name == "localhost")
        && port.is_none_or(|p| p.parse::<u16>().is_ok_and(|p| p > 0))
        && path.is_none_or(|p| p.split('/').all(|x| plain(x, "._-")));
    match name {
        _ if !good => Some("is no registry like ghcr.io, ghcr.io/acme or registry.example.com:5000"),
        "index.docker.io" | "registry-1.docker.io" => Some("is written docker.io"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_login_fits_only_its_registry() {
        let of = |i: &str| {
            let (h, r) = repository(i);
            format!("{h}/{r}")
        };
        assert_eq!(of("nginx@sha256:x"), "docker.io/library/nginx");
        assert_eq!(of("acme/web:1.2@sha256:x"), "docker.io/acme/web");
        assert_eq!(of("index.docker.io/acme/web"), "docker.io/acme/web");
        assert_eq!(of("GHCR.io/acme/web:1"), "ghcr.io/acme/web");
        assert_eq!(of("localhost/web"), "localhost/web");
        assert_eq!(of("127.0.0.1:5555/shop:2@sha256:x"), "127.0.0.1:5555/shop");
        let fits = |r: &str, i: &str| super::fits(r, &repository(i));
        assert_eq!(fits("ghcr.io", "ghcr.io/acme/web"), Some(0));
        assert_eq!(fits("ghcr.io/acme", "ghcr.io/acme/web"), Some(4));
        assert_eq!(fits("ghcr.io/acme/web", "ghcr.io/acme/web:2"), Some(8));
        for i in ["ghcr.io/acme2/web", "ghcr.io.evil.example/acme/web", "evil.example/ghcr.io/acme/web"] {
            assert_eq!(fits("ghcr.io/acme", i), None, "{i}");
        }
        assert_eq!(fits("ghcr.io", "ghcr.io:444/acme/web"), None, "another port is another place");
        for good in ["ghcr.io", "docker.io/acme", "registry.example.com:5000/a/b_c", "localhost:5000"] {
            assert_eq!(problem(good), None, "{good}");
        }
        for bad in
            ["", "ghcr", "https://ghcr.io", "me@ghcr.io", "ghcr.io/", "a.b:0", "GHCR.io", "index.docker.io"]
        {
            assert!(problem(bad).is_some(), "{bad}");
        }
    }
}
