//! The base definitions, as data, typed views of the specs that several programs read, and packages
//! with the types of a cloud, loaded at run time.
pub mod explain;
pub mod package;
pub mod pod;
pub mod policy;
pub mod schema;
pub mod words;
pub mod workflow;

use kermanich_file::parse;
use kermanich_model::{Definition, Value, definition::Problem};
use package::{BadPackage, Package};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::{Arc, LazyLock, RwLock},
};

const FILES: [(&str, &str); 23] = [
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
    ("authority.yaml", include_str!("../definitions/authority.yaml")),
    ("zone.yaml", include_str!("../definitions/zone.yaml")),
    ("bucket.yaml", include_str!("../definitions/bucket.yaml")),
    ("telemetry.yaml", include_str!("../definitions/telemetry.yaml")),
    ("alert.yaml", include_str!("../definitions/alert.yaml")),
    ("upkeep.yaml", include_str!("../definitions/upkeep.yaml")),
    ("test-pool.yaml", include_str!("../definitions/test-pool.yaml")),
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

static PARTS: LazyLock<BTreeMap<String, Definition>> = LazyLock::new(|| {
    let text = include_str!("../definitions/parts.yaml");
    let docs = parse("parts.yaml", text.as_bytes()).unwrap_or_else(|e| panic!("{e}"));
    let one = |doc: kermanich_file::Doc| {
        let d = Definition::from_value(&doc.value, &|p| doc.line_of_text(p));
        let d = d.unwrap_or_else(|e| panic!("parts.yaml: {e}"));
        (d.kind().to_owned(), d)
    };
    docs.into_iter().map(one).collect()
});
/// What stands in the fields of type `any`: `Pod`, `Check`, `Uses` (one entry of the list) and `Step`. They are
/// no kinds. For people and editors, and not for checks: those are in `pod` and `workflow`.
pub fn parts() -> &'static BTreeMap<String, Definition> {
    &PARTS
}

/// Fields that are accepted and do nothing yet. A new one is refused with `since` in its place: these have a
/// default, so they stand in objects that are stored already.
pub const NO_EFFECT: &[(&str, &str)] = &[("Secret", "keepVersions")];
/// Those that somebody has set to anything but the default. A warning, never a mistake.
pub fn without_effect(kind: &str, spec: &Value) -> Vec<Problem> {
    let Some(d) = ALL.get(kind) else { return vec![] };
    let mine = NO_EFFECT.iter().filter(|(k, _)| *k == kind);
    let set = mine.filter(|(_, f)| {
        spec.get(f).is_some_and(|x| d.spec.at(f).and_then(|f| f.default.as_ref()) != Some(x))
    });
    set.map(|(_, f)| Problem { path: format!("spec.{f}"), what: "has no effect yet".into() }).collect()
}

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

/// The packages of this machine: those that its `types.yaml` names, or the one that came with the programs. It
/// lies beside them, and whoever can write there can replace the programs too.
pub fn install_here(etc: &Path, programs: &Path) -> Result<Vec<Arc<Package>>, String> {
    let list = etc.join("types.yaml");
    if list.exists() {
        return install_from(&list);
    }
    let file = programs.join(AWS);
    let at = |e: &dyn std::fmt::Display| format!("{}: {e}", file.display());
    match std::fs::read(&file) {
        Ok(b) => Ok(vec![Package::open(b).and_then(install).map_err(|e| at(&e))?]),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(at(&e)),
    }
}
/// The types of AWS, in the folder of the programs.
pub const AWS: &str = "aws.types";

#[cfg(test)]
mod tests {
    use super::*;
    use kermanich_model::Type;

    #[test]
    fn all_definitions_load() {
        assert_eq!(all().len(), 27);
        let s = get("Service").unwrap();
        assert_eq!(s.name, "core/Service");
        let Type::Object(f) = &s.spec.ty else { panic!() };
        assert!(f["copies"].order < f["pod"].order);
        assert!(!get("Volume").unwrap().operations["destroy"].loss.eq(&kermanich_model::Loss::Nothing));
    }
    /// The descriptions name exactly the fields that the checks take. Serde lists those when it meets another one.
    #[test]
    fn parts_name_the_fields_that_exist() {
        let spec = |s: &str| {
            let s = s.replace("IMG", &format!("a@sha256:{}", "a".repeat(64)));
            kermanich_file::parse("t", s.as_bytes()).unwrap().remove(0).value
        };
        let expected = |e: String| -> std::collections::BTreeSet<String> {
            let (_, l) = e.split_once("unknown field `zz`").unwrap_or_else(|| panic!("{e}"));
            l.split('`').skip(1).step_by(2).map(str::to_owned).collect()
        };
        let pod = |s: &str| {
            let v = spec(s);
            let e = v.get("pod").unwrap().parse::<pod::Pod>().err();
            let e = e.or_else(|| v.get("uses").unwrap().parse::<Vec<pod::Use>>().err());
            expected(e.unwrap().to_string())
        };
        let step = |s: &str| {
            let v = spec(&format!("steps: [{{id: a, deadline: 1m, {s}}}]"));
            expected(workflow::typed(v.get("steps.0").unwrap()).unwrap())
        };
        let c = |s: &str| pod(&format!("pod: {{containers: {{main: {{image: IMG, {s}}}}}}}"));
        for (part, at, found) in [
            ("Pod", "", pod("pod: {zz: 1}")),
            ("Pod", "identity", pod("pod: {containers: {}, identity: {zz: 1}}")),
            ("Pod", "identity.tokens", pod("pod: {containers: {}, identity: {tokens: [{zz: 1}]}}")),
            ("Pod", "containers", c("zz: 1")),
            ("Pod", "containers.files", c("files: {/a: {zz: 1}}")),
            ("Pod", "containers.scratch", c("scratch: {/a: {zz: 1}}")),
            ("Pod", "containers.resources", c("resources: {zz: 1}")),
            ("Pod", "containers.checks", c("checks: {zz: 1}")),
            ("Pod", "containers.stop", c("stop: {zz: 1}")),
            ("Pod", "containers.relax", c("relax: [{zz: 1}]")),
            ("Check", "", c("checks: {ready: {zz: 1}}")),
            ("Uses", "", pod("pod: {containers: {main: {image: IMG}}}\nuses: [{zz: 1}]")),
            ("Step", "", step("zz: 1")),
            ("Step", "forEach", step("forEach: {zz: 1}")),
            ("Step", "raisePin", step("raisePin: {zz: 1}")),
            ("Step", "operation", step("operation: {zz: 1}")),
            ("Step", "check", step("check: {zz: 1}")),
            ("Step", "run", step("run: {zz: 1}")),
            ("Step", "call", step("call: {zz: 1}")),
        ] {
            let mut f = &parts()[part].spec;
            for p in at.split('.').filter(|p| !p.is_empty()) {
                while let Type::List(i) | Type::Map(i) = f.shape() {
                    f = i;
                }
                let Type::Object(m) = f.shape() else { panic!("{part}.{at}") };
                f = &m[p];
            }
            while let Type::List(i) | Type::Map(i) = f.shape() {
                f = i;
            }
            let Type::Object(m) = f.shape() else { panic!("{part}.{at}") };
            assert_eq!(m.keys().cloned().collect::<std::collections::BTreeSet<_>>(), found, "{part}.{at}");
        }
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
