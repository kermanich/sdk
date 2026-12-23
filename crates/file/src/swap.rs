//! Another image in files, on their way to an installation: one that was built here instead of the one that
//! production runs. The files themselves stay as they are.
//!
//! It works on the text, so every line keeps its number for messages.

/// Replaces every image of this repository, such as `registry.example.com/shop`, whatever its tag and digest.
/// Also says how many there were.
pub fn image(text: &str, repository: &str, new: &str) -> (String, usize) {
    let (mut out, mut rest, mut n) = (String::with_capacity(text.len()), text, 0);
    if repository.is_empty() {
        return (text.into(), 0);
    }
    while let Some(at) = rest.find(repository) {
        let end = at + repository.len();
        let begins = !rest[..at].ends_with(part_of_a_name) && !(at == 0 && out.ends_with(part_of_a_name));
        out.push_str(&rest[..at]);
        match version(&rest[end..]).filter(|_| begins) {
            Some(more) => {
                out.push_str(new);
                n += 1;
                rest = &rest[end + more..];
            }
            None => {
                out.push_str(repository);
                rest = &rest[end..];
            }
        }
    }
    (out + rest, n)
}
fn part_of_a_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || "./:_-".contains(c)
}
/// Length of `:v1@sha256:…` with a full digest. Without one it is no image that we run, but some other text.
fn version(t: &str) -> Option<usize> {
    let tag = match t.strip_prefix(':') {
        Some(r) => 1 + r.find(|c: char| !(c.is_ascii_alphanumeric() || "._-".contains(c)))?,
        None => 0,
    };
    let digest = t[tag..].strip_prefix("@sha256:")?;
    let digits = digest.bytes().take_while(u8::is_ascii_hexdigit).count();
    (digits == 64).then_some(tag + "@sha256:".len() + 64)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_images_of_this_repository() {
        let d = "ab".repeat(32);
        let new = format!("127.0.0.1:5000/shop@sha256:{}", "0".repeat(64));
        let t = format!(
            "a: r.example/shop@sha256:{d}\nb: \"r.example/shop:v1@sha256:{d}\"\nc: r.example/shop-admin@sha256:{d}\n\
             d: my.r.example/shop@sha256:{d}\ne: r.example/shop\nf: r.example/shop@sha256:{d}0\ng: {{image: r.example/shop@sha256:{d}}}\n"
        );
        let (out, n) = image(&t, "r.example/shop", &new);
        assert_eq!(n, 3, "{out}");
        for (l, want) in [(0, true), (1, true), (2, false), (3, false), (4, false), (5, false), (6, true)] {
            let line = out.lines().nth(l).unwrap();
            assert_eq!(line.contains(&new), want, "{line}");
            assert!(want || line == t.lines().nth(l).unwrap());
        }
        assert_eq!(image(&t, "", &new).1, 0);
    }
}
