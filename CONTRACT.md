# What the programs of build 1 agree on

The types are in `crates/proto`. This file holds what types cannot say. A change here or in `crates/{model,file,proto,types}` is announced to everyone.

## Programs, users and sockets

| Program | User | Listens on | Who may call |
|---|---|---|---|
| `kermanich-core` | `kermanich` | `/run/kermanich/client.sock` (`client::Request`) | root and group `kermanich` |
| | | `/run/kermanich/node.sock` (`wire::Link<ToNode, FromNode>`) | root |
| `kermanich-courier` | `kermanich-secrets` | `/run/kermanich/courier.sock` (`secrets::Request`) | see below |
| `kermanich-engine-postgres` | `kermanich-postgres` | `/run/kermanich/engines/postgres.sock` (`engine::Request`) | `kermanich` |
| OpenBao 2.7.4 | `openbao` | `/run/openbao/bao.sock` | `kermanich-secrets` |
| `kermanich-node` | root | – | – |

- In build 1 all of them are systemd units that always run. The core does not start engines itself.
- Every path can be changed by an environment variable, for tests: `KERMANICH_RUN` (default `/run/kermanich`), `KERMANICH_DATA` (default `/var/lib/kermanich`; the node uses `/var/lib/kermanich-node`), `KERMANICH_ETC` (default `/etc/kermanich`).
- `/etc/kermanich/installation.yaml`: `installation: laptop`, `cell: a1`, `node: {id: …, name: …}`.
- Logs go to standard error, one line each, never with a secret value.

## Secrets

- **The core never sees a value.** It sends `Generate` when a `Secret` with `generate` gets a new version, and passes `SetSecret` from a person straight through as `Store`.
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
- A stray found by `list` (owner mark of an object that does not know this handle) is removed through the engine as well: the core asks `next` for a copy of the object with `state: Retiring`, no `engine_state` and the stray's handle. The gate sees the call like any other.

## Copies and traffic

- The node makes the directory and IDs of copies from what it gets; it never invents a copy.
- Service addresses come from `100.112.0.0/14` and are given by the core when a `Service` with `ports` is created. They are stored in its status as `address` and never change.
- Names: `<service>.<namespace parts, innermost first>.<installation>.internal`, so `Service/shop` in `/shop/payments` is `shop.payments.shop.laptop.internal`. Search domain: the same without the service.
- Service addresses and names also work for programs on the machine itself, because engines run there.
- A copy gets traffic only while `CopyState.phase` is `Running` and `ready` is true. The core sends new `Services` when that changes, and on one machine the node may apply it to its own table at once.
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

## Status fields that others read

| Kind | Fields |
|---|---|
| `Service` | `address`, `version`, `copies`, `ready`, `names` (list) |
| `Job` | `lastRun`: `{id, state, startedAt, endedAt}` |
| `Config`, `Secret` | `version` |
| `Secret` | `holders`: how many copies that still exist were given any version of it. An engine locks an old login only at 0. When it is missing, the engine waits 5 minutes |
| `Volume` | `node`, `state` |

Every object has the condition `Ready`. When it is not `Yes`, its `text` is the sentence that `kermanich why` prints, and `fix` the next step.

## Prior art

Socket users from the kernel instead of a token: the same idea as `SO_PEERCRED` in systemd and Docker. "Remove from traffic, confirm, then stop": Kubernetes `1218fe6f`, `pkg/proxy`, leaves this open and programs need a sleep in `preStop`.
