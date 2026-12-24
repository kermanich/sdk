#!/bin/bash
# The libraries of all languages against `fake`. One whose language is not on this machine is named and left out.
# With STRICT=1 that is an error.
set -euo pipefail
cd "$(dirname "$0")"
out=$(mktemp -d); trap 'rm -rf "$out"' EXIT
has() { command -v "$1" > /dev/null && return; echo "left out: $2, because there is no $1"; [ -z "${STRICT:-}" ] || exit 1; return 1; }
if has cargo Rust; then (cd .. && cargo test -q --offline --locked -p kermanich-env); fi
if has node Node; then (cd node && node --test); fi
if has go Go; then (cd go && test -z "$(gofmt -l .)" && GOTOOLCHAIN=local GOFLAGS=-mod=mod go vet ./... && GOTOOLCHAIN=local go test -count=1 ./...); fi
if has javac Java; then
    find java/src -name '*.java' -print0 | xargs -0 javac --release 17 -Xlint:all -Werror -d "$out"
    java -cp "$out" io.github.kermanich.env.Talk "$PWD/fake"
fi
