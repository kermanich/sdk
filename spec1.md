# sdk, build 1: types, protocols, simulator

Status: built, 2026-12-19. Numbers marked *(estimate)* are ours.

`sdk` is the only thing the other repositories share. It is written first in the build and then frozen: from hour 2 on, a change to it needs the coordinating agent.

**Builds on:** [`IDEA.md`](https://github.com/kermanich/design/blob/main/IDEA.md) sections 4, 7, 10 and 13, and the base resource designs.

> **Changed while building (2026-12-19).** Messages are Rust types in deterministic-length CBOR frames over Unix sockets, not protobuf over gRPC: every program is Rust, and this needs no generated code. The meaning of every message is as below. The `Engine` trait lives in `kermanich-proto`. Time comes from `tokio`'s paused clock in tests, instead of a trait `World`. What programs agree on beyond the types is in [`CONTRACT.md`](CONTRACT.md).

## 1. Scope

**In:** the definition format, the file format, the engine protocol, the node protocol, the client API, the secret protocol, the deterministic simulator with a simulated cloud, and the conformance tests.

**Out, with the build that adds it:** workflow and signature messages (2), loading cloud types as data and WebAssembly hooks (3), several nodes and store members (4).

## 2. Crates

| Crate | Content | May depend on |
|---|---|---|
| `kermanich-model` | values, paths, definitions, objects, IDs, plan lines, errors | nothing that does I/O |
| `kermanich-file` | strict reader, canonical writer, merge of packages and targets | `model` |
| `kermanich-proto` | protobuf files and generated code (`tonic`) | `model` |
| `kermanich-engine` | the `Engine` trait, the server around it, test helpers | `proto` |
| `kermanich-sim` | simulated clock, network, disk, crashes, and the cloud `simcloud` | `engine` |
| `kermanich-conform` | conformance tests, as a library and a program | `sim` |
| `kermanich-types` | base definitions as data, and Rust structs generated from them | `model` |

Edition 2024. Dependencies are pinned in `Cargo.lock`; a new one needs a line in `DEPENDENCIES.md` with licence and last release. Licence check in CI: Apache-2.0, MIT, BSD, ISC, Unicode, Zlib, BlueOak-1.0.0 (permissive, used by `minicbor`). MPL-2.0 only in files listed by name.

## 3. Values and objects

### Values
`null`, `bool`, `int` (64 bit), `decimal` (text, exact), `text`, `bytes`, `list`, `map` (text keys, sorted), plus three that only kermanich writes:

| Value | Meaning |
|---|---|
| `Unknown{until, why}` | known only after something else exists |
| `SecretRef{secret, version, key}` | points to a secret value. A secret value itself can never be a `Value` |
| `Ref{kind, name, key?}` | a reference to another object |

No floating point, because two programs may print one number differently. Durations, sizes and shares (`30s`, `512Mi`, `25%`) are `text` in files and typed fields in definitions; comparison uses the typed form, so `1024Mi` equals `1Gi`.

Encoding in the store and on the wire: deterministic CBOR (RFC 8949, section 4.2). The same value always has the same bytes, so a hash identifies a version.

### IDs and revisions
- Object ID: 26 characters, time-ordered, lower case (`01k9x3m7q2v8r4t6w0y1z5abcd`). It never changes and is never reused.
- Revision: `<cell>.<number>`, such as `a1.48211`. The cell is part of it from the first commit, although there is only one cell until much later.

### Object

```proto
message Object {
  string id = 1;            string kind = 2;         string definition = 3;  // "core/Service@1.2.0"
  string namespace_id = 4;  string name = 5;
  string owner_id = 6;      // parent object, or empty
  Source source = 7;        // repository, commit, file, line; or person; or controller
  bytes  spec = 8;          uint64 spec_version = 9;
  bytes  status = 10;       // written by the controller only
  bytes  engine_state = 11; // private to the engine, at most 64 KiB, never secret
  State  state = 12;        // WANTED, RETIRING, DETACHED, GONE
  string revision = 13;
  repeated Condition conditions = 14;
}
```

- `DETACHED` keeps an object whose file went away with its whole target. It is remembered, not deleted.
- A `Condition` has a fixed name, `yes`, `no` or `unknown`, a reason code, a sentence for people, and the time of the last change. `unknown` is never treated as `yes`.

## 4. Definitions

A definition is data. It is the truth, and Rust structs, documentation and checks are generated from it.

```yaml
definition: core/Volume
version: 1.0.0
name: {maxLength: 50}
holdsData: true
spec:
  size:       {type: size, required: true, onChange: inPlace, shrink: refused}
  filesystem: {type: enum, values: [ext4, xfs, none], default: ext4, onChange: refused}
  keepAfterDelete: {type: duration, default: 7d, onChange: inPlace, loses: {when: smaller, what: undo time}}
status:
  path: {type: text}
connection: {}
operations:
  snapshot: {effect: acts, loses: nothing}
  destroy:  {effect: acts, loses: data}
```

| Field rule | Values |
|---|---|
| `onChange` | `inPlace`, `newVersion`, `restart`, `replace`, `migrate`, `refused`, `tryInPlace` (may need a replacement, stop if refused) |
| `writer` | `git` (default), `controller`, `claim` |
| `readable` | `false` when the real value can never be read back. The plan then says "cannot be checked" |
| `loses` | what a change can destroy. **An operation or a `replace` without `loses` counts as losing data** |

- Unknown fields are refused, with the nearest known name.
- Versions: adding an optional field is a minor version. Removing or changing one is a major version and needs a conversion. Build 1 has only version 1.
- A definition with objects cannot be removed.

**When a field gets a meaning, or a stricter one.** A field that had no effect, or a stricter reading of one that had, comes into force with the next applied plan, never by an upgrade alone. `status` says so until then.

- `plan`, `apply` and `check` are strict at once, and the plan names whoever loses something: a program, a `Route`, a login.
- A controller goes on with an object that is stored as it did before the upgrade. Two readings stand in the code for that time, and a test starts the new core on an object of the old one.
- A field that is refused from now on stays in the stored object and harms nothing. Only files that still have it are refused.
- Each such change gets a line on the page `core/docs/reference/changes.md`.

Prior art: Kubernetes, `kubernetes/enhancements` 9945ebc34b5e, `keps/sig-api-machinery/4008-crd-ratcheting/README.md`. There a stricter check does not refuse an update of a stored object as long as the field that fails is unchanged. Here the plan refuses the files also for an unchanged field, because the files are the truth and somebody is there who reads the message. What runs is left alone until then, as there.

**Definitions in build 1:** `Namespace`, `Service`, `Job`, `Config`, `Secret`, `Route`, `Entry`, `Volume`, `Postgres`, and for tests `sim/Database`, `sim/Shelf`, `sim/Network`. Each lists every field of its design. A field that build 1 does not implement is marked `since: 2` (or later) and **refused with that message**, never ignored.

## 5. Files

YAML 1.2, restricted: no anchors, aliases, tags, merge keys or duplicate keys. `yes`, `no`, `on`, `off` are text. Several documents per file are allowed. 1 MiB per file, 10 MiB per target.

```
packages/shop/package.yaml            optional: name and parameters
packages/shop/service.yaml
targets/dev/target.yaml
targets/dev/overrides.yaml
targets/dev/payments/namespace.yaml   a child namespace with its own permanent ID
```

```yaml
# targets/dev/target.yaml
target: 01k9x3m7q2v8r4t6w0y1z5abcd
installation: laptop
namespace: /shop
packages:
  - {from: packages/shop, commit: a1b2c3d4e5f60718293a4b5c6d7e8f9012345678}
```

**Merging** a package with a target: objects match by kind and name. Maps merge by key. Lists and text are replaced whole. `remove: true` on an object drops a package's object from this target. Every resulting value remembers the file and line it came from, because the plan shows it.

### Parameters of a package

What differs between places has a name, and is set once per target.

```yaml
# packages/shop/package.yaml
name: shop
parameters:
  domain: {type: host, about: The name under which people reach the shop.}
  copies: {type: number, default: 2}
```
```yaml
# packages/shop/shop.yaml, two of its objects in short
kind: Route
name: shop
spec: {hosts: ["{domain}", "www.{domain}"], to: Service/shop}
---
kind: Service
name: shop
spec:
  copies: "{copies}"
  pod: {containers: {main: {image: …, env: {SHOP_URL: "https://{domain}/"}}}}
```
```yaml
# targets/live/target.yaml
packages:
  - {from: packages/shop, parameters: {domain: shop.example.com, copies: 3}}
```

**Declaring.** `parameters` in `package.yaml` is a map from a name to `type`, `about` and `default`. A name begins with a small letter and has letters and digits, at most 40. A package has at most 100.

| `type` | Takes |
|---|---|
| `text` | text up to 4,096 characters. `18` without quotes is a number and is refused |
| `number` | `3`, `0.5` |
| `switch` | `true`, `false` |
| `quantity` | a size, CPUs, a time or a share, such as `512Mi`, `500m`, `30s`, `25%`, or a whole number |
| `host` | a host name in small letters such as `shop.example.com`, without a protocol, a port or a dot at the end |
| `list` | a list of text, at most 1,000 |

- Nothing is converted and nothing is guessed. The type of the field in the object is checked afterwards, as always.
- Without `default`, every target has to set it. A target that does not is refused, with the line of the package in `target.yaml`.
- There is no type for secrets, and `type: secret` is refused with the way that works: a `Secret` in the target. A value that is a known kind of key, or an address with a password, is refused in both files, and the message does not repeat it. A value that is a secret only by the name of its parameter is a warning in `kermanich check`, like everywhere else.

**Setting.** `parameters` beside `from` in `target.yaml`. A name that the package does not declare is refused, with the one that was probably meant. `null` is refused: leaving the line out takes the default.

**Using.** `{name}` in a text value of the package.

- The whole value: it becomes the value of the parameter with its type, so `"{copies}"` is the number 3.
- Inside of a text: it is put in as text. A `list` cannot be, and it cannot be one item of another list either.
- YAML needs the quotes when a value begins with `{`, and inside of `[ ]` and `{ }`. `copies: {copies}` without them is a map with one empty key. That is refused, and the message says where the quotes go.
- Values that were put in are not read again. A value in `target.yaml` or a default that contains `{name}` of a parameter of this package is refused: there is no nesting.
- **No conditions, loops or calculation**, now and later. Who needs those writes the object in the target.

**A brace is a brace.** Only `{name}` of a parameter that *this* package declares counts, so every file that exists keeps its meaning, and JSON in a `Config` needs no care. There is no way to escape one. Whoever needs `{domain}` as text calls the parameter something else, and that always works because the name belongs to the author of the package. Three cases are refused, because both meanings are likely:

- `${domain}` and `{{domain}}`: other programs read these as their own variables.
- `{domian}`: one slip of the finger away from a declared name.

**Where it is refused.** In `kind`, `name`, `remove` and `adopt`, and in every key of a map. Objects are matched by kind and name, and maps by key. If a parameter could be part of one, a changed value would delete one thing and create another, a volume for example. A reference such as `to: Service/{backend}` is a value and is allowed.

**Order.** Package, then parameters, then what the target overrides. So an override wins, and it sees the value that was put in. Files of the target itself have no parameters: `{domain}` is text there. `check` warns when such an object changes one from a package that declares this name.

**Where a value comes from.** `Desired.sources` keeps the place of use, and `Desired.given` the place where the parameter was set: `target.yaml`, or `package.yaml` for a default. A line of a plan names both, and so does a mistake in the value: `packages/shop/shop.yaml:3, domain set in targets/live/target.yaml:6`.

**Reading stays three-way.** Every mistake above is `Broken`, so nothing is applied. The size of a target is counted with the values put in.

**Older installations** refuse both `package.yaml` and `target.yaml` with `parameters`, because they do not know the key. They never apply half of it.

**Raising a pin** to a commit of the package that asks for one more parameter makes the target `Broken` until somebody sets it. What runs stays as it is. It cannot be set before, because the older package does not know the name. A new parameter with a default needs no such step.

**Not done: a warning when only some objects of a package got a new host name by an override.** The rule would be "a target replaces a host of a `Route`, and another object of the package still names the old one". A shop in a test installation that goes on using the login page of production looks exactly like that, and is right. Parameters solve the same problem without guessing.

**The canonical form** has fixed key order (`kind`, `name`, `spec`, then the order of the definition), two spaces, and no defaults written out. Comments stay with the line they precede. Formatting twice changes nothing.

**Reading can end in three ways, never two:** `Complete(objects)`, `Broken(errors with file and line)`, `Unreadable(reason)`. Only `Complete` may lead to a change. An empty folder is `Broken`, not an empty list.

## 6. Engine protocol

An engine plans and acts for a set of types. It is a separate program, started by the core, that serves gRPC on a Unix socket. It keeps no state: everything it needs comes with the request.

```proto
service Engine {
  rpc Describe(DescribeRequest) returns (Manifest);
  rpc Check(CheckRequest) returns (CheckResult);        // spec alone, no network
  rpc Read(ReadRequest) returns (Reading);              // one object, fresh
  rpc List(ListRequest) returns (stream ListItem);      // everything with our owner mark
  rpc Plan(PlanRequest) returns (PlanResult);           // no side effects
  rpc Next(NextRequest) returns (NextStep);             // no side effects, no network
  rpc Perform(PerformRequest) returns (Outcome);        // the only method that changes anything
  rpc Find(FindRequest) returns (stream ListItem);      // after an unclear result
  rpc Health(HealthRequest) returns (HealthAnswer);
}
```

**The important part is the split between `Next` and `Perform`.** An engine never decides and acts in one step. `Next` looks at the spec, the last reading and the recorded steps, and *names* one outside call. The core checks it at the deletion gate, writes the intent down, and only then asks the engine to `Perform` it. This gives us:
- the gate sees every single call, as [`LESSONS.md`](https://github.com/kermanich/design/blob/main/LESSONS.md) section 2 demands
- a crash at any point leaves a written intent
- `Next` is a pure function, so millions of cases can be tested without a network

```proto
message NextStep {
  oneof step {
    Call     call = 1;      // do this
    Children children = 2;  // these child objects should exist, complete list
    Wait     wait = 3;      // look again after `seconds`, with the reason
    Settled  settled = 4;   // matches the spec; next drift check after `seconds`
    Ask      ask = 5;       // a person must decide: question and allowed answers
    Failed   failed = 6;    // cannot work with this spec; `fix` says what to change
  }
  bytes engine_state = 10;  bytes status = 11;  Connection connection = 12;
}
message Call {
  string step = 1;           // "create", "set-password"; unique within one operation
  Effect effect = 2;         // CREATE, CHANGE, DELETE, RUN
  Again  again = 3;          // TOKEN, NAME, MARK, HARMLESS, NEVER: how a repeat is made safe
  string target = 4;         // outside identity it touches, if it exists already
  Loss   loss = 5;           // NOTHING or what it can destroy. Unset counts as data
  uint32 longest_seconds = 6;
  bytes  request = 7;        // private to the engine, shown in debug output, never secret
}
```

The core adds a retry token and a fresh name to each request. Both are stored with the intent and stay the same for every repeat of that call.

| `Outcome` | What the core does |
|---|---|
| `Done{handle, reading}` | stores it, asks for the next step |
| `Refused{why, permanent}` | permanent: `Failed`. Otherwise waits with growing pauses |
| `NeedsReplacement` | stops and reports. Never turns into a replacement by itself |
| `Throttled{after}` | waits, and slows every call of that account |
| `Unclear{why}` | the safe procedure: repeat with the token, or `Find`, or `Ask` |

**`Reading`** is `Found{values, handle}`, `NotFound` or `CannotTell{why}`. The engine returns `CannotTell` for permission errors, timeouts and anything it does not recognise. `NotFound` is believed only after the longest call time plus the listing delay from the manifest, and for a type that `holdsData` it leads to `Ask`, not to a new create.

**A plan** is a list of lines:

```proto
message PlanLine {
  string object = 1;  Action action = 2;  // CREATE, CHANGE, RESTART, REPLACE, DELETE, MOVE, NONE
  string path = 3;    bytes before = 4;   bytes after = 5;
  Certainty certainty = 6;                // EXACT, ESTIMATED, UNKNOWN_UNTIL, CANNOT_CHECK
  string why = 7;     string source = 8;  // "cloud model, unverified" or "engine rule"
  uint32 downtime_seconds = 9;  Loss loss = 10;
}
```

The core checks engines instead of trusting them: a plan may not contradict a value that the user wrote, and after the change every `EXACT` line must be true. Otherwise the object gets the condition `PlanWasWrong` and the line is kept. This number is the one we want to learn from most.

**Children.** An add-on such as `Postgres` builds on base resources by returning a complete list of child objects. The core writes them with `owner_id` set. A child missing from a later list is planned as a delete and goes through the gate like any other. An engine may only create child types named in its manifest.

**Limits**, enforced by the core: 64 MiB of memory plus 1 MiB per call in progress, 30 s for `Plan`, `Next` without network in 100 ms. Five crashes on one object park that object with the reason.

## 7. Secret protocol

Secret values never pass through the core's log, plans, engine state or ordinary logs. They move only over this socket, between OpenBao, an engine and a node.

```proto
service Secrets {
  rpc Generate(GenerateRequest) returns (SecretVersion);  // returns the reference, not the value
  rpc Store(StoreRequest) returns (SecretVersion);        // value arrives encrypted by the client
  rpc Use(UseRequest) returns (SecretValue);              // engines only, bound to one running call
  rpc Envelope(EnvelopeRequest) returns (SealedBundle);   // asked by the node, for one copy on it
  rpc Forget(ForgetRequest) returns (ForgetResult);       // goes through the gate
}
```

In Rust, secret bytes have their own type `Hidden`: no `Debug`, no `Display`, no serialisation except over this protocol, cleared when dropped. A test searches all logs, the store file and all core dumps of a test run for a planted marker value.

The service behind it is the **courier**, OpenBao's only client. It is designed in [`secret.md`](https://github.com/kermanich/design/blob/main/base-resources/secret.md) section 6 and built in `core/spec1.md`.

## 8. Node protocol

The agent dials the core and keeps one two-way stream. Build 1 has one node, but the messages are those for many.

| From the node | From the core |
|---|---|
| `Hello`: node ID, boot ID, agent version, protocol range, last revision applied | `Welcome`: chosen protocol, time, installation |
| `Holding`: complete list of copies on the node, after every reconnect | `Assign`: one copy: full template, versions, address, volumes. It names secrets but does not contain them: the node fetches its envelopes from the courier |
| `CopyState`: waiting, starting, ready, not ready, leaving, gone, with reason and last output | `Stop`: one copy, by ID, with reason and grace |
| `Beat` every 5 s: capacity and pressure. Never logged by the core | `Services`: addresses and ready copies this node needs |
| `Done`: revision applied | `AllSent`: end of the complete state at revision *n* |

**Rules**
- **A copy is stopped only by an explicit `Stop`.** A copy that is missing from what the core sends is reported as "not known to the core" and keeps running until the core answers for that ID.
- `Assign` is complete in itself. The node writes it to disk before acting, and repeats are harmless.
- The node refuses an `Assign` with a revision older than the one it has.
- Either side may be one protocol version ahead. A range that does not overlap closes the stream with a clear error and changes nothing on the node.

## 9. Client API

gRPC, used by the command line and later the console: `Plan`, `Apply` (local files, only where an installation allows it), `Get`, `List`, `Watch`, `Explain`, `RunOperation`, `WatchOperation`, `Answer` (to an `Ask`), `History`, `OpenSession`, `StoreSecret`.

- `List` and `Watch` share a revision: a list is a snapshot at revision *n*, and a watch from *n* misses nothing. When *n* has been compacted the server says `TooOld`, and the client lists again after a random pause of up to 5 s.
- Every error has a fixed code, one sentence, and a `fix` when we know one.

## 10. Simulator

Everything that is not a thin system call runs in one process with a simulated clock, network and disk, driven by one seed. A failing seed always fails again.

- **Code rule:** no direct use of time, random numbers, threads, files or sockets in `core` logic or engines. They go through the trait `World`. A lint forbids the standard functions outside it.
- **Faults:** crash at any point between two writes, lost or repeated messages, an `Outcome` lost after the cloud acted, freezes of up to an hour, clock jumps, a torn last write on disk, a full disk.
- **`simcloud`** has types that create with a token, with a chosen name, and with neither; delayed listing; fields that cannot be read back; throttling; refused updates; and deletes by name.
- **Checks after each run:** no orphan, no duplicate, no delete without an order, no data lost without a signature, every object settled or parked with a reason, and every secret marker absent from logs.

Its rules come from [`prototype/src/core.rs`](https://github.com/kermanich/design/blob/main/prototype/src/core.rs). The code is written new. **The prototype's table of removed protections becomes a test:** with each protection switched off, the simulator must find the damage. A simulator that finds nothing proves nothing.

## 11. Conformance tests for engines

`kermanich-conform <engine> --cases <folder>` runs against `simcloud` or a real backend:

1. `Plan`, `Next` and `Read` change nothing.
2. A second run on an unchanged object makes zero `Perform` calls.
3. A kill before and after every `Perform` still ends settled, with one outside object.
4. Every `EXACT` plan line came true.
5. Every `DELETE` and every loss is declared. The backend's own log of calls is compared with the declared ones.
6. An error from the backend never becomes `NotFound`.
7. An object adopted from outside settles without a write.
8. Memory and time limits hold.

## 12. Prior art read

| Source | Take | Do differently |
|---|---|---|
| OpenTofu `1e91994`: `docs/plugin-protocol/tfplugin6.10.proto` | separate read, plan and apply; private engine state; stable identity apart from the spec (`ResourceIdentity`); "deferred" results | there, `ApplyResourceChange` is one call that may do ten things outside. Ours names every call first. No configure step, no state in the engine |
| same: `internal/plans/objchange/plan_valid.go`, `compatible.go` | the core checks that a plan respects the configuration, and that the result matches the plan | there it is an error that ends the run. Ours marks the object and keeps the evidence. Ideas only, no code taken |
| same: `internal/states/statemgr/lineage.go` | a state belongs to one history | commits must follow the last applied one |
| Kubernetes `1218fe6f`: `client-go/tools/cache/reflector.go` | list, then watch from that revision; on "expired" list again with growing pauses | an explicit `AllSent` mark, so nobody acts on a half-received list |
| same: `pkg/controller/garbagecollector/garbagecollector.go:444` | an owner is identified by ID and not by name | no background search for owners: a parent names its complete list of children |
| same: `pkg/kubelet/pod_workers.go` | a copy only moves forward: running, stopping, stopped | – |
| Kustomize `452b07df`: `api/types/replacement.go`, `api/filters/replacement/replacement.go:230` | the value stands in one place and the plain YAML stays readable | there, the list of places stands far away from them, and a part of a text is found by a delimiter and a number. Ours stands where it is used. There, a number may become text without a word (`:251`) |
| Helm `271f54b9`: `pkg/strvals/parser.go:526`, `pkg/chart/common/util/coalesce.go:235`; its docs `e444c4ea`: `docs/chart_best_practices/values.md` | names in one flat list, in camel case. Its own advice prefers that to nested ones | it puts text into text before YAML is read, so quotes and indentation go wrong; it guesses types ("quote all strings"); `null` sometimes deletes a default; unknown names are accepted. Ours works on values that were read already, and refuses |
| Timoni `60bafa5e`: `blueprints/starter/templates/config.cue:85`, `api/v1alpha1/runtime.go:56`; CUE `9fa40586` | a type and a default at one place, checked before anything is sent | no language: CUE can calculate and import, and a reader needs to know it |
| OpenTofu `923192f4`: `internal/configs/named_values.go:31`, `internal/tofu/eval_variable.go:28-206` | declared with type, description and default; required without a default; a wrong value is reported with both places | `18` becomes `"18"` there. `sensitive` marks a value that is written into the state all the same: ours has no such type. Ideas only, no code taken |

## 13. Tests that finish this part

- Round trip of every definition through file, value, CBOR and back, with generated inputs.
- Formatting 1,000 generated files twice gives identical bytes.
- `simcloud` with the reference engine: 100,000 simulated objects with crashes, zero violations, under 10 minutes on one machine *(estimate)*.
- Parameters: each refusal of section 5 has a test that fails without it, and files without parameters give the same objects as before.
- Each removed protection is detected.

## 14. Order of work and cut list

**Hour 0–2, one agent:** `model`, `proto`, definitions, the `Engine` trait, and an empty implementation of every service, so that other agents can compile against them. Then freeze.
**Hour 2–4, one agent:** `file`, `sim`, `conform`.

**Cut first when late:** comment preservation in the formatter, `sim/Network`, conformance test 8.
**Never cut:** the split of `Next` and `Perform`, the three reading results, the removed-protection test.

Size: 6,000–8,000 lines including tests *(estimate)*.
