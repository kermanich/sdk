# What the programs of build 1 agree on

The types are in `crates/proto`. This file holds what types cannot say. A change here or in `crates/{model,file,proto,types}` is announced to everyone.

## Programs, users and sockets

| Program | User | Listens on | Who may call |
|---|---|---|---|
| `kermanich-core` | `kermanich` | `/run/kermanich/client.sock` (`client::Request`) | root and group `kermanich` |
| | | `/run/kermanich/node.sock` (`wire::Link<ToNode, FromNode>`) | root |
| `kermanich-courier` | `kermanich-secrets` | `/run/kermanich/courier.sock` (`secrets::Request`) | see below |
| `kermanich-engine-postgres` | `kermanich-postgres` | `/run/kermanich/engines/postgres.sock` (`engine::Request`) | `kermanich` |
| `kermanich-ui` | `kermanich-ui` | `127.0.0.1:7600` (HTTP, loopback only) | whoever signed in with `kermanich ui` |
| | | `/run/kermanich-ui/login.sock` | root and group `kermanich` |
| OpenBao 2.7.4 | `openbao` | `/run/openbao/bao.sock` | `kermanich-secrets` |
| `kermanich-node` | root | – | – |

- In build 1 all of them are systemd units that always run. The core does not start engines itself.
- Every path can be changed by an environment variable, for tests: `KERMANICH_RUN` (default `/run/kermanich`), `KERMANICH_DATA` (default `/var/lib/kermanich`; the node uses `/var/lib/kermanich-node`), `KERMANICH_ETC` (default `/etc/kermanich`).
- `/etc/kermanich/installation.yaml`: `installation: laptop`, `cell: a1`, `node: {id: …, name: …}`.
- Logs go to standard error, one line each, never with a secret value.

## Secrets

- **The core sees only the few values that it needs itself:** the addresses and logins of those who are told about alerts, and the secret of its client at the sign-in provider. It asks for them with `Use`, for the object that the `Secret` lists in its `access` or for the provider that an owner has set, each time anew, and keeps none. Every one of these is in the audit file of the courier. Everything else it never sees: it sends `Generate` when a `Secret` with `generate` gets a new version, and passes `SetSecret` from a person straight through as `Store`.
- The courier knows callers by their user ID from the kernel: root may ask `NodeKey` and `Envelope`; `kermanich` may ask `Generate`, `Store`, `Forget`, `Exists`, `Health`; an engine user may ask only `Use`.
- The core writes `secrets::Placements` to `/var/lib/kermanich/placements.cbor` (temporary file, flush, rename; readable by the courier) **before** it sends an `Assign` or calls an engine that needs a secret. The courier reads the file again for each `Envelope` and `Use`.
- An envelope is an HPKE message to the node's X25519 key. `info` is `kermanich envelope 1`. `bound_to` is the CBOR of `(installation, copy ID, node ID)`. The plaintext is the CBOR of `secrets::Opened`.

## Engines

- **The core reads before it asks `next`.** With a handle it calls `read`; without one it may skip it. A `NotFound` reaches `next` only after it was believed: first seen at least `longest_call_seconds + listing_delay_seconds` ago, with nothing else in between.
- `engine_state` and `status` of every `Next` are stored, in the same commit as the intent if the step is a `Call`.
- `Subject.answers` and `Subject.operation` are given to `next` until one `Next` that saw them is stored, and then never again. What an engine needs later it keeps in its `engine_state`. So an old answer cannot agree to a second loss.
- A person starts an operation with `client::Request::Operate`. Only names from the definition are accepted, and one at a time waits for each object. One whose definition declares a loss (or declares none at all) first waits for `Allow`, and that permit is for a step with the name of the operation. A call with another name that loses something is asked again.
- `Refused` and `Throttled` speak only about this attempt. If an earlier attempt of the same create was unclear, the intent stays, with its token and name. Any other call is decided afresh. (The simulator lost objects for both reasons.)
- **Shared children** (`Child.shared`): the first parent that names one creates it, later ones find it. It appears in `Subject.children` of each. It is planned as a delete only when no object names it any more.
- **A parent may use the values of its child `Secret` objects** (`Placements.uses`), without `access`. Deleting a `Secret` with `onLoss: reissue` loses nothing.
- **In a test environment** the core names the captured object in `Subject.copied_from`. The disks there are copies, and what an engine wrote on them has the mark of that object. An engine may take over exactly that without a question. The field is empty everywhere else. Its `Secret` objects have no value of their own: each gives one that the capture holds. So an engine asks with `VersionRef::of`, and names the object itself in a `Connection`.
- A stray found by `list` (owner mark of an object that does not know this handle) is removed through the engine as well: the core asks `next` for a copy of the object with `state: Retiring`, no `engine_state` and the stray's handle. The gate sees the call like any other.

## Copies and traffic

- The node makes the directory and IDs of copies from what it gets; it never invents a copy.
- Service addresses come from `100.112.0.0/14` and are given by the core when a `Service` with `ports` is created. They are stored in its status as `address` and never change.
- Names: `<service>.<namespace parts, innermost first>.<installation>.internal`, so `Service/shop` in `/shop/payments` is `shop.payments.shop.laptop.internal`. Search domain: the same without the service.
- Service addresses and names also work for programs on the machine itself, because engines run there.
- A copy gets traffic only while `CopyState.phase` is `Running` and `ready` is true. The core sends new `Services` when that changes, and on one machine the node may apply it to its own table at once.
- **Addresses that move** (`Entry.addresses`): the core sends the same `Moving` to every agent with the feature `moving-addresses`. The machines settle by VRRP who has which address, without the core, and say it in `Pulse.moving`. `MovingHere.but` says that a machine has an address and cannot tell the others. `Hello.macs` are the hardware addresses of the machine, so that others do not take it for a stranger. With `Moving.bgp` nothing moves: every machine announces all addresses to these routers. Only agents with the feature `bgp` get such a list; others get an empty one with `on_purpose_empty`.
- Order when a copy stops: the core sends `Services` without it, waits for `Applied`, then sends `Stop`.

## What a workload gets from `uses`

| Used object | With `as: DB` | With `at: /secrets/db` |
|---|---|---|
| object with a connection, such as `Postgres` | `DB_HOST`, `DB_PASSWORD`, … by key of the role | one file per key |
| `Secret` | `DB_<KEY>`, where `-` and `.` become `_` | one file per key |
| `Config` | `DB_<KEY>` for every key of `values` | one file per entry of `files` |
| `Volume` | – | the mounted disk |
| `Service` | `DB_HOST`, `DB_PORT` of the first port, `DB_ADDRESS` | – |

The version of a workload is the digest of its pod, port mappings and the exact versions of what it uses. `copies`, limits and `rollout` are not part of it.

## Watching, sessions and the web console

- **`Watch`** first gives every object as a `Brief`, then what changes. The core keeps nothing for a caller and writes nothing. If a caller is too slow, the complete list comes again, with `restart`. There is no "since revision": a caller that lost the connection starts anew.
- **`Brief` is for lists.** Whatever somebody decides on is read again with `Get`, `Operation` or `Plan`.
- **A name is taken from `As` only when the caller is the user `kermanich-ui`.** The audit log then says `<person> (ui)`. The core trusts that program to tell the truth about who signed in, as it trusts the kernel about the users of the command line.
- **Sessions** (`Logs`, `Exec`) have a window of 256 KiB in both directions. `SessionOrder::Taken` confirms output, `SessionEvent::Taken` confirms input. The core does both; callers of `client.sock` only see that the socket takes nothing more for a while.
- `Exec` with `more` is followed by `client::Input` messages on the same connection. A caller that closes the connection ends the session, and with it every process that it started.
- **What a node offers** is `Hello.cpu_milli` and `memory_bytes`: the machine (`whole`) without what it keeps for the system and the core. Nobody else subtracts anything.
- **Closed machines** (`CloseNode`, `OpenNode`, `Hello.closed` the first time) get no new copies, for as long as a person wants. What runs there stays. A drain is something else: it moves copies away and ends by itself.
- **Keys that do not open** (`Hello.locked`): the agent says why, once for each start, and starts anew when they open. The core gives the node nothing new and stops nothing. An empty `tunnel_key` means "I cannot read it" and never "forget it".
- **Power** (`Power`, `SetPower`, `CheckPower`, `SwitchOn`): how a machine is switched off and on through its management controller, and what the core thinks of that. The login is only named, never sent. A machine whose power was read back as off is `off`; one that comes back in the same boot is `barred` and gets nothing (`core/spec8-metal.md`).
- **After a restart of the machine** a numbered copy, and a job that had not begun, wait for `Keep`, a newer `Assign` or `Stop`, for two minutes at most. All others start at once.
- **Usage** comes with each `Pulse`, as counters from control groups. It is kept for an hour in memory and is never written down. A missing number is unknown, never 0.
- **`Source` and `Commits`** read the core's own copy of a trusted repository. `branch` names another branch of it, for a plan only. The core has no way to write to a repository.

## Operations, claims and runs (build 2)

- **An operation is a row, not a call.** `Operation.details` shows who asked, the phase, the steps and the result. Operations of one object run one after another, in the order they were asked. Finished ones are listed with `Operations { all: true }`.
- **`Unknown` does not end by itself.** A person answers the question that belongs to it.
- **Claims** (`pause`, `freeze`, `hold`, `scale`) end after 24 hours unless the caller gives another time, and after 7 days at the latest. They block no other operation. A paused rollout still goes back when its version is bad.
- **`Allow` no longer permits anything.** `Approval` gives the bytes to sign, `Approve` brings them back with the signature. The core keeps nothing in between: it reads the bytes again and compares each field with the operation as it is now. A signature counts once.
- The signer's machine shows `approval::Content::decode(bytes)`, and nothing that the core says beside it. `kermanich-sign` reads and writes the signatures.

## Clouds (build 3)
The messages are in `proto::cloud`. Only AWS so far.

| What | Where | Rule |
|---|---|---|
| A target for a cloud | `aws: {account, region, manage, drift}` in `target.yaml` | `manage` is false unless written: the objects are read and never changed. `drift` is `report` or `correct` |
| Account of an object | `Place` | never changes. A move to another account is an error, not a delete and a create |
| Type packages | `aws.types` beside the programs (`KERMANICH_PROGRAMS`), or those named in `/etc/kermanich/types.yaml` | the list names each file with its SHA-256, and then it alone counts. Core and engine read the same. `KERMANICH_TYPES` names another list for the engine and the emptying program |
| Broker | `/run/kermanich/broker.sock` | only the core may borrow: the user `kermanich`, or `KERMANICH_CALLERS`. Root may ask for `Health`. Its accounts are in `/etc/kermanich/accounts.yaml` |
| Credentials | `InCloud.credential` in each request | reader for everything except `Perform`. Never written down, and printing one shows nothing. Missing means "cannot tell" |
| Budgets | `/run/kermanich/budget.sock`, for the group `kermanich-engines` | an engine asks before every call and says when the cloud answered "slower". The core owns the numbers |
| Adoption | `adopt: <identifier>` on an object | the object is taken over as it is. The first plan is empty or an error of ours |
| `Outcome::Working` | answer of `Perform` | accepted and still running. The same call with the same token continues it |
| `Next.drift` | answer of `next` | a difference that nobody ordered. Reported; put right only if `InCloud.correct` is set |
| `Next.fix` | answer of `next`, with `Step::Wait` | what a person can do so that it goes on. Shown by `why` and in the condition. Empty: it goes on by itself |

An engine may remember something as done only after the call is done. A call can be turned away, and then nothing has happened.

## Health and versions

- **`health::Answer::judge` is the only way from an answer to a decision.** Only `Value` within the limit is good, `Partial` can only be bad, everything else is unknown.
- `node::Service.split` gives weights to versions. The time of a rollout step starts when every node has confirmed the revision that carries them.

## State repository

- Branch `installation/<name>` is written by that installation only, `run/<id>` by the home of the run only. Every write names the state that it replaces (`Exchange::write_if_unchanged`), and a refused write means: read again.
- A commit without a signature of a known installation does not count, whatever is in it.
- A `RequestFile` asks and never orders. An installation that does not like it answers `Failed` with a reason.

## Status fields that others read

| Kind | Fields |
|---|---|
| `Service` | `address`, `version`, `copies`, `ready`, `names` (list) |
| `Job` | `lastRun`: `{id, state, startedAt, endedAt}` |
| `Config`, `Secret` | `version` |
| `Secret` | `holders`: how many copies that still exist were given any version of it. An engine locks an old login only at 0. When it is missing, the engine waits 5 minutes |
| `Volume` | `node`, `state` |
| `Entry` | `addresses`: address to name of the machine that has it, empty if none |

Every object has the condition `Ready`. When it is not `Yes`, its `text` is the sentence that `kermanich why` prints, and `fix` the next step.

## Prior art

Watch that begins with the complete list: `WatchList` of Kubernetes `5a0d3e2f`, `client-go/tools/cache/reflector.go`. It can also continue from a revision, which saves a list after each reconnect; on one machine that list takes milliseconds. Sizes and end of terminal sessions: the same commit, `kubectl/pkg/util/term/resize.go` and `kubelet/pkg/cri/streaming/remotecommand`. Windows for both directions: HTTP/2 does the same for every stream.

Socket users from the kernel instead of a token: the same idea as `SO_PEERCRED` in systemd and Docker. "Remove from traffic, confirm, then stop": Kubernetes `1218fe6f`, `pkg/proxy`, leaves this open and programs need a sleep in `preStop`.
