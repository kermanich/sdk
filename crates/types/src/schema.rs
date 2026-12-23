//! JSON Schemas for editors, made from the definitions. Draft 7, because the language server for YAML
//! (VS Code, JetBrains, Neovim) reads that one best.
//!
//! A schema may be more lenient than the reader, where a rule needs two objects or two fields. It is never
//! stricter: a red line under a correct file would teach people to ignore red lines. `tests/schema.rs` holds
//! both together.
use crate::{all, explain::is_hidden, get, packages, parts};
use kermanich_model::{
    Definition, Field, OnChange, Type,
    definition::{BUILD, Form},
};
use serde_json::{Map, Value as Json, json};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

const DRAFT: &str = "http://json-schema.org/draft-07/schema#";

/// Which files a schema is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For {
    /// Objects that are written in full.
    Whole,
    /// Objects of a package. A target may add what is missing.
    Package,
    /// Objects of a target. They may change those of a package, so nothing has to be there.
    Target,
}

/// The schema of a file with objects, of our kinds and of these kinds of a cloud.
pub fn objects(place: For, more: &[&str]) -> Json {
    let mut kinds: Vec<&Definition> = all().values().filter(|d| !is_hidden(d)).collect();
    kinds.extend(more.iter().filter_map(|k| get(k)).filter(|d| !all().contains_key(d.kind())));
    let mut m = Maker { parameters: place == For::Package, ..Maker::default() };
    let part = place != For::Whole;
    let mut branches = vec![];
    for d in &kinds {
        let mut spec = m.named(d.kind(), &d.spec, part);
        if let Some(s) = spec.as_object_mut() {
            s.insert("description".into(), d.about.as_str().into());
        }
        let mut then = json!({"properties": {"name": {"maxLength": d.name_max}, "spec": spec}});
        if !part && needs_something(&d.spec) {
            then["required"] = json!(["spec"]);
        }
        branches.push(json!({
            "if": {"properties": {"kind": {"const": d.kind()}}, "required": ["kind"]}, "then": then,
        }));
    }
    let names: Vec<&str> = kinds.iter().map(|d| d.kind()).collect();
    let abouts: Vec<&str> = kinds.iter().map(|d| d.about.as_str()).collect();
    let mut properties = json!({
        "kind": {
            "description": "What this is. `kermanich explain` lists all kinds.",
            // A kind of a cloud that is not described here is no mistake.
            "anyOf": [{"enum": names, "enumDescriptions": abouts}, {"type": "string", "pattern": "::"}],
        },
        "name": {
            "type": "string", "pattern": Form::Name.pattern(),
            "description": "Small letters, digits and dashes. Unique for its kind in the namespace.",
        },
        "spec": {"type": ["object", "null"]},
        "adopt": {
            "type": "string", "minLength": 1, "maxLength": 2048,
            "description": "Only in a cloud: the name of an object that exists there. It is taken over, never created.",
        },
    });
    if place == For::Target {
        properties["remove"] = json!({
            "const": true, "description": "Leave out this object of a package, in this target.",
        });
    }
    let title = match place {
        For::Whole => "Objects of kermanich",
        For::Package => "Objects of a kermanich package",
        For::Target => "Objects of a kermanich target",
    };
    json!({
        "$schema": DRAFT, "title": title, "type": "object", "required": ["kind", "name"],
        "properties": properties, "additionalProperties": false, "allOf": branches, "definitions": m.done,
    })
}
/// The schema of every YAML file below `targets`, or below `packages`. One for all of them, because editors do not
/// agree on how a pattern leaves out a single file.
pub fn folder(place: For, more: &[&str]) -> Json {
    let mut s = objects(place, more);
    let mut out = json!({"$schema": DRAFT, "title": s["title"], "definitions": s["definitions"].take()});
    for k in ["$schema", "title", "definitions"] {
        s.as_object_mut().map(|o| o.remove(k));
    }
    let part = |name: &str| {
        let mut f = file(name).unwrap_or_default();
        f.as_object_mut().map(|o| o.remove("$schema"));
        f
    };
    let own = if place == For::Target {
        let any = ["target", "installation", "namespace"].map(|k| json!({"required": [k]}));
        let space = json!({"properties": {"kind": {"const": "Namespace"}}, "required": ["kind"]});
        s = json!({"if": space, "then": part("Namespace"), "else": s});
        (json!({"anyOf": any}), part("Target"))
    } else {
        let only =
            json!({"anyOf": [{"required": ["name"], "maxProperties": 1}, {"required": ["parameters"]}]});
        (only, part("Package"))
    };
    (out["if"], out["then"], out["else"]) = (own.0, own.1, s);
    out
}
/// The schema of one kind alone, in full.
pub fn one(kind: &str) -> Option<Json> {
    let d = get(kind)?;
    let mut m = Maker::default();
    let spec = m.named(d.kind(), &d.spec, false);
    let required =
        if needs_something(&d.spec) { json!(["kind", "name", "spec"]) } else { json!(["kind", "name"]) };
    Some(json!({
        "$schema": DRAFT, "title": d.kind(), "description": d.about, "type": "object", "required": required,
        "properties": {
            "kind": {"const": d.kind()},
            "name": {"type": "string", "pattern": Form::Name.pattern(), "maxLength": d.name_max},
            "spec": spec,
            "adopt": {"type": "string", "minLength": 1, "maxLength": 2048},
        },
        "additionalProperties": false, "definitions": m.done,
    }))
}
/// `Target`, `Namespace` or `Package`: files that hold no objects.
pub fn file(name: &str) -> Option<Json> {
    let d = parts().get(name).filter(|d| d.name.starts_with("file/"))?;
    let mut s = Maker::default().field(&d.spec, false);
    s["$schema"] = DRAFT.into();
    s["title"] = d.about.split(". ").next().unwrap_or_default().into();
    s["type"] = "object".into();
    Some(s)
}
/// Kinds of clouds that this program can describe.
pub fn has_cloud_kinds() -> bool {
    !packages().is_empty()
}

fn needs_something(f: &Field) -> bool {
    let Type::Object(m) = f.shape() else { return false };
    m.values().any(must)
}
fn must(f: &Field) -> bool {
    f.required && f.default.is_none() && f.since <= BUILD
}

/// Whether a parameter can take the place of it: no maps, and nothing that takes any text already.
fn is_one_value(t: &Type) -> bool {
    !matches!(t, Type::Any | Type::Shared(_) | Type::Map(_) | Type::Object(_) | Type::Either(_))
}

#[derive(Default)]
struct Maker {
    done: BTreeMap<String, Json>,
    /// Descriptions that a cloud uses in several places, by address.
    shared: HashMap<(usize, bool), String>,
    /// Inside of a part, where `null` is no empty map.
    inside: bool,
    /// In a package, where `{name}` of a parameter can stand for any value.
    parameters: bool,
}
impl Maker {
    /// A place of its own for a description, and the way there.
    fn named(&mut self, name: &str, f: &Field, part: bool) -> Json {
        let key = if part { format!("{name}-part") } else { name.to_owned() };
        if !self.done.contains_key(&key) {
            // First, because it may contain itself.
            self.done.insert(key.clone(), Json::Null);
            let s = self.field(f, part);
            self.done.insert(key.clone(), s);
        }
        json!({"allOf": [{"$ref": format!("#/definitions/{key}")}]})
    }
    /// `part`: maps merge with those of a package, so fields can be missing, and `null` takes one away.
    fn field(&mut self, f: &Field, part: bool) -> Json {
        let mut s = self.shape(f, part);
        if self.parameters && f.like.is_none() && is_one_value(f.shape()) {
            // Whether the package has a parameter of this name, only the reader of the files knows.
            s = json!({"anyOf": [s, {"type": "string", "pattern": "\\{[a-z][A-Za-z0-9]*\\}"}]});
        }
        if f.links {
            s = json!({"anyOf": [s, {
                "type": "object", "required": ["from"], "additionalProperties": false,
                "description": "A value of another object.",
                "properties": {
                    "from": {"type": "string", "pattern": Form::Label.pattern(), "description": "Such as AWS::EC2::VPC/main."},
                    "field": {"type": "string", "description": "Default: its identifier."},
                    "suffix": {"type": "string", "description": "Text behind the value."},
                },
            }]});
        }
        if let Some(m) = s.as_object_mut() {
            let mut about = f.about.clone();
            let more = match (f.grow_only, f.on_change) {
                (true, _) => "It can only grow.",
                (_, Some(OnChange::Refused)) => "It cannot be changed later.",
                _ => "",
            };
            if !more.is_empty() && !about.contains("only grow") {
                about = if about.is_empty() { more.into() } else { format!("{about} {more}") };
            }
            if !about.is_empty() {
                m.insert("description".into(), about.into());
            }
            if let Some(d) = f.default.as_ref().and_then(|d| d.to_json().ok()) {
                m.insert("default".into(), d);
            }
        }
        s
    }
    fn shape(&mut self, f: &Field, part: bool) -> Json {
        if let Some((name, list)) = &f.like
            && let Some(d) = parts().get(name)
        {
            let name = format!("the-{name}");
            let before = std::mem::replace(&mut self.inside, true);
            let s = match list {
                true => json!({"type": "array", "items": self.named(&name, &d.spec, false)}),
                false => self.named(&name, &d.spec, part),
            };
            self.inside = before;
            return s;
        }
        if let Type::Shared(p) = &f.ty
            && let Some(inner) = p.0.get()
        {
            let n = self.shared.len();
            let key = (Arc::as_ptr(&p.0) as usize, part);
            let name = self.shared.entry(key).or_insert_with(|| format!("shared-{n}")).clone();
            return self.named(&name, inner, part);
        }
        match f.shape() {
            Type::Any | Type::Shared(_) => json!({}),
            Type::Number => json!({"type": "number"}),
            Type::Bool => json!({"type": "boolean"}),
            Type::Int { min, max } => {
                let mut s = json!({"type": "integer"});
                for (k, v, open) in [("minimum", *min, i64::MIN), ("maximum", *max, i64::MAX)] {
                    if v != open {
                        s[k] = v.into();
                    }
                }
                s
            }
            Type::Text { max } => {
                let mut s = json!({"type": "string", "maxLength": max});
                if let Some(f) = f.form {
                    s["pattern"] = f.pattern().into();
                    if let Some(n) = f.never() {
                        s["not"] = json!({"pattern": n});
                    }
                    s["patternErrorMessage"] = format!("needs {}", f.needs()).into();
                }
                s
            }
            Type::Enum(v) => json!({"enum": v}),
            Type::Size => amount("^[0-9]+(Ki|Mi|Gi|Ti|k|M|G|T)?$", "a size such as 512Mi", true),
            Type::Cpu => amount("^[0-9]+m?$", "CPUs such as 2 or 500m", true),
            Type::Count => amount("^0*(100|[0-9]{1,2})%$", "a number or a share such as 25%", true),
            Type::Duration => amount("^([0-9]+(ms|s|m|h|d))+$", "a time such as 30s", false),
            Type::Ref(kinds) if kinds.is_empty() => {
                json!({"type": "string", "pattern": "/.", "patternErrorMessage": "needs a reference such as Postgres/orders"})
            }
            Type::Ref(kinds) => json!({
                "type": "string", "pattern": format!("^({})/.+$", kinds.join("|")),
                "patternErrorMessage": format!("needs a reference to {}", kinds.join(" or ")),
            }),
            // A list is replaced as a whole, so everything in it is written in full.
            Type::List(i) => json!({"type": "array", "items": self.field(i, false)}),
            Type::Map(i) => {
                let inner = self.field(i, part);
                let inner = if part { or_null(inner) } else { inner };
                json!({"type": "object", "additionalProperties": inner})
            }
            Type::Either(all) => {
                json!({"anyOf": all.iter().map(|f| self.field(f, part)).collect::<Vec<_>>()})
            }
            Type::Object(m) => {
                let mut fields: Vec<_> = m.iter().collect();
                fields.sort_by_key(|(_, f)| f.order);
                let mut properties = Map::new();
                for (k, f) in &fields {
                    let s = match f.since > BUILD {
                        true => json!({
                            "not": {}, "doNotSuggest": true, "errorMessage": "is not supported yet",
                            "description": format!("Not supported yet. It comes with build {}.", f.since),
                        }),
                        false if part => or_null(self.field(f, part)),
                        false => self.field(f, part),
                    };
                    properties.insert((*k).clone(), s);
                }
                let mut s = json!({
                    "type": if self.inside { json!("object") } else { json!(["object", "null"]) },
                    "properties": properties, "additionalProperties": false,
                });
                let required: Vec<&String> = fields.iter().filter(|(_, f)| must(f)).map(|f| f.0).collect();
                if !part && !required.is_empty() {
                    s["required"] = json!(required);
                    // `null` stands for an empty map, and that lacks them.
                    s["type"] = "object".into();
                }
                if !part && f.one {
                    s["type"] = "object".into();
                    (s["minProperties"], s["maxProperties"]) = (1.into(), 1.into());
                }
                s
            }
        }
    }
}
fn or_null(s: Json) -> Json {
    let mut outer = json!({"anyOf": [s, {"type": "null"}]});
    // Editors show the description of the field, not that of a branch.
    for k in ["description", "default"] {
        if let Some(d) = outer["anyOf"][0].as_object_mut().and_then(|o| o.remove(k)) {
            outer[k] = d;
        }
    }
    outer
}
fn amount(pattern: &str, needs: &str, number: bool) -> Json {
    let text = json!({"type": "string", "pattern": pattern, "patternErrorMessage": format!("needs {needs}")});
    if number { json!({"anyOf": [text, {"type": "integer", "minimum": 0}]}) } else { text }
}
