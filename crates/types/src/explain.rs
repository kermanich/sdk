//! What a person reads about a kind or one of its fields. From the definitions alone, so it needs no core.
use crate::{all, get, packages, parts};
use kermanich_model::{
    Definition, Field, OnChange, Type,
    definition::{BUILD, nearest},
};
use std::collections::BTreeMap;

/// Kinds for tests of kermanich itself.
pub fn is_hidden(d: &Definition) -> bool {
    d.name.starts_with("sim/")
}
/// Every kind that somebody may write: its name, who describes it, and its first sentence. Kinds of a cloud
/// come after ours, and without a sentence: their descriptions are read only when one is asked for.
pub fn kinds() -> Vec<(String, String, String)> {
    let one = |d: &Definition| {
        let publisher = d.name.split('/').next().unwrap_or_default().to_owned();
        (d.kind().to_owned(), publisher, sentence(&d.about))
    };
    let mut out: Vec<_> = all().values().filter(|d| !is_hidden(d)).map(one).collect();
    for p in packages() {
        out.extend(p.kinds().map(|k| (k.to_owned(), p.head.publisher.clone(), String::new())));
    }
    out
}
fn sentence(s: &str) -> String {
    s.split_once(". ").map_or(s, |x| x.0).trim_end_matches('.').to_owned()
}

/// An example for a kind, as it stands in a file.
pub fn example(kind: &str) -> Option<&'static str> {
    let of = |d: &&str| d.lines().any(|l| l.strip_prefix("kind: ") == Some(kind));
    examples().split("\n---\n").map(|d| d.trim_matches('\n')).find(of)
}
/// All of them. Together they are one target.
pub fn examples() -> &'static str {
    let text = include_str!("../definitions/examples.yaml");
    text.split_once('\n').map_or(text, |x| x.1)
}

/// The kind as it is written, whatever case somebody typed.
pub fn kind(k: &str) -> Option<String> {
    let ours = all().keys().chain(parts().keys()).find(|x| x.eq_ignore_ascii_case(k)).cloned();
    ours.or_else(|| {
        packages().iter().find_map(|p| p.kinds().find(|x| x.eq_ignore_ascii_case(k)).map(str::to_owned))
    })
}
/// The part that describes a value of the type `any`.
pub fn part_of(f: &Field) -> Option<&'static Definition> {
    f.like.as_ref().and_then(|(p, _)| parts().get(p))
}
/// Through lists, maps and parts to where fields have names.
fn inside(mut f: &Field) -> &Field {
    loop {
        f = match (part_of(f), f.shape()) {
            (Some(p), _) => &p.spec,
            (None, Type::List(i) | Type::Map(i)) => i,
            _ => return f,
        }
    }
}
fn field<'a>(f: &'a Field, name: &str) -> Result<&'a Field, Vec<&'a String>> {
    let f = inside(f);
    let all = if let Type::Either(l) = f.shape() { &l[..] } else { std::slice::from_ref(f) };
    let mut names = vec![];
    for f in all {
        if let Type::Object(m) = f.shape() {
            if let Some(f) = m.get(name) {
                return Ok(f);
            }
            names.extend(m.keys());
        }
    }
    Err(names)
}

/// Ways to fields of this name further inside, the shortest first. `<name>` stands for a key that people choose.
fn deeper(f: &Field, at: &str, name: &str) -> Vec<String> {
    let (mut out, mut now) = (vec![], vec![(f, at.to_owned())]);
    // Types can contain themselves, so there is an end.
    for _ in 0..6 {
        let mut next = vec![];
        for (mut f, mut at) in now {
            loop {
                f = match (part_of(f), f.shape()) {
                    (Some(p), _) => &p.spec,
                    (None, Type::List(i)) => i,
                    (None, Type::Map(i)) => {
                        at += ".<name>";
                        i
                    }
                    _ => break,
                }
            }
            let all = if let Type::Either(l) = f.shape() { &l[..] } else { std::slice::from_ref(f) };
            for f in all {
                let Type::Object(m) = f.shape() else { continue };
                let mut fields: Vec<_> = m.iter().filter(|(_, f)| f.since <= BUILD).collect();
                fields.sort_by_key(|(_, f)| f.order);
                for (k, f) in fields {
                    let way = format!("{at}.{k}");
                    if k == name && !out.contains(&way) {
                        out.push(way.clone());
                    }
                    next.push((f, way));
                }
            }
        }
        now = next;
    }
    out
}

/// The fields below a path, with their first sentence. Empty when there is no such path.
pub fn below(path: &str) -> Vec<(String, String)> {
    let mut words = path.split('.');
    let Some(d) = kind(words.next().unwrap_or_default()).and_then(|k| get(&k).or_else(|| parts().get(&k)))
    else {
        return vec![];
    };
    let mut f = &d.spec;
    for w in words {
        let Ok(next) = field(f, w) else { return vec![] };
        f = next;
    }
    let f = inside(f);
    let all = if let Type::Either(l) = f.shape() { &l[..] } else { std::slice::from_ref(f) };
    let maps = all.iter().filter_map(|f| if let Type::Object(m) = f.shape() { Some(m) } else { None });
    let known = maps.flatten().filter(|(_, f)| f.since <= BUILD);
    known.map(|(k, f)| (k.clone(), sentence(&f.about))).collect()
}

/// `Service`, `Service.rollout.checks`, `Service.pod.containers.image`, `Pod`. An error says what was meant.
pub fn explain(path: &str) -> Result<String, String> {
    // `<name>` is how we write a key that people choose, and it has no text of its own.
    let mut words = path.split('.').filter(|p| *p != "spec" && !p.is_empty() && !p.starts_with('<'));
    let asked = words.next().unwrap_or_default();
    let name = kind(asked);
    let Some(d) = name.as_ref().and_then(|k| get(k).or_else(|| parts().get(k))) else {
        let known: Vec<String> = all().values().filter(|d| !is_hidden(d)).map(|d| d.kind().into()).collect();
        let meant = nearest(asked, known.iter()).map(|n| format!(" Did you mean {n}?")).unwrap_or_default();
        return Err(format!("there is no kind {asked}.{meant} Known are {}", known.join(", ")));
    };
    let (mut f, mut at) = (&d.spec, d.kind().to_owned());
    let mut top = true;
    for w in words {
        f = match field(f, w) {
            Ok(f) => f,
            Err(names) => {
                let text = format!("{at} has no field `{w}`");
                // Most people type what they look for, and not where it is.
                let last = path.rsplit('.').next().unwrap_or(w);
                let ways = deeper(f, &at, last);
                if let Some(way) = ways.first() {
                    let more = match &ways[1..] {
                        [] => String::new(),
                        l => format!("\nAlso: {}\n", l[..l.len().min(4)].join(", ")),
                    };
                    return Ok(format!("{text}. It is further inside: {way}\n\n{}{more}", explain(way)?));
                }
                let meant = nearest(w, names.into_iter());
                return Err(text + &meant.map(|n| format!(". Did you mean `{n}`?")).unwrap_or_default());
            }
        };
        at += &format!(".{w}");
        top = false;
    }
    let mut out = if top { format!("{at}\n") } else { format!("{at}  {}{}\n", f.short(), notes(f)) };
    let about = if top { &d.about } else { &f.about };
    for a in [Some(about), part_of(f).map(|p| &p.about)].into_iter().flatten().filter(|a| !a.is_empty()) {
        out += &format!("{a}\n");
    }
    match inside(f).shape() {
        Type::Object(m) => fields(m, &mut out),
        Type::Either(l) => {
            out += "\nOne of:\n";
            for f in l {
                let about = if f.about.is_empty() { String::new() } else { format!("  {}", f.about) };
                out += &format!("  {}{about}\n", f.short());
            }
        }
        _ => {}
    }
    if top && !d.gives.is_empty() {
        out += &format!("\nKeys for `uses` and `from`: {}\n", d.gives.join(", "));
    }
    if let Some(e) = top.then(|| example(d.kind())).flatten() {
        out += "\nExample:\n\n";
        e.lines().for_each(|l| out += &format!("  {l}\n"));
    }
    if top && !d.operations.is_empty() {
        let names: Vec<&str> = d.operations.keys().map(String::as_str).collect();
        out += &format!("\nOperations: {}\n", names.join(", "));
    }
    Ok(out)
}
fn fields(m: &BTreeMap<String, Field>, out: &mut String) {
    let (mut now, later): (Vec<_>, Vec<_>) = m.iter().partition(|(_, f)| f.since <= BUILD);
    now.sort_by_key(|(_, f)| f.order);
    if !now.is_empty() {
        out.push('\n');
    }
    for (k, f) in now {
        *out += &format!("  {k}: {}{}\n", f.short(), notes(f));
        if !f.about.is_empty() {
            *out += &format!("      {}\n", f.about);
        }
    }
    if !later.is_empty() {
        let names: Vec<&str> = later.iter().map(|f| f.0.as_str()).collect();
        *out += &format!("\nPlanned, and refused until then: {}\n", names.join(", "));
    }
}
fn notes(f: &Field) -> String {
    let mut notes = vec![];
    if f.required {
        notes.push("required".to_owned());
    }
    if let Some(j) = f.default.as_ref().and_then(|d| d.to_json().ok()) {
        notes.push(match j.as_str() {
            Some(s) => format!("default {s}"),
            None => format!("default {j}"),
        });
    }
    if f.grow_only {
        notes.push("can only grow".into());
    }
    if f.on_change == Some(OnChange::Refused) {
        notes.push("cannot be changed later".into());
    }
    if f.since > BUILD {
        notes.push(format!("comes with build {}", f.since));
    }
    if notes.is_empty() { String::new() } else { format!(" ({})", notes.join(", ")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn follows_a_path_into_the_parts() {
        let t = explain("service.pod.containers.checks.ready.http").unwrap();
        assert!(t.starts_with("Service.pod.containers.checks.ready.http  text\n"), "{t}");
        assert!(explain("Service.uses").unwrap().contains("  ref: "));
        assert!(explain("Service.pod.containers.env").unwrap().contains("One of:"));
        assert!(explain("Service.pod.containers.env.self").unwrap().contains("name | address"));
        assert!(explain("NetworkPolicy.allow.from.namespace").is_ok());
        assert!(explain("Workflow.steps.raisePin.to").is_ok());
        assert!(explain("Pod").unwrap().contains("containers"));
        for (path, want) in [
            ("Servce", "Did you mean Service?"),
            ("Service.rolout", "Service has no field `rolout`. Did you mean `rollout`?"),
            ("Service.pod.containers.imgae", "Did you mean `image`?"),
            ("", "Known are"),
        ] {
            let e = explain(path).unwrap_err();
            assert!(e.contains(want), "{want} not in {e}");
        }
    }
    #[test]
    fn a_field_further_inside_is_found() {
        let t = explain("Service.image").unwrap();
        let way = "Service.pod.containers.<name>.image";
        assert!(
            t.starts_with(&format!("Service has no field `image`. It is further inside: {way}\n\n")),
            "{t}"
        );
        assert_eq!(t.split_once("\n\n").unwrap().1.split("\nAlso: ").next().unwrap(), explain(way).unwrap());
        assert!(explain("service.containers.image").unwrap().contains(way));
        // Nothing of this name anywhere, so the usual question.
        assert!(explain("Service.rolout").unwrap_err().contains("Did you mean `rollout`?"));
    }
    /// Every field that somebody may write can be asked for, and every `any` says what it holds.
    #[test]
    fn everything_can_be_explained() {
        fn walk(f: &Field, at: &str, depth: u32, seen: &mut u32) {
            assert!(explain(at).is_ok(), "{at}");
            *seen += 1;
            if let (Type::Object(m), true) = (inside(f).shape(), depth < 9) {
                for (k, f) in m.iter().filter(|f| f.1.since <= BUILD) {
                    let any = matches!(inside(f).shape(), Type::Any);
                    assert!(!any || !f.about.is_empty(), "{at}.{k}: any data, and nothing says which");
                    walk(f, &format!("{at}.{k}"), depth + 1, seen);
                }
            }
        }
        let mut seen = 0;
        for d in all().values().chain(parts().values()) {
            walk(&d.spec, d.kind(), 0, &mut seen);
        }
        assert!(seen > 300, "{seen}");
        let k = kinds();
        assert!(k.iter().all(|k| example(&k.0).is_some()), "a kind without an example");
        assert!(k.iter().all(|k| !k.2.is_empty()) && k.iter().any(|k| k.0 == "Service"), "{k:?}");
    }
}
