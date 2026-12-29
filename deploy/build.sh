#!/usr/bin/env bash
# Builds the release binary against the runtime's glibc into target/deploy/.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p target/deploy
podman run --rm --security-opt label=disable -v "$PWD":/src -w /src \
    -v tsmusicbot-cargo:/usr/local/cargo/registry docker.io/library/rust:trixie \
    sh -c 'apt-get update -qq && apt-get install -y -qq cmake pkg-config libopus-dev >/dev/null &&
           cargo build --release --locked --target-dir target/container &&
           rm -rf target/container/release/build/tsmusicbot target/container/release/deps/tsmusicbot-* &&
           cargo test --release --locked --no-run --target-dir target/container &&
           cp "$(find target/container/release -type f -executable -name "tsmusicbot-*" | head -1)" target/container/testbin'
cp target/container/release/tsmusicbot deploy/Dockerfile target/deploy/
