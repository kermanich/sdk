//! The words of a spec: its kind, its fields, what a choice says, and the operations. The same as `words` of the protocol
//! for what stands in the store as plain data, where a program from before panics at nothing but understands nothing.
//! `known.txt` is made from the definitions of the published state, see `compat/README.md` in the core repository.
use kermanich_model::{Definition, Field, Type, Value, definition::BUILD};
use std::collections::BTreeSet;

/// Everything that our own kinds and their parts can say. The kinds of a cloud come with a package that has a version of
/// its own.
pub fn all() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (kind, d) in crate::all().iter().chain(crate::parts()) {
        out.insert(kind.clone());
        out.extend(
            d.operations.iter().filter(|(_, o)| is_there(o.since)).map(|(n, _)| format!("{kind}!{n}")),
        );
        can(&d.spec, kind, 0, &mut out);
    }
    out
}
/// A field of a later build is known and refused, so nobody has it.
fn is_there(since: u32) -> bool {
    since <= BUILD
}
fn can(f: &Field, at: &str, deep: usize, out: &mut BTreeSet<String>) {
    // A part can contain itself.
    if deep > 12 {
        return;
    }
    match f.shape() {
        Type::Object(m) => {
            for (k, f) in m.iter().filter(|(_, f)| is_there(f.since)) {
                let at = format!("{at}.{k}");
                out.insert(at.clone());
                can(f, &at, deep + 1, out);
            }
        }
        Type::List(i) | Type::Map(i) => can(i, at, deep + 1, out),
        Type::Either(l) => l.iter().for_each(|f| can(f, at, deep + 1, out)),
        Type::Enum(l) => out.extend(l.iter().map(|w| format!("{at}={w}"))),
        _ => {}
    }
}

/// What this spec says, with the path of each word for people: `Postgres.backup.to` stands at `spec.backup.to`.
pub fn of(d: &Definition, spec: &Value) -> Vec<(String, String)> {
    let mut out = vec![(d.kind().to_owned(), "kind".to_owned())];
    says(&d.spec, spec, d.kind(), "spec", &mut out);
    out
}
fn says(f: &Field, v: &Value, at: &str, path: &str, out: &mut Vec<(String, String)>) {
    match (f.shape(), v) {
        (Type::Object(m), Value::Map(v)) => {
            for (k, v) in v.iter().filter(|(_, v)| **v != Value::Null) {
                let (at, path) = (format!("{at}.{k}"), format!("{path}.{k}"));
                let f = m.get(k);
                // One of a later build is refused in files. Old objects can have it, and nobody reads it. A field that
                // the definition does not have at all is a word that nobody knows.
                if f.is_none_or(|f| is_there(f.since)) {
                    out.push((at.clone(), path.clone()));
                    f.into_iter().for_each(|f| says(f, v, &at, &path, out));
                }
            }
        }
        (Type::List(i), Value::List(l)) => {
            l.iter().enumerate().for_each(|(n, v)| says(i, v, at, &format!("{path}.{n}"), out));
        }
        (Type::Map(i), Value::Map(m)) => {
            m.iter().for_each(|(k, v)| says(i, v, at, &format!("{path}.{k}"), out));
        }
        (Type::Either(l), v) => {
            let bad: Vec<usize> = l.iter().map(|f| f.problems(v, "").len()).collect();
            let fits = l.iter().zip(&bad).filter(|x| *x.1 == 0).map(|x| x.0);
            fits.for_each(|f| says(f, v, at, path, out));
            // None fits, so there is a word in it that nobody knows. The nearest one says which.
            if !bad.contains(&0) {
                let near = l.iter().zip(&bad).filter(|(f, _)| {
                    matches!(
                        (f.shape(), v),
                        (Type::Object(_) | Type::Map(_), Value::Map(_)) | (Type::List(_), Value::List(_))
                    )
                });
                near.min_by_key(|x| x.1).into_iter().for_each(|(f, _)| says(f, v, at, path, out));
            }
        }
        (Type::Enum(_), Value::Text(w)) => out.push((format!("{at}={w}"), path.to_owned())),
        // Described in full by a part, such as `Pod`. Its words stand under the name of the part.
        (Type::Any, v) => {
            let Some((name, many)) = &f.like else { return };
            let Some(d) = crate::parts().get(name) else { return };
            match v {
                Value::List(l) if *many => {
                    l.iter()
                        .enumerate()
                        .for_each(|(n, v)| says(&d.spec, v, name, &format!("{path}.{n}"), out));
                }
                v => says(&d.spec, v, name, path, out),
            }
        }
        _ => {}
    }
}

/// What published programs know, for `words::Known` of the protocol, with this place in front of each word.
pub const KNOWN: &str = include_str!("known.txt");
pub const PLACE: &str = "spec";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "writes a file for later versions, see compat/README.md in the core repository"]
    fn write_words() {
        let to = std::path::PathBuf::from(std::env::var_os("SAMPLES").expect("SAMPLES=<folder>"));
        std::fs::create_dir_all(&to).unwrap();
        let lines: String = all().into_iter().map(|w| format!("{PLACE} {w}\n")).collect();
        std::fs::write(to.join("spec.txt"), lines).unwrap();
    }
    #[test]
    fn a_spec_says_no_word_that_is_not_in_the_list() {
        let text = "class: production\nbackup: {to: {endpoint: a, bucket: b, login: Secret/l, reader: Secret/r}}\n\
                    access: [{to: Postgres/y, role: restore}]\n";
        let spec = kermanich_file::parse("a", text.as_bytes()).unwrap().remove(0).value;
        let d = crate::get("Postgres").unwrap();
        let said = of(d, &d.check(&spec).unwrap());
        let at = |w: &str| said.iter().find(|(x, _)| x == w).map(|x| x.1.as_str());
        assert_eq!(at("Postgres.access.role=restore"), Some("spec.access.0.role"));
        assert_eq!(at("Postgres.backup.to.bucket"), Some("spec.backup.to.bucket"));
        assert_eq!(at("Postgres.class=production"), Some("spec.class"));
        // What stands in a part is seen as well.
        let text = "pod:\n  containers: {main: {image: a, checks: {ready: {http: /x}}}}\n  processors: [amd64]\n\
                    uses: [{ref: Service/x}]\n";
        let spec = kermanich_file::parse("a", text.as_bytes()).unwrap().remove(0).value;
        let pod = of(crate::get("StatefulService").unwrap(), &spec);
        let at = |w: &str| pod.iter().find(|(x, _)| x == w).map(|x| x.1.as_str());
        assert_eq!(at("Pod.processors"), Some("spec.pod.processors"), "{pod:?}");
        assert_eq!(at("Pod.processors=amd64"), Some("spec.pod.processors.0"));
        assert_eq!(at("Check.http"), Some("spec.pod.containers.main.checks.ready.http"));
        assert_eq!(at("Uses.ref"), Some("spec.uses.0.ref"));
        let all = all();
        assert!(pod.iter().all(|(w, _)| all.contains(w)), "{pod:?}");
        assert!(said.iter().all(|(w, _)| all.contains(w)), "{said:?}");
        assert!(all.contains("Postgres!rotate") && !all.contains("Postgres.pooling"));
        assert!(all.iter().any(|w| w.starts_with("Pod.containers.")), "the parts too");
    }
    /// One value for each place below this field where a map with fixed names stands, with an invented name there.
    fn invented(f: &Field, at: &str, deep: usize, free: &mut BTreeSet<String>) -> Vec<Value> {
        if deep > 9 {
            return vec![];
        }
        let in_list = |all: Vec<Value>| all.into_iter().map(|v| Value::List(vec![v])).collect();
        match f.shape() {
            Type::Object(m) => {
                let mut out = vec![Value::map([("invented", Value::Int(1))])];
                for (k, f) in m.iter().filter(|(_, f)| is_there(f.since)) {
                    let below = invented(f, &format!("{at}.{k}"), deep + 1, free);
                    out.extend(below.into_iter().map(|v| Value::map([(k.as_str(), v)])));
                }
                out
            }
            Type::List(i) => in_list(invented(i, at, deep + 1, free)),
            Type::Map(i) => {
                invented(i, at, deep + 1, free).into_iter().map(|v| Value::map([("x", v)])).collect()
            }
            Type::Either(l) => l.iter().flat_map(|f| invented(f, at, deep + 1, free)).collect(),
            Type::Any => match &f.like {
                None => {
                    free.insert(at.to_owned());
                    vec![]
                }
                Some((name, many)) => {
                    let all = invented(&crate::parts()[name].spec, name, deep + 1, free);
                    if *many { in_list(all) } else { all }
                }
            },
            _ => vec![],
        }
    }
    /// The guard looks at every depth and has no list of places: whatever a program from before would not know is seen.
    #[test]
    fn an_invented_field_is_seen_wherever_it_stands() {
        let (all, mut free, mut places) = (all(), BTreeSet::new(), 0);
        for (kind, d) in crate::all().iter().chain(crate::parts()) {
            for v in invented(&d.spec, kind, 0, &mut free) {
                places += 1;
                assert!(of(d, &v).iter().any(|(w, _)| !all.contains(w)), "{kind}: nobody sees it in {v:?}");
            }
        }
        assert!(places > 150, "{places}");
        // Data of people, or a name that nobody reads. Every other field without a type needs `like` with the part that
        // describes it, or a new word in it would be written while programs from before can come back.
        let ours = [
            "Config.files.data",
            "Config.values",
            "Namespace.kind",
            "Package.name",
            "Pod.containers.files.data",
        ];
        assert_eq!(free.iter().map(String::as_str).collect::<Vec<_>>(), ours);
    }
}
