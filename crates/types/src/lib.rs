//! The base definitions, as data, typed views of the specs that several programs read, and packages
//! with the types of a cloud, loaded at run time.
pub mod package;
pub mod pod;
pub mod workflow;

use kermanich_file::parse;
use kermanich_model::Definition;
use package::{BadPackage, Package};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::{Arc, LazyLock, RwLock},
};

const FILES: [(&str, &str); 20] = [
    ("service.yaml", include_str!("../definitions/service.yaml")),
    ("job.yaml", include_str!("../definitions/job.yaml")),
    ("config.yaml", include_str!("../definitions/config.yaml")),
    ("secret.yaml", include_str!("../definitions/secret.yaml")),
    ("volume.yaml", include_str!("../definitions/volume.yaml")),
    ("route.yaml", include_str!("../definitions/route.yaml")),
    ("entry.yaml", include_str!("../definitions/entry.yaml")),
    ("postgres.yaml", include_str!("../definitions/postgres.yaml")),
    ("workflow.yaml", include_str!("../definitions/workflow.yaml")),
    ("stateful-service.yaml", include_str!("../definitions/stateful-service.yaml")),
    ("node-service.yaml", include_str!("../definitions/node-service.yaml")),
    ("network-policy.yaml", include_str!("../definitions/network-policy.yaml")),
    ("identity.yaml", include_str!("../definitions/identity.yaml")),
    ("domain.yaml", include_str!("../definitions/domain.yaml")),
    ("bucket.yaml", include_str!("../definitions/bucket.yaml")),
    ("telemetry.yaml", include_str!("../definitions/telemetry.yaml")),
    ("alert.yaml", include_str!("../definitions/alert.yaml")),
    ("upkeep.yaml", include_str!("../definitions/upkeep.yaml")),
    ("sim.yaml", include_str!("../definitions/sim.yaml")),
    ("node-group.yaml", include_str!("../definitions/node-group.yaml")),
];

static ALL: LazyLock<BTreeMap<String, Definition>> = LazyLock::new(|| {
    let mut out = BTreeMap::new();
    for (file, text) in FILES {
        for doc in parse(file, text.as_bytes()).unwrap_or_else(|e| panic!("{e}")) {
            let d = Definition::from_value(&doc.value, &|p| doc.line_of_text(p))
                .unwrap_or_else(|e| panic!("{file}: {e}"));
            assert!(out.insert(d.kind().to_owned(), d).is_none(), "{file}: a kind is defined twice");
        }
    }
    out
});

/// The base definitions of this build, by kind. Types from packages are found with `get`.
pub fn all() -> &'static BTreeMap<String, Definition> {
    &ALL
}
/// A definition by kind, from this build or from a package.
pub fn get(kind: &str) -> Option<&'static Definition> {
    if let Some(d) = ALL.get(kind) {
        return Some(d);
    }
    if let Some(d) = LOADED.read().unwrap().seen.get(kind) {
        return Some(d);
    }
    let mut l = LOADED.write().unwrap();
    // Kept for ever, as the base definitions are. There are at most as many as the package has.
    let found = l.packages.iter().find_map(|p| match p.get(kind) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("types: {e}");
            None
        }
    });
    let d: &'static Definition = Box::leak(Box::new(found?));
    l.seen.insert(kind.into(), d);
    Some(d)
}

#[derive(Default)]
struct Loaded {
    packages: Vec<Arc<Package>>,
    /// Definitions that were needed once.
    seen: HashMap<String, &'static Definition>,
}
static LOADED: LazyLock<RwLock<Loaded>> = LazyLock::new(RwLock::default);

/// Packages of this program, in the order in which they were installed.
pub fn packages() -> Vec<Arc<Package>> {
    LOADED.read().unwrap().packages.clone()
}
pub fn package(publisher: &str) -> Option<Arc<Package>> {
    packages().into_iter().find(|p| p.head.publisher == publisher)
}
/// Adds a package for the rest of the program. The same one twice is fine, another one of the same
/// publisher is not: definitions that were handed out would differ from new ones.
pub fn install(p: Package) -> Result<Arc<Package>, BadPackage> {
    let mut l = LOADED.write().unwrap();
    if let Some(old) = l.packages.iter().find(|o| o.head.publisher == p.head.publisher) {
        if old.hash == p.hash {
            return Ok(old.clone());
        }
        return Err(BadPackage(format!("another package of {} is loaded", p.head.publisher)));
    }
    if let Some(k) = p.kinds().find(|k| ALL.contains_key(*k)) {
        return Err(BadPackage(format!("it describes {k}, which is ours")));
    }
    let p = Arc::new(p);
    l.packages.push(p.clone());
    Ok(p)
}
/// Reads the packages that an installation names in `types.yaml`:
/// `packages: [{file: aws.types, hash: <SHA-256>}]`. No file means no packages. A package with
/// another hash is refused, because its rules decide what may be deleted.
pub fn install_from(list: &Path) -> Result<Vec<Arc<Package>>, String> {
    let name = list.display();
    let text = match std::fs::read(list) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("cannot read {name}: {e}")),
    };
    let docs = parse(&name.to_string(), &text).map_err(|e| e.to_string())?;
    let all = docs.first().and_then(|d| d.value.get("packages")?.as_list().map(<[_]>::to_vec));
    let mut out = Vec::new();
    for p in all.ok_or_else(|| format!("{name} has no list `packages`"))? {
        let text = |k: &str| p.get(k).and_then(|v| v.as_text()).unwrap_or_default().to_owned();
        let file = list.parent().unwrap_or(Path::new("")).join(text("file"));
        let bytes = std::fs::read(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let p = Package::open(bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        if p.hash != text("hash") {
            let (is, want) = (&p.hash, text("hash"));
            return Err(format!("{} has the hash {is}, but {name} wants {want}", file.display()));
        }
        out.push(install(p).map_err(|e| e.to_string())?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kermanich_model::Type;

    #[test]
    fn all_definitions_load() {
        assert_eq!(all().len(), 24);
        let s = get("Service").unwrap();
        assert_eq!(s.name, "core/Service");
        let Type::Object(f) = &s.spec.ty else { panic!() };
        assert!(f["copies"].order < f["pod"].order);
        assert!(!get("Volume").unwrap().operations["destroy"].loss.eq(&kermanich_model::Loss::Nothing));
    }
    /// An engine of another release compares the parts that it made with what is stored. A default that it
    /// does not know would look like a change that never ends (found by core/e2e/build1).
    #[test]
    fn new_fields_are_not_written_by_themselves() {
        for (kind, fields) in
            [("Service", ["spread", "requires"]), ("StatefulService", ["spread", "requires"])]
        {
            let f = kermanich_file::parse("a", b"pod: {containers: {main: {image: a}}}\n").unwrap();
            let full = get(kind).unwrap().check(&f[0].value).unwrap();
            assert!(fields.iter().all(|f| full.get(f).is_none()), "{kind}: {full:?}");
        }
    }
}
