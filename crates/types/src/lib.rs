//! The base definitions, as data, and typed views of the specs that several programs read.
pub mod pod;

use kermanich_file::parse;
use kermanich_model::Definition;
use std::{collections::BTreeMap, sync::LazyLock};

const FILES: [(&str, &str); 9] = [
    ("service.yaml", include_str!("../definitions/service.yaml")),
    ("job.yaml", include_str!("../definitions/job.yaml")),
    ("config.yaml", include_str!("../definitions/config.yaml")),
    ("secret.yaml", include_str!("../definitions/secret.yaml")),
    ("volume.yaml", include_str!("../definitions/volume.yaml")),
    ("route.yaml", include_str!("../definitions/route.yaml")),
    ("entry.yaml", include_str!("../definitions/entry.yaml")),
    ("postgres.yaml", include_str!("../definitions/postgres.yaml")),
    ("sim.yaml", include_str!("../definitions/sim.yaml")),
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

/// Every definition of this build, by kind.
pub fn all() -> &'static BTreeMap<String, Definition> {
    &ALL
}
pub fn get(kind: &str) -> Option<&'static Definition> {
    ALL.get(kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kermanich_model::Type;

    #[test]
    fn all_definitions_load() {
        assert_eq!(all().len(), 11);
        let s = get("Service").unwrap();
        assert_eq!(s.name, "core/Service");
        let Type::Object(f) = &s.spec.ty else { panic!() };
        assert!(f["copies"].order < f["pod"].order);
        assert!(!get("Volume").unwrap().operations["destroy"].loss.eq(&kermanich_model::Loss::Nothing));
    }
}
