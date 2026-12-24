# kermanich sdk

What all parts of kermanich share: types, the file format, the protocols between programs, a simulator and conformance tests.

Part of [kermanich](https://github.com/kermanich), one control plane for a cluster and the cloud around it. **Early work: not ready for production.**

| Crate folder | What it holds |
|---|---|
| `crates/model`, `crates/types` | the type system and the built-in types, such as `Service` and `Job` |
| `crates/file` | reading and writing the YAML files, with errors that name the line |
| `crates/proto` | messages between core, node, courier and engines, and their versions |
| `crates/sign` | keys and signatures |
| `crates/gate` | stands between restic and the bucket with the backups of volumes: `core/spec16-volume-backup.md` |
| `crates/env`, `env` | libraries that give a test an environment of its own, in Rust, Node, Go and Java: [`env/README.md`](env/README.md) |
| `crates/sim`, `crates/conform` | the simulator, and the tests that every implementation has to pass |

The rules that types can't express are in [`CONTRACT.md`](CONTRACT.md).

## Build and test

```sh
cargo test --workspace
```

## Specs

[`spec1.md`](spec1.md) the thin whole · [`spec2.md`](spec2.md) safe change · [`spec3.md`](spec3.md) AWS · [`spec4.md`](spec4.md) many machines. Numbers count steps of the whole system.

## Licence

Apache-2.0, see [`LICENSE`](LICENSE).
