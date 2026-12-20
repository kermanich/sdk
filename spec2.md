# sdk, build 2: operations, workflows, signatures, health

Status: built in the night to 2026-12-20. What differs from this text is in section 10; what is open is in `core/CUT2.md`.

## 1. Scope

**In:** messages and definitions for operations, workflows, promotion, version splits, the health question, signed approval, plan exchange between installations, and the state repository.
**Out:** roles and people's accounts (4), loadable hooks (3).

## 2. Operations

```proto
message Operation {
  string id = 1;  string object_id = 2;  string name = 3;  bytes input = 4;
  Asked by = 5;                      // person, commit, workflow run or controller, with reason
  repeated PlanLine plan = 6;  bytes plan_hash = 7;
  Phase phase = 8;                   // PLANNED, WAITS_FOR_PERSON, RUNNING, DONE, FAILED, UNKNOWN, CANCELLED
  repeated Step steps = 9;  Result result = 10;
  string expires = 11;               // for claims
}
```
- One at a time per object, in the order they were asked. A claim (pause, freeze) does not block others but is respected by them.
- `UNKNOWN` is a real end state: it stays visible until a person decides.

## 3. Workflow definition

```yaml
kind: Workflow
name: release-shop
spec:
  inputs: {version: {type: commit}}
  steps:
    - {id: canary, raisePin: {group: canary, to: $version}}
    - {id: watch,  after: [canary], check: {health: group/canary, for: 30m}, deadline: 2h}
    - {id: rest,   after: [watch], forEach: {groups: [eu, us], atOnce: 1}, raisePin: {to: $version}, onFailure: stop}
```

| Step | Does |
|---|---|
| `raisePin` | opens a pull request or commits, by the target's policy |
| `operation` | runs a typed operation and waits for it |
| `check` | asks the health question for a time |
| `wait`, `ask` | waits for a time, or for a person |
| `run` | runs a `Job` |
| `call`, `forEach` | another workflow; a group with a limit |

Every step needs a `deadline`; without one the definition is refused. `$name` inserts a typed input or the result of an earlier step. There are no other expressions. At most 200 steps after `forEach` is expanded, and calls go four levels deep.

A `Service` rollout uses the same run format with built-in steps `split`, `hold`, `check` and `watch`.

## 4. The health question

One question for rollouts, upgrades and alerts. Request, answer and the meaning of each state are those of [`telemetry.md`](https://github.com/kermanich/design/blob/main/base-resources/telemetry.md) section 6:

`failed`, `no_data`, `stale`, `partial`, `value`, tested in this order.

**Only `value` within its limit lets a rollout go on.** `partial` can fail a version but never pass it. Every answer names its source, its newest sample and how many copies reported.

## 5. Signed approval

What is signed, as deterministic CBOR:

```
purpose "kermanich-approval-2" | installation fingerprint | operation ID | plan hash |
list of {object ID, namespace path, kind, name, what is lost} | not before | not after (at most 24 h)
```

- Signature format: SSH signatures (`SSHSIG`) with the namespace `kermanich-approval`, made by `ssh-keygen -Y sign`. Security keys (`sk-ssh-ed25519`) show that a person touched them. Passkeys in a browser come with the console.
- The root configuration lists approvers with public key, allowed namespaces, and `hardware: true`. A plain key is accepted only if the entry says `hardware: false`, and the plan shows "signed with a software key".
- **The signer's computer shows the list itself**, decoded from the signed bytes, and not a text sent by the server.
- A signature is used once. Another plan hash makes it worthless.
- Adding an approver needs two signatures, or one where only one approver for `/` exists. Removing one that may approve for `/` needs the same, otherwise one person removes the others first and then adds whom they like. Two approvers of whom one has lost the key can therefore change nothing: have three.
- The namespace is the path at the time of signing. After a move, only somebody who may approve in the new path **and** in every earlier path of that namespace may sign. A move is an ordinary commit, and it must not choose the signer.

## 6. State repository

One branch per installation, written by that installation only, and one per run, written by its home only. Files are canonical YAML. Commits carry an SSH signature of the installation's key.

```
installation/eu-dev:   status.yaml      running versions, health, last applied commits
                       results/<run>/<step>.yaml
run/01k9…:             run.yaml         definition, inputs, home, current step, requests
```

- Behind `trait Exchange { read, write_if_unchanged, changes }`, so that object storage can replace Git later.
- A request has a number that only rises. A result names the number it answers.
- No answer means unknown. Files never contain heartbeats, logs or secrets.

## 7. New in the protocols

- **Node:** `Services` carries weights per version. `CallStats` reports per service and version: requests, errors, time, every 5 s on the live path.
- **Engine:** `Health` becomes required; `Plan` may return `two_versions: true` for types that can run two side by side.
- **Simulator:** several installations, a simulated Git host with refused pushes, limits and delays, and bad versions of five kinds: never starts, crashes later, errors, slow, silent.

## 8. Prior art read

| Source | Take | Do differently |
|---|---|---|
| [`PROTOCOL.sshsig`](https://github.com/openssh/openssh-portable/blob/master/PROTOCOL.sshsig) in OpenSSH | namespaces, so that a signature for one purpose is useless for another | – |
| OpenTofu `1e91994`: `tfplugin6.10.proto`, `PlanAction` and `InvokeAction` | actions are planned before they run | an operation is stored and can be resumed |
| Our prototype: `rollout.rs`, and the table in [`LESSONS.md`](https://github.com/kermanich/design/blob/main/LESSONS.md) section 7 | every rule whose absence caused damage | – |

| Argo Rollouts `0c1c2cd9`: `analysis/analysis.go:623-733` | four outcomes of a measurement, and `Inconclusive` as one of its own | there, an analysis that is stopped before its first measurement counts as `Successful`, and five errors in a row count as a failure. Here, no number is never good and never bad: it waits, and then a person is asked |
| Temporal documentation `dddd1f24`: `docs/encyclopedia/workflow/workflow-definition.mdx:198-269`, `docs/develop/go/workflows/versioning.mdx` | what ran already is not run again; its recorded result is used | there, changed code breaks running workflows on replay. Here, a run stores its whole definition when it starts, and a newer definition is for the next run only |

The two files of Temporal and Argo Rollouts were read after the code was written, and nothing had to change.

## 9. Tests

- Each of the seven missing-rule cases in `LESSONS.md` section 7 is switched off once and must be detected.
- A signature for another object, plan, installation, purpose or time is refused. One flipped bit is refused.
- Old build 1 messages are still understood.

**Order:** hours 0–2, one agent, then frozen. **Cut first:** `call`, `forEach` with more than one at once. **Never cut:** the signed content, the five health states, deadlines. Size: 3,000–4,000 lines *(estimate)*.

## 10. Decided while building

| Text above | What the contract does | Why |
|---|---|---|
| `CallStats` on the live path | `FromNode::Numbers` every 5 s, counters that only rise, with the time since when they count | a lost message loses nothing |
| a missing number | `Measured::Missing` with a reason, different from a known 0 | 0 errors of 0 requests is not health |
| – | an error is HTTP 5xx, a reset, a timeout, or a gRPC status that means a fault of the server, and the last only for calls that are gRPC | a proxy for both kinds counted every plain answer as `UNKNOWN`, found on the first real VMs |
| one branch per run | one branch per run *and* installation | see `core/spec2.md`, section 12 |
