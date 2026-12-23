//! `spec.allow` of a `NetworkPolicy`, as far as one can tell without the other objects.
use kermanich_model::{Value, definition::Problem};

/// Mistakes in the rules, with their path. The node refuses a list that it cannot read, so such a
/// thing must not get that far. `home` is the namespace of the policy.
pub fn check(spec: &Value, home: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let space = |r: &Value, k: &str| Some(r.get(k)?.get("namespace")?.as_text()?.to_owned());
    for (i, r) in spec.get("allow").and_then(Value::as_list).unwrap_or_default().iter().enumerate() {
        for k in ["from", "to"] {
            let at = format!("spec.allow.{i}.{k}");
            let Some(e) = r.get(k) else { continue };
            let addresses = e.get("addresses").and_then(Value::as_list);
            let fine = match e.as_text() {
                Some(t) => t == "outside" || t == "any" || t.contains('/'),
                None => e.get("namespace").and_then(Value::as_text).is_some() != addresses.is_some(),
            };
            if !fine {
                out.push((at.clone(), "is no end of a connection. See `explain NetworkPolicy`".into()));
            }
            for (n, a) in addresses.unwrap_or_default().iter().enumerate() {
                if !a.as_text().is_some_and(block) {
                    out.push((format!("{at}.addresses.{n}"), "is no block such as 10.20.0.0/16".into()));
                }
            }
        }
        // Whoever receives a connection allows it. `network::allows` holds to the same.
        if let Some(to) = space(r, "to").filter(|to| !below(home, to)) {
            let text = format!("{to} is not below {home}. A policy there, or in /, opens it");
            out.push((format!("spec.allow.{i}.to"), text));
        }
        if r.get("until").and_then(Value::as_text).is_some_and(|t| day(t).is_none()) {
            out.push((format!("spec.allow.{i}.until"), "is no day such as 2027-03-31".into()));
        }
    }
    out
}
fn block(s: &str) -> bool {
    let Some((a, bits)) = s.split_once('/') else { return false };
    let (Ok(a), Ok(bits)) = (a.parse::<std::net::Ipv4Addr>(), bits.parse::<u32>()) else { return false };
    let host = u32::MAX.checked_shr(bits).unwrap_or(0);
    bits <= 32 && u32::from(a) & host == 0
}
/// Milliseconds since 1970 of the end of a day such as `2027-03-31`.
pub fn day(s: &str) -> Option<u64> {
    let mut p = s.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, d) = (p.next()??, p.next()??, p.next()??);
    if p.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) || y < 1970 {
        return None;
    }
    // Days from civil, with the year starting in March.
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d - 1 - 719_468;
    Some((days as u64 + 1) * 86_400_000)
}
/// Whether a namespace is another one or lies in it.
pub fn below(above: &str, path: &str) -> bool {
    path == above || path.starts_with(&format!("{}/", above.trim_end_matches('/')))
}
/// Fields of an end that are passed over, such as a misspelt `adresses` beside `namespace`. A warning: files
/// from before have to go on working.
pub fn unread(spec: &Value) -> Vec<Problem> {
    let mut out = vec![];
    for (i, r) in spec.get("allow").and_then(Value::as_list).unwrap_or_default().iter().enumerate() {
        for k in ["from", "to"] {
            if let Some(e) = r.get(k) {
                out.extend(crate::parts()["End"].spec.problems(e, &format!("spec.allow.{i}.{k}")));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ends_and_days() {
        let v = |s: &str| kermanich_file::parse("x", s.as_bytes()).unwrap().remove(0).value;
        let bad = |s: &str| check(&v(&format!("allow: [{s}]\n")), "/shop");
        for good in [
            "{from: any, to: Service/a, why: x}",
            "{from: {namespace: /b}, to: {addresses: [10.0.0.0/8]}, why: x, until: 2027-03-31}",
            "{from: outside, to: {namespace: /shop/a}, why: x}",
        ] {
            assert_eq!(bad(good), vec![], "{good}");
        }
        for (rule, at) in [
            ("{from: nobody, to: any}", "spec.allow.0.from"),
            ("{from: {}, to: any}", "spec.allow.0.from"),
            ("{from: any, to: {addresses: [10.0.0.1/8]}}", "spec.allow.0.to.addresses.0"),
            ("{from: any, to: {namespace: /shopping}}", "spec.allow.0.to"),
            ("{from: any, to: any, until: soon}", "spec.allow.0.until"),
        ] {
            assert_eq!(bad(rule).iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), [at], "{rule}");
        }
        let odd = v("allow: [{from: {namespace: /b, adresses: [10.0.0.0/8]}, to: any}]\n");
        assert_eq!(check(&odd, "/shop"), vec![]);
        assert_eq!(unread(&odd).len(), 1);
    }
}
