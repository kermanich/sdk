//! Typed text: sizes, CPU amounts, durations and shares. Files keep what a person wrote,
//! comparison uses the parsed number, so `1024Mi` equals `1Gi`.

/// Bytes: `512Mi`, `20Gi`, `1500`, `5G`.
pub fn size(s: &str) -> Option<u64> {
    let (n, unit) = split(s)?;
    let f: u64 = match unit {
        "" => 1,
        "Ki" => 1 << 10,
        "Mi" => 1 << 20,
        "Gi" => 1 << 30,
        "Ti" => 1 << 40,
        "k" => 1_000,
        "M" => 1_000_000,
        "G" => 1_000_000_000,
        "T" => 1_000_000_000_000,
        _ => return None,
    };
    n.checked_mul(f)
}
/// Thousandths of a CPU: `500m`, `2`.
pub fn cpu(s: &str) -> Option<u64> {
    match split(s)? {
        (n, "") => n.checked_mul(1000),
        (n, "m") => Some(n),
        _ => None,
    }
}
/// Milliseconds: `250ms`, `30s`, `5m`, `2h`, `7d`, also `1h30m`.
pub fn duration(s: &str) -> Option<u64> {
    let mut total = 0u64;
    let mut rest = s;
    if rest.is_empty() {
        return None;
    }
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit())?;
        let n: u64 = rest[..digits].parse().ok()?;
        rest = &rest[digits..];
        let end = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
        let f = match &rest[..end] {
            "ms" => 1,
            "s" => 1_000,
            "m" => 60_000,
            "h" => 3_600_000,
            "d" => 86_400_000,
            _ => return None,
        };
        total = total.checked_add(n.checked_mul(f)?)?;
        rest = &rest[end..];
    }
    Some(total)
}
/// Percent: `25%`, at most 100.
pub fn share(s: &str) -> Option<u64> {
    match split(s)? {
        (n, "%") if n <= 100 => Some(n),
        _ => None,
    }
}
fn split(s: &str) -> Option<(u64, &str)> {
    let at = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    Some((s[..at].parse().ok()?, &s[at..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn units() {
        assert_eq!(size("1024Mi"), size("1Gi"));
        assert_eq!((size("5x"), size(""), size("-1")), (None, None, None));
        assert_eq!(size("99999999999999Ti"), None);
        assert_eq!((cpu("2"), cpu("500m")), (Some(2000), Some(500)));
        assert_eq!(duration("1h30m"), duration("90m"));
        assert_eq!((duration("5"), duration("m"), duration("")), (None, None, None));
        assert_eq!((share("25%"), share("101%")), (Some(25), None));
    }
}
