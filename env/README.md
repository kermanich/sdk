# Environments for tests

One library for each language. A test takes an environment from a pool, has it for itself alone, and gives it back at the end, also when it was killed.

| | Rust | Node, TypeScript | Go | Java |
|---|---|---|---|---|
| Folder | `../crates/env` | `node` | `go` | `java` |
| Take | `take("shop")?` | `await take("shop")` | `env.Take(ctx, "shop", env.Options{})` | `Env.take("shop")` |
| At the end | when it is dropped | `await using`, `give()` | `defer e.Give()` | `try (…)` |

All have `patch`, `address`, `secret`, `logs`, `reset` and `give`, with the same codes of errors. They need the program `kermanich` and nothing else. In none of them is a word of TLS, sign-in or retry: they write lines of JSON to `kermanich env serve`.

- `talk.jsonl` holds questions and answers. The program and all libraries are tested against this one file, so they mean the same.
- `fake` answers what the file says. Use it for a library in another language.
- `./test.sh` runs all four.

They are not published at crates.io, npm or Maven Central yet **(planned)**. Until then take the folder.
