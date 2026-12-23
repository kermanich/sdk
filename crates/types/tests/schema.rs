//! The schemas for editors and the reader of files say the same about the same file.
//!
//! Files that are right come from the examples. Files that are wrong are made from them: every value is
//! replaced, every field is left out, renamed and joined by one that nobody knows.
use kermanich_model::{Value, definition::Problem};
use kermanich_types::{explain, get, parts, pod, policy, schema, workflow};
use serde_json::{Value as Json, json};

/// Decimal numbers are kept as text by the reader. An editor sees a number.
fn json_of(v: &Value) -> Json {
    match v {
        Value::Decimal(d) => json!(d.parse::<f64>().unwrap()),
        Value::List(l) => l.iter().map(json_of).collect(),
        Value::Map(m) => Json::Object(m.iter().map(|(k, v)| (k.clone(), json_of(v))).collect()),
        v => v.to_json().unwrap(),
    }
}
/// What the reader says about one object that is written in full.
fn read(doc: &Value) -> Vec<String> {
    let file = kermanich_file::write(doc, None);
    let target = "target: 01k9x3m7q2v8r4t6w0y1z5abcd\ninstallation: a\nnamespace: /a\n";
    let files = kermanich_file::Files::from([
        ("t/target.yaml".to_owned(), target.into()),
        ("t/x.yaml".to_owned(), file.into_bytes()),
    ]);
    let l = match kermanich_file::load("t", &mut |_| Ok(files.clone())) {
        kermanich_file::Read::Complete(l) => l,
        kermanich_file::Read::Broken(e) => return e.iter().map(ToString::to_string).collect(),
        kermanich_file::Read::Unreadable(e) => return vec![e],
    };
    let o = &l.objects[0];
    let Some(d) = get(&o.kind) else { return vec![format!("unknown kind {}", o.kind)] };
    if o.name.len() > d.name_max {
        return vec!["the name is too long".into()];
    }
    let spec = match d.check(&o.spec) {
        Err(p) => return p.iter().map(ToString::to_string).collect(),
        Ok(s) => s,
    };
    let mut bad = vec![];
    if d.spec.at("pod").is_some() {
        bad.extend(pod::read(&spec).err().unwrap_or_default());
        bad.extend(pod::unread(&spec));
    }
    if o.kind == "Workflow" {
        bad.extend(workflow::check(&spec));
        bad.extend(workflow::unread(&spec));
    }
    if o.kind == "NetworkPolicy" {
        // The home of everything, so that no end lies outside of it.
        bad.extend(policy::check(&spec, "/").into_iter().map(|(path, what)| Problem { path, what }));
        bad.extend(policy::unread(&spec));
    }
    bad.iter().map(ToString::to_string).collect()
}

/// Every single change, with the place where it was made.
fn mutants(v: &Value, at: &str, out: &mut Vec<(String, Value)>) {
    let others = [
        Value::Null,
        Value::Bool(true),
        Value::Int(-1),
        Value::Int(70_000),
        Value::Decimal("1.5".into()),
        "".into(),
        "x".into(),
        "5".into(),
        "10s".into(),
        "1Gi".into(),
        "50%".into(),
        "a/b".into(),
        "/a/b".into(),
        "/proc/a".into(),
        Value::List(vec![]),
        Value::List(vec!["a".into()]),
        Value::map::<&str>([]),
        Value::map([("from", Value::from("A/b")), ("key", "c".into())]),
    ];
    for o in others.into_iter().filter(|o| o != v) {
        out.push((format!("{at} = {o:?}"), o));
    }
    let mut inside = |k: &str, x: &Value, put: &dyn Fn(Value) -> Value| {
        let mut l = vec![];
        mutants(x, &format!("{at}.{k}"), &mut l);
        out.extend(l.into_iter().map(|(p, x)| (p, put(x))));
    };
    match v {
        Value::Map(m) => {
            for (k, x) in m {
                inside(k, x, &|x| {
                    let mut m = m.clone();
                    m.insert(k.clone(), x);
                    Value::Map(m)
                });
            }
            for k in m.keys() {
                let mut less = m.clone();
                let x = less.remove(k).unwrap();
                out.push((format!("{at} without {k}"), Value::Map(less.clone())));
                less.insert(format!("{k}x"), x);
                out.push((format!("{at} with {k}x"), Value::Map(less)));
            }
            let mut more = m.clone();
            more.insert("zz".into(), "a".into());
            out.push((format!("{at} and zz"), Value::Map(more)));
        }
        Value::List(l) => {
            for (i, x) in l.iter().enumerate() {
                inside(&i.to_string(), x, &|x| {
                    let mut l = l.clone();
                    l[i] = x;
                    Value::List(l)
                });
            }
        }
        _ => {}
    }
}

/// Rules that need two fields, or knowledge that no pattern has. A schema is silent about them.
const ONLY_THE_READER: &[&str] = &[
    "needs exactly one main container",
    "needs exactly one of http, tcp and exec",
    "is not a port of this container",
    "needs `port`, because",
    "needs `as` for variables or `at` for files",
    "a Volume needs `at` and nothing else",
    "names a container that does not exist",
    "is not a setup or sidecar container",
    "is not a usable amount",
    "has a time that is not like",
    "is not a full path such as",
    "belongs to the system",
    "a name has small letters",
    "is there twice",
    "names an `Identity/<name>`",
    "names a `Secret/<name>`",
    "is zero or the same port twice",
    "needs a reason",
    "needs either `data` or `text`",
    // NetworkPolicy
    "is no block such as",
    "is no day such as",
    // Workflow
    "needs a `group`",
    "needs an `id` of letters",
    "needs either `groups` or `items`",
    "needs different entries",
    "does exactly one of",
    "is no earlier step",
    "is neither an input",
    "is no time such as",
    "needs at least one step",
    "needs `health`",
    "needs `at`, the commit",
    "is used twice",
    "is no text",
    "the input",
    "needs a name of letters",
];

#[derive(Default)]
struct Count {
    wrong: usize,
    silent: usize,
    differ: Vec<String>,
}
fn compare(v: &jsonschema::Validator, doc: &Value, at: &str, n: &mut Count) {
    let reader = read(doc);
    let editor: Vec<String> =
        v.iter_errors(&json_of(doc)).map(|e| format!("{}: {e}", e.instance_path())).collect();
    match (reader.is_empty(), editor.is_empty()) {
        (true, true) => {}
        (false, false) => n.wrong += 1,
        (true, false) => n.differ.push(format!("{at}: the editor marks a file that is right: {editor:?}")),
        (false, true) => {
            let known = reader.iter().any(|r| ONLY_THE_READER.iter().any(|k| r.contains(k)));
            n.silent += 1;
            if !known {
                n.differ.push(format!("{at}: the editor is silent about {reader:?}"));
            }
        }
    }
}
fn validator(s: &Json) -> jsonschema::Validator {
    jsonschema::draft7::meta::validate(s).unwrap_or_else(|e| panic!("no schema of draft 7: {e}"));
    jsonschema::draft7::new(s).unwrap()
}
fn docs(text: &str) -> Vec<Value> {
    kermanich_file::parse("examples", text.as_bytes()).unwrap().into_iter().map(|d| d.value).collect()
}

/// More than the examples show, so that every field is there once.
const FULL: &str = "
kind: Service
name: full
spec:
  ports: [{name: web, port: 80, to: http, protocol: grpc}]
  pod:
    logins: [Secret/ghcr]
    identity: {as: Identity/a, certificate: true, tokens: [{audience: sts.amazonaws.com, file: aws}]}
    containers:
      first: {image: IMG, role: setup, command: [a], args: [b], workdir: /srv, user: '1:2'}
      second: {image: IMG, role: setup, user: '1000'}
      main:
        image: IMG
        after: [first]
        user: 10001
        env: {A: b, B: 3, C: true, D: 1.5, E: {from: Config/c, key: k}, F: {self: cpu}}
        files: {/etc/a.yaml: {data: {x: [1]}}, /etc/b: {text: hi}}
        ports: {http: 8080, dns: {port: 53, udp: true}}
        scratch: {/tmp: {name: shared, size: 1Gi, memory: true}}
        resources: {cpu: 1, memory: 64Mi, cpuMax: 500m, processes: 10}
        checks:
          started: {tcp: true, port: http, every: 1s, timeout: 1s, failures: 3, within: 1m}
          ready: {http: /ready, port: http}
          stuck: {exec: [a, b]}
        stop: {grace: 10s, signal: SIGQUIT}
        relax: [{allow: root-user, reason: old}]
  uses:
    - {ref: Postgres/o, as: DB, access: owner, only: [uri], container: main}
    - {ref: Volume/v, at: /data, readOnly: true}
  rollout: {firstCopyFor: 5s, steps: [5%], before: [{run: Job/m}], checks: [{errorRate: {max: 1%}}, {time: {max: 1s}}], onFailure: pause}
  scale: {min: 1, max: 5, on: [{cpu: 60%, inFlight: 3}]}
  requires: {survives: machine}
---
kind: Workflow
name: full
spec:
  inputs: {version: {type: commit}, pause: {type: duration, default: 1h}}
  steps:
    - {id: canary, raisePin: {targets: TargetSet/shop, group: canary, to: $version}, deadline: 10m}
    - {id: watch, after: [canary], check: {targets: TargetSet/shop, health: group/canary, for: 30m}, deadline: 2h}
    - id: rest
      after: [watch]
      forEach: {groups: [eu, us], atOnce: 2}
      raisePin: {to: $version}
      deadline: 10m
    - {id: tell, ask: Done?, deadline: 1h, onFailure: goOn}
    - {id: do, operation: {on: Postgres/o, name: rotate}, deadline: 1h}
    - {id: run, run: {job: Job/a, parameters: {x: 1, y: true, z: a}}, deadline: 1h}
    - {id: call, call: {workflow: Workflow/b, inputs: {x: 1}}, deadline: 1h}
    - {id: wait, wait: $pause, deadline: 1h}
---
kind: NetworkPolicy
name: full
spec:
  allow:
    - {from: any, to: Service/a, port: 80, protocol: udp, why: a}
    - {from: {namespace: /b}, to: {addresses: [10.0.0.0/8]}, why: b, until: 2027-03-31}
";

#[test]
fn editor_and_reader_agree() {
    let img = format!("a@sha256:{}", "a".repeat(64));
    let v = validator(&schema::objects(schema::For::Whole, &[]));
    let mut n = Count::default();
    for doc in docs(explain::examples()).into_iter().chain(docs(&FULL.replace("IMG", &img))) {
        let kind = doc.get("kind").and_then(Value::as_text).unwrap().to_owned();
        assert_eq!(read(&doc), Vec::<String>::new(), "{kind}");
        let alone = validator(&schema::one(&kind).unwrap());
        compare(&v, &doc, &kind, &mut n);
        compare(&alone, &doc, &kind, &mut n);
        let mut all = vec![];
        mutants(&doc, &kind, &mut all);
        for (at, m) in all {
            compare(&v, &m, &at, &mut n);
        }
    }
    let few: Vec<&String> = n.differ.iter().take(25).collect();
    assert!(few.is_empty(), "{} differ: {few:#?}", n.differ.len());
    println!("{} files are wrong for both, {} only for the reader", n.wrong, n.silent);
    assert!(n.wrong > 5_000 && n.silent * 4 < n.wrong, "{} and {}", n.wrong, n.silent);
}

/// In a target a file may hold only what differs from the package.
#[test]
fn a_target_may_write_less_and_nothing_wrong() {
    let v = validator(&schema::objects(schema::For::Target, &[]));
    let good = |t: &str| {
        for d in docs(t) {
            let e: Vec<String> = v.iter_errors(&json_of(&d)).map(|e| e.to_string()).collect();
            assert!(e.is_empty(), "{d:?}: {e:?}");
        }
    };
    good(explain::examples());
    good(
        "kind: Service\nname: a\nspec: {copies: 3, pod: {containers: {main: {env: {A: null, B: {key: x}}}}}}\n",
    );
    good("kind: Service\nname: a\nremove: true\n---\nkind: AWS::S3::Bucket\nname: a\nspec: {x: 1}\n");
    for bad in [
        "kind: Service\nname: a\nspec: {copeis: 3}\n",
        "kind: Service\nname: a\nspec: {copies: many}\n",
        "kind: Service\nname: a\nspec: {ports: [{port: 80}]}\n",
        "kind: Service\nname: a\nspec: {pod: {containers: {main: {imgae: x}}}}\n",
        "kind: Service\nname: a\nremove: false\n",
        "kind: Servce\nname: a\n",
        "kind: Service\n",
    ] {
        assert!(!v.is_valid(&json_of(&docs(bad)[0])), "{bad}");
    }
}

/// The schemas that editors get: one for a whole folder, whatever the file in it is.
#[test]
fn one_schema_for_a_folder() {
    let target = "target: 01k9x3m7q2v8r4t6w0y1z5abcd\ninstallation: a\nnamespace: /a\n";
    let space = "kind: Namespace\nname: a\nid: 01k9x3m7q2v8r4t6w0y1z5abce\n";
    let open = "kind: Service\nname: a\nspec: {pod: {containers: {main: {ports: {http: 80}}}}}\n";
    let say = |place, t: &str| validator(&schema::folder(place, &[])).is_valid(&json_of(&docs(t)[0]));
    use schema::For::{Package, Target};
    for good in [target, space, open, "kind: Service\nname: a\nremove: true\n"] {
        assert!(say(Target, good), "{good}");
    }
    for bad in [
        &target.replace("namespace: /a", "namespace: a"),
        &target.replace("installation", "instalation"),
        &space.replace("id: 01", "id: x1"),
        "kind: Service\nname: a\nspec: {copeis: 1}\n",
        "name: a\n",
    ] {
        assert!(!say(Target, bad), "{bad}");
    }
    assert!(say(Package, open) && say(Package, "name: a\n"));
    assert!(
        say(Package, "parameters: {a: {type: host}}\n") && !say(Package, "parameters: {a: {type: secret}}\n")
    );
    assert!(!say(Package, "kind: Service\nname: a\nremove: true\n") && !say(Package, "nmae: a\n"));
    // A parameter stands for a value of any type, but only in a package, and never for a map.
    let given = "kind: Service\nname: a\nspec: {copies: \"{copies}\"}\n";
    assert!(say(Package, given) && !say(Target, given));
    assert!(say(Package, "kind: Route\nname: a\nspec: {hosts: [\"www.{domain}\"]}\n"));
    assert!(!say(Package, "kind: Service\nname: a\nspec: {copies: \"three\"}\n"));
    assert!(!say(Package, "kind: Service\nname: a\nspec: {pod: \"{pod}\"}\n"));
    let once = schema::folder(Target, &[]).to_string();
    assert_eq!(once, schema::folder(Target, &[]).to_string());
}

/// `target.yaml` and the others are read by hand-written code, so their descriptions are compared as well.
#[test]
fn files_that_hold_no_objects() {
    let target = "target: 01k9x3m7q2v8r4t6w0y1z5abcd\ninstallation: a\nnamespace: /a/b\nretire: false\n\
        packages:\n  - {from: p, commit: \"0123456789012345678901234567890123456789\", parameters: {domain: a.example.com, copies: 3}}\n\
        aws: {account: \"123456789012\", region: eu-north-1, manage: true, drift: correct}\n";
    let space = "kind: Namespace\nname: a\nid: 01k9x3m7q2v8r4t6w0y1z5abce\n";
    let object: (&str, &str) = ("p/x.yaml", "kind: Config\nname: a\n");
    let package = "name: a\nparameters:\n  domain: {type: host, about: A name., default: b.example.com}\n  \
        copies: {type: number, default: 1}\n";
    let load = |name: &str, text: String| {
        let mut files = kermanich_file::Files::from([
            ("t/target.yaml".to_owned(), target.into()),
            (object.0.to_owned(), object.1.into()),
            ("p/package.yaml".to_owned(), package.into()),
            ("a/b/x.yaml".to_owned(), object.1.into()),
            ("a/x.yaml".to_owned(), object.1.into()),
            ("x/x.yaml".to_owned(), object.1.into()),
        ]);
        files.insert(name.into(), text.into_bytes());
        match kermanich_file::load("t", &mut |_| Ok(files.clone())) {
            kermanich_file::Read::Complete(_) => vec![],
            kermanich_file::Read::Broken(e) => e.iter().map(ToString::to_string).collect(),
            kermanich_file::Read::Unreadable(e) => vec![e],
        }
    };
    // What only the reader can know: two fields, or other files.
    let silent = [
        "needs `manage: true`",
        "has no files",
        "describes no objects",
        "is described twice",
        "exactly one document",
        // The type of a parameter stands in the other file.
        "is no parameter of",
        "needs the parameter",
        "`domain` needs a host name",
        "`copies` needs a number",
        "the default of",
        "a name begins with a small letter",
    ];
    for (part, name, text) in [
        ("Target", "t/target.yaml", target),
        ("Namespace", "t/a/namespace.yaml", space),
        ("Package", "p/package.yaml", package),
    ] {
        let v = validator(&schema::file(part).unwrap());
        let doc = docs(text).remove(0);
        assert_eq!(load(name, text.into()), Vec::<String>::new());
        assert!(v.is_valid(&json_of(&doc)), "{part}");
        let mut all = vec![];
        mutants(&doc, part, &mut all);
        let mut wrong = 0;
        for (at, m) in all {
            let (reader, editor) = (load(name, kermanich_file::write(&m, None)), v.is_valid(&json_of(&m)));
            match (reader.is_empty(), editor) {
                (true, false) => panic!("{at}: the editor marks a file that is right"),
                (false, true) => {
                    assert!(reader.iter().any(|r| silent.iter().any(|s| r.contains(s))), "{at}: {reader:?}")
                }
                (false, false) => wrong += 1,
                _ => {}
            }
        }
        assert!(wrong > 10, "{part}: {wrong}");
    }
    assert!(parts().contains_key("Target"));
}
