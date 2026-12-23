//! Typed view of the steps of a `Workflow`: checked, with `forEach` and `call` written out.
//!
//! `$name` stands for an input or for the result of an earlier step, as a whole value. There are no
//! other expressions.
use kermanich_model::{Problem, Value, units, value::Map};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_STEPS: usize = 200;
pub const MAX_DEPTH: usize = 4;

/// One step that is ready to run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    pub after: Vec<String>,
    pub deadline_ms: u64,
    pub go_on: bool,
    pub what: What,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum What {
    RaisePin {
        targets: Value,
        group: Value,
        to: Value,
    },
    Operation {
        on: Value,
        name: Value,
    },
    /// `health` is `group/<name>` of a target set, or an object.
    Check {
        targets: Value,
        health: Value,
        for_ms: Value,
        /// For a group: the commit that it must be at.
        at: Value,
    },
    Wait(Value),
    Ask(Value),
    Run {
        job: Value,
        parameters: BTreeMap<String, Value>,
    },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Written {
    id: String,
    #[serde(default)]
    after: Vec<String>,
    deadline: Option<String>,
    on_failure: Option<OnFailure>,
    for_each: Option<ForEach>,
    raise_pin: Option<RaisePin>,
    operation: Option<Operation>,
    check: Option<Check>,
    wait: Option<String>,
    ask: Option<String>,
    run: Option<Run>,
    call: Option<Call>,
}
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum OnFailure {
    Stop,
    GoOn,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ForEach {
    groups: Option<Vec<String>>,
    items: Option<Vec<String>>,
    #[serde(default = "one")]
    at_once: usize,
}
fn one() -> usize {
    1
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RaisePin {
    /// Default: the only target set of the namespace.
    targets: Option<String>,
    group: Option<String>,
    to: String,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Operation {
    on: String,
    name: String,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    health: Option<String>,
    targets: Option<String>,
    at: Option<String>,
    #[serde(rename = "for")]
    time: String,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    job: String,
    #[serde(default)]
    parameters: BTreeMap<String, Plain>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    workflow: String,
    #[serde(default)]
    inputs: BTreeMap<String, Plain>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
enum Plain {
    Bool(bool),
    Int(i64),
    Text(String),
}
impl Plain {
    fn text(&self) -> String {
        match self {
            Plain::Bool(b) => b.to_string(),
            Plain::Int(i) => i.to_string(),
            Plain::Text(t) => t.clone(),
        }
    }
}

/// What the reader takes although the description says otherwise, such as a number in the place of a name.
/// A warning: files from before have to go on working.
pub fn unread(spec: &Value) -> Vec<Problem> {
    let steps = spec.get("steps").and_then(Value::as_list).unwrap_or_default();
    let step = &crate::parts()["Step"].spec;
    steps.iter().enumerate().flat_map(|(i, s)| step.problems(s, &format!("spec.steps.{i}"))).collect()
}

/// Why the reader does not take a step, in its own words.
#[cfg(test)]
pub(crate) fn typed(step: &Value) -> Option<String> {
    step.parse::<Written>().err().map(|e| e.to_string())
}

/// Finds the spec of another workflow by its label.
pub type Find<'a> = &'a dyn Fn(&str) -> Option<Value>;

fn bad(path: &str, what: impl Into<String>) -> Vec<Problem> {
    vec![Problem { path: path.into(), what: what.into() }]
}

/// Values for all inputs, from what a start gave and the defaults.
pub fn inputs(spec: &Value, given: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>, String> {
    let none = Map::new();
    let wanted = spec.get("inputs").and_then(Value::as_map).unwrap_or(&none);
    if let Some(k) = given.keys().find(|k| !wanted.contains_key(*k)) {
        return Err(format!("there is no input `{k}`"));
    }
    let mut out = BTreeMap::new();
    for (k, w) in wanted {
        let default = w.get("default").and_then(Value::as_text).map(str::to_owned);
        let Some(v) = given.get(k).cloned().or(default) else {
            return Err(format!("the input `{k}` is missing"));
        };
        let kind = w.get("type").and_then(Value::as_text).unwrap_or("text");
        let ok = match kind {
            "commit" => v.len() == 40 && v.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "int" => v.parse::<i64>().is_ok(),
            "bool" => v == "true" || v == "false",
            "duration" => units::duration(&v).is_some(),
            _ => !v.is_empty(),
        };
        if !ok {
            return Err(format!("the input `{k}` is no {kind}"));
        }
        out.insert(k.clone(), v);
    }
    Ok(out)
}

/// Checks a definition on its own: with stand-ins for its inputs and for workflows that it calls.
pub fn check(spec: &Value) -> Vec<Problem> {
    let none = Map::new();
    let wanted = spec.get("inputs").and_then(Value::as_map).unwrap_or(&none);
    let mut out = vec![];
    for (k, w) in wanted {
        if !name(k) {
            out.extend(bad(&format!("spec.inputs.{k}"), "needs a name of letters, digits and `-`"));
        }
        if let Some(d) = w.get("default").and_then(Value::as_text) {
            let given = BTreeMap::from([(k.clone(), d.to_owned())]);
            let only = Value::map([("inputs", Value::map([(k.as_str(), w.clone())]))]);
            out.extend(
                inputs(&only, &given)
                    .err()
                    .map(|e| bad(&format!("spec.inputs.{k}.default"), e))
                    .into_iter()
                    .flatten(),
            );
        }
    }
    let stand_in = wanted.keys().map(|k| (k.clone(), format!("$input:{k}"))).collect();
    let mut steps = vec![];
    if let Err(e) = expand(spec, &stand_in, None, "", "", 0, &mut steps) {
        out.extend(e);
    }
    out
}

/// All steps of a run, in an order in which each comes after those it waits for.
pub fn plan(
    spec: &Value,
    inputs: &BTreeMap<String, String>,
    find: Find<'_>,
) -> Result<Vec<Step>, Vec<Problem>> {
    let mut out = vec![];
    expand(spec, inputs, Some(find), "", "", 0, &mut out)?;
    Ok(out)
}

fn name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 50 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Returns the IDs of the steps that nothing in here follows.
fn expand(
    spec: &Value,
    inputs: &BTreeMap<String, String>,
    find: Option<Find<'_>>,
    prefix: &str,
    first: &str,
    depth: usize,
    out: &mut Vec<Step>,
) -> Result<(), Vec<Problem>> {
    let list = spec.get("steps").and_then(Value::as_list).unwrap_or_default();
    if list.is_empty() {
        return Err(bad("spec.steps", "needs at least one step"));
    }
    // By the name that the author gave: the steps that it became.
    let mut known: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (i, v) in list.iter().enumerate() {
        let at = format!("spec.steps.{i}");
        let w: Written = v.parse().map_err(|e| {
            let mut found = vec![];
            crate::pod::mistakes("Step", v, &at, &e.to_string(), &mut found);
            found
        })?;
        if !name(&w.id) {
            return Err(bad(&at, "needs an `id` of letters, digits and `-`"));
        }
        if known.contains_key(&w.id) || inputs.contains_key(&w.id) {
            return Err(bad(&at, format!("`{}` is used twice", w.id)));
        }
        let Some(deadline) = w.deadline.as_deref() else {
            return Err(bad(&at, "needs a `deadline`: without one a step can hang for ever"));
        };
        let deadline_ms = units::duration(deadline)
            .filter(|d| *d > 0)
            .ok_or_else(|| bad(&format!("{at}.deadline"), "is no time such as 2h"))?;
        let mut after = vec![];
        for a in &w.after {
            let steps = known.get(a).ok_or_else(|| {
                bad(&format!("{at}.after"), format!("names `{a}`, which is no earlier step"))
            })?;
            after.extend(steps.iter().cloned());
        }
        if after.is_empty() && !first.is_empty() {
            after.extend(first.split('\n').map(str::to_owned));
        }
        let kinds = [
            w.raise_pin.is_some(),
            w.operation.is_some(),
            w.check.is_some(),
            w.wait.is_some(),
            w.ask.is_some(),
            w.run.is_some(),
            w.call.is_some(),
        ];
        if kinds.iter().filter(|k| **k).count() != 1 {
            return Err(bad(&at, "does exactly one of raisePin, operation, check, wait, ask, run, call"));
        }
        let items: Vec<Option<String>> = match &w.for_each {
            None => vec![None],
            Some(f) => {
                let l = match (&f.groups, &f.items) {
                    (Some(l), None) | (None, Some(l)) if !l.is_empty() => l,
                    _ => return Err(bad(&format!("{at}.forEach"), "needs either `groups` or `items`")),
                };
                if f.at_once == 0 || l.iter().collect::<BTreeSet<_>>().len() != l.len() {
                    return Err(bad(
                        &format!("{at}.forEach"),
                        "needs different entries and `atOnce` of at least 1",
                    ));
                }
                l.iter().cloned().map(Some).collect()
            }
        };
        let at_once = w.for_each.as_ref().map_or(1, |f| f.at_once);
        let mut mine: Vec<Vec<String>> = vec![];
        for (n, item) in items.iter().enumerate() {
            let id = match item {
                None => format!("{prefix}{}", w.id),
                Some(x) => format!("{prefix}{}[{x}]", w.id),
            };
            let mut after = after.clone();
            if n >= at_once {
                after.extend(mine[n - at_once].iter().cloned());
            }
            // `$x` of an input becomes its value now, and `$step` keeps pointing to the step.
            let say = |t: &str| -> Result<Value, Vec<Problem>> {
                let Some(x) = t.strip_prefix('$') else { return Ok(t.into()) };
                if let (Some(i), "item" | "group") = (item, x) {
                    return Ok(i.as_str().into());
                }
                if let Some(v) = inputs.get(x) {
                    return Ok(v.as_str().into());
                }
                match known.get(x).map(Vec::as_slice) {
                    Some([one]) => Ok(format!("$step:{one}").into()),
                    Some(_) => Err(bad(&at, format!("`${x}` stands for several steps"))),
                    None => Err(bad(&at, format!("`${x}` is neither an input nor an earlier step"))),
                }
            };
            let maybe = |t: &Option<String>| t.as_deref().map_or(Ok(Value::Null), say);
            let time = |t: &str, p: &str| -> Result<Value, Vec<Problem>> {
                let v = say(t)?;
                let text = v.as_text().unwrap_or_default();
                if !text.starts_with('$') && units::duration(text).is_none() {
                    return Err(bad(&format!("{at}.{p}"), "is no time such as 30m"));
                }
                Ok(v)
            };
            let what = if let Some(r) = &w.raise_pin {
                let group = r.group.clone().or_else(|| item.clone());
                if group.is_none() {
                    return Err(bad(&format!("{at}.raisePin"), "needs a `group`"));
                }
                What::RaisePin { targets: maybe(&r.targets)?, group: maybe(&group)?, to: say(&r.to)? }
            } else if let Some(o) = &w.operation {
                What::Operation { on: say(&o.on)?, name: say(&o.name)? }
            } else if let Some(c) = &w.check {
                let health = c.health.clone().or_else(|| item.as_ref().map(|i| format!("group/{i}")));
                let Some(health) = health else { return Err(bad(&format!("{at}.check"), "needs `health`")) };
                let health = say(&health)?;
                let mut at_commit = maybe(&c.at)?;
                if let Some(g) = health.as_text().and_then(|h| h.strip_prefix("group/"))
                    && at_commit == Value::Null
                {
                    // Without a commit it could pass on the version from before.
                    let raised = out.iter().rev().find_map(|s| match &s.what {
                        What::RaisePin { group, to, .. } if group.as_text() == Some(g) => Some(to.clone()),
                        _ => None,
                    });
                    at_commit = raised.ok_or_else(|| {
                        let text =
                            "needs `at`, the commit, because no earlier step raises the pin of this group";
                        bad(&format!("{at}.check"), text)
                    })?;
                }
                let for_ms = time(&c.time, "check.for")?;
                What::Check { targets: maybe(&c.targets)?, health, for_ms, at: at_commit }
            } else if let Some(t) = &w.wait {
                What::Wait(time(t, "wait")?)
            } else if let Some(q) = &w.ask {
                What::Ask(say(q)?)
            } else if let Some(r) = &w.run {
                let p = r.parameters.iter().map(|(k, v)| Ok((k.clone(), say(&v.text())?)));
                What::Run { job: say(&r.job)?, parameters: p.collect::<Result<_, Vec<Problem>>>()? }
            } else {
                let c = w.call.as_ref().expect("counted above");
                if w.on_failure == Some(OnFailure::GoOn) {
                    return Err(bad(
                        &format!("{at}.onFailure"),
                        "does not work for a `call`. Write it at the steps of the workflow that is called",
                    ));
                }
                if depth + 1 >= MAX_DEPTH {
                    return Err(bad(&at, format!("calls go deeper than {MAX_DEPTH} levels")));
                }
                let given = c.inputs.iter().map(|(k, v)| {
                    let v = say(&v.text())?;
                    Ok((k.clone(), v.as_text().unwrap_or_default().to_owned()))
                });
                let given: BTreeMap<String, String> = given.collect::<Result<_, Vec<Problem>>>()?;
                let before = out.len();
                match find {
                    // Alone it cannot be followed, so one step stands for it.
                    None => out.push(Step {
                        id: id.clone(),
                        after: after.clone(),
                        deadline_ms,
                        go_on: false,
                        what: What::Wait("1s".into()),
                    }),
                    Some(f) => {
                        let other = f(&c.workflow)
                            .ok_or_else(|| bad(&at, format!("{} does not exist", c.workflow)))?;
                        // A value that only a step will know cannot be checked yet. All others can.
                        let (later, now): (BTreeMap<_, _>, BTreeMap<_, _>) =
                            given.into_iter().partition(|(_, v)| v.starts_with('$'));
                        let wanted = other.get("inputs").and_then(Value::as_map);
                        if let Some(k) = later.keys().find(|k| !wanted.is_some_and(|w| w.contains_key(*k))) {
                            return Err(bad(&at, format!("{} has no input `{k}`", c.workflow)));
                        }
                        let mut rest = other.clone();
                        if let Value::Map(m) = &mut rest
                            && let Some(Value::Map(i)) = m.get_mut("inputs")
                        {
                            i.retain(|k, _| !later.contains_key(k));
                        }
                        let mut given = self::inputs(&rest, &now).map_err(|e| bad(&at, e))?;
                        given.extend(later);
                        expand(&other, &given, find, &format!("{id}/"), &after.join("\n"), depth + 1, out)?;
                    }
                }
                for s in &mut out[before..] {
                    s.deadline_ms = s.deadline_ms.min(deadline_ms);
                }
                let new = &out[before..];
                let followed: BTreeSet<&String> = new.iter().flat_map(|s| &s.after).collect();
                mine.push(new.iter().map(|s| s.id.clone()).filter(|s| !followed.contains(s)).collect());
                continue;
            };
            let go_on = w.on_failure == Some(OnFailure::GoOn);
            out.push(Step { id: id.clone(), after, deadline_ms, go_on, what });
            mine.push(vec![id]);
            if out.len() > MAX_STEPS {
                return Err(bad("spec.steps", format!("has more than {MAX_STEPS} steps")));
            }
        }
        known.insert(w.id, mine.concat());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kermanich_file::parse;

    fn spec(t: &str) -> Value {
        parse("w.yaml", t.as_bytes()).unwrap()[0].value.clone()
    }
    const C: &str = "0123456789012345678901234567890123456789";
    const RELEASE: &str = r#"
inputs: {version: {type: commit}}
steps:
  - {id: canary, raisePin: {targets: TargetSet/shop, group: canary, to: $version}, deadline: 10m}
  - {id: watch, after: [canary], check: {targets: TargetSet/shop, health: group/canary, for: 30m}, deadline: 2h}
  - id: rest
    after: [watch]
    forEach: {groups: [eu, us, asia], atOnce: 2}
    raisePin: {targets: TargetSet/shop, to: $version}
    deadline: 10m
  - {id: tell, after: [rest], ask: $canary, deadline: 1h, onFailure: goOn}
"#;
    #[test]
    fn written_out() {
        let s = spec(RELEASE);
        assert_eq!(check(&s), []);
        let given = inputs(&s, &BTreeMap::from([("version".into(), C.into())])).unwrap();
        let all = plan(&s, &given, &|_| None).unwrap();
        let ids: Vec<&str> = all.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["canary", "watch", "rest[eu]", "rest[us]", "rest[asia]", "tell"]);
        assert_eq!(all[3].after, ["watch"]);
        assert_eq!(all[4].after, ["watch", "rest[eu]"]);
        assert_eq!(all[5].after, ["rest[eu]", "rest[us]", "rest[asia]"]);
        assert_eq!(all[5].what, What::Ask("$step:canary".into()));
        assert!(all[5].go_on);
        let health = "group/canary".into();
        let watch =
            What::Check { targets: "TargetSet/shop".into(), health, for_ms: "30m".into(), at: C.into() };
        assert_eq!(all[1].what, watch);
        let raise = What::RaisePin { targets: "TargetSet/shop".into(), group: "us".into(), to: C.into() };
        assert_eq!(all[3].what, raise);
    }
    #[test]
    fn calls() {
        let find = |l: &str| match l {
            "Workflow/release" => Some(spec(RELEASE)),
            "Workflow/loop" => Some(spec("steps: [{id: a, call: {workflow: Workflow/loop}, deadline: 1h}]")),
            _ => None,
        };
        let outer = format!(
            "steps:\n  - {{id: a, wait: 1m, deadline: 5m}}\n  - {{id: r, after: [a], call: {{workflow: Workflow/release, inputs: {{version: \"{C}\"}}}}, deadline: 1h}}\n  - {{id: z, after: [r], wait: 1m, deadline: 5m}}\n"
        );
        let all = plan(&spec(&outer), &BTreeMap::new(), &find).unwrap();
        assert_eq!((all[1].id.as_str(), &all[1].after[..]), ("r/canary", &["a".to_owned()][..]));
        assert_eq!(all[2].deadline_ms, 3_600_000, "the call limits its steps");
        assert_eq!(all.last().unwrap().after, ["r/tell"]);
        let e = plan(&find("Workflow/loop").unwrap(), &BTreeMap::new(), &find).unwrap_err();
        assert!(e[0].what.contains("deeper"), "{e:?}");
        let missing = spec("steps: [{id: a, call: {workflow: Workflow/x}, deadline: 1h}]");
        assert!(plan(&missing, &BTreeMap::new(), &find).is_err());
    }
    #[test]
    fn refused() {
        for (t, why) in [
            ("steps: []", "at least one"),
            ("steps: [{id: a, wait: 1m}]", "deadline"),
            ("steps: [{id: a, wait: 1m, deadline: x}]", "no time"),
            ("steps: [{id: a, wait: x, deadline: 1m}]", "no time"),
            ("steps: [{id: a, deadline: 1m}]", "exactly one"),
            ("steps: [{id: a, wait: 1m, ask: x, deadline: 1m}]", "exactly one"),
            ("steps: [{id: a, wait: 1m, deadline: 1m, after: [b]}]", "no earlier step"),
            ("steps: [{id: a, wait: 1m, deadline: 1m}, {id: a, wait: 1m, deadline: 1m}]", "twice"),
            ("steps: [{id: a, ask: $b, deadline: 1m}]", "neither"),
            ("steps: [{id: a, wiat: 1m, deadline: 1m}]", "Did you mean `wait`"),
            ("steps: [{id: a, check: {health: group/x, for: 1m}, deadline: 1m}]", "needs `at`"),
            ("inputs: {v: {type: int, default: x}}\nsteps: [{id: a, wait: 1m, deadline: 1m}]", "no int"),
        ] {
            let p = check(&spec(t));
            assert!(p.iter().any(|p| p.what.contains(why)), "{t}: {p:?}");
        }
        let many = format!(
            "steps: [{{id: a, forEach: {{items: [{}]}}, wait: 1m, deadline: 1m}}]",
            (0..201).map(|i| format!("\"{i}\"")).collect::<Vec<_>>().join(", ")
        );
        assert!(check(&spec(&many))[0].what.contains("more than 200"));
    }
}
