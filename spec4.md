# sdk, build 4: many nodes, one truth

Status: built, 2026-12-20. Section 10 says where the messages differ from this text. What is missing is listed in `CUT4.md` of `core` and `node`.

Protocol details are those of [`node.md`](https://github.com/kermanich/design/blob/main/base-resources/node.md) and [`node-network.md`](https://github.com/kermanich/design/blob/main/base-resources/node-network.md), section 6 of each.

## 1. Scope

**In:** joining, lists as changes against a revision, leader terms, the node-to-node protocol, the network state of a node, definitions for the new kinds, identity messages, roles on the client API, the simulator for many machines.
**Out:** links between cells, `exits`, cloud node classes.

## 2. New definitions

`Node` (a record, never in Git), `NodeGroup`, `NodeNetwork`, `StatefulService`, `NodeService`, `NetworkPolicy`, `Domain`, `Identity`, `HostAccessGrant`, `Role`, `Grant`.

## 3. Node protocol, version 2

Version 1 sent every assignment in full after each reconnect. That does not work for many nodes, so version 2 changes three things:

| Change | Rule |
|---|---|
| Two connections | a small one for control, one for bulk. A large transfer never delays a `Stop` |
| Lists as changes | `Change{list, from, to, entries}`. If `from` does not match, the node asks for the whole list. Every hour both sides compare a checksum |
| Term and history | every message carries the leader's term and the store's history number. A node refuses an older term. A new history number means "restored from a backup": the node keeps everything and reports what it runs |

Unchanged: a copy is stopped only by an explicit `Stop`; the node writes to disk, acts, then confirms; unknown fields are refused and never ignored. The pulse comes every 5 s.

**Joining**
```proto
service Join {
  rpc Begin(BeginRequest) returns (Challenge);     // token or known TPM key, new node key, facts
  rpc Finish(FinishRequest) returns (Pending);     // answer to the challenge
  rpc Await(AwaitRequest) returns (Accepted);      // after a person has compared the fingerprint
}
```
A token has one use, 15 minutes, one node name, and contains the fingerprint of the core's key. A second use blocks the name and raises an alert.

## 4. Network state

What a node must allow and translate, as meaning and not as rules:

```proto
message NetworkState {
  repeated Peer peers = 1;             // node, public key, address, ranges
  repeated FarCopy copies = 2;         // address, workload number
  repeated VirtualService services = 3;// address, ports, protocol, weights, copies
  repeated Allow allows = 4;           // from workload, to workload, port, protocol, source line
  repeated NameEntry names = 5;
  uint32 packet_size = 6;  string revision = 7;
}
trait Datapath { load, read, counters, events, explain }
```

An `Allow` names the file and line that gave permission, so that `explain` can show it. An empty state is refused unless it says `on_purpose`.

## 5. Node to node

One connection from each node to each node that it sends to, port 14620 inside the tunnel, one message a second: which copies are ready, stopping or gone. Also `ConfirmNoMore{copy}` before a stop, and `DoYouSee{node}` for the question of whether a node is lost.

## 6. Identity

`Identity.Certificate(csr)` and `Identity.Token(audience)` go from the node to the courier, which checks the placement before OpenBao signs. OpenBao accepts requests with no SPIFFE name or with two, so the courier itself insists on exactly one, the right one. Names and lifetimes are those of [`identity.md`](https://github.com/kermanich/design/blob/main/base-resources/identity.md).

## 7. Simulator

Up to 500 nodes and five store members in one process: cut links in one direction only, slow links, frozen machines, machines that return with old disks, leaders that do not know they were replaced. Checks after each run, in addition to build 1:
- never two writers on one volume
- no copy stopped without an order
- no node declared lost that a neighbour saw
- every history of the store is linearizable

## 8. Prior art

The protocol rules were checked against Kubernetes, Cilium, WireGuard and nftables in section 11 of both designs. **Read again before coding:** Kubernetes `1218fe6f`, `client-go/tools/cache/reflector.go`, for how a list and a stream of changes fit together, and openraft's own simulated tests. Record file and commit here.

## 9. Done when

10,000 seeds run without a violation, and each rule above, switched off once, is detected.

**Order:** hours 0–2, one agent, then frozen. **Cut first:** checksums every hour, roles finer than four. **Never cut:** terms, explicit stop, the simulator checks. Size: 4,000–5,000 lines including tests *(estimate)*.

## 10. As built

- **The messages are Rust types in CBOR** (`crates/proto/src/{node,cluster,secrets,client}.rs`), as in the builds before. The proto listings above give their meaning.
- **Joining is one message that may be repeated**, over TLS 1.3 with the keys of both sides. The handshake proves the node's key, so there is no challenge of our own.
- **Every connection uses keys instead of a certificate authority** (`crates/proto/src/tls.rs`). Who may connect is the list of nodes and members in the store.
- **Lists of the network are sent whole** when something in them changed, not as entries. At 3 machines this is nothing; at thousands it has to change. Assignments are sent one by one, as before.
- **The checksum every hour** is not built.
- **Roles** are four and live in `crates/proto/src/cluster.rs`. `Role`, `Grant`, `NodeGroup`, `NodeNetwork` and `HostAccessGrant` have no definition for files yet.
- **Identity:** `Request::Certificate{copy, node, csr}` and `Request::Token{copy, node, audience}` to the courier.
- **The simulator** for the store is in `core/crates/store/src/sim`, the one for many nodes in `core/crates/control/src/tests/cluster.rs`. Links cut in one direction exist for the store only.
- **Seeds:** more than 30,000 of the store, of which 10,000 with five members, each 30 s long. No violation.
