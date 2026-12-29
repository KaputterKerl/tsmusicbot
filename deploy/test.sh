#!/usr/bin/env bash
# Lints and tests in the build container, which has the libopus headers.
set -euo pipefail
cd "$(dirname "$0")/.."
podman run --rm --security-opt label=disable -v "$PWD":/src -w /src \
    -v tsmusicbot-cargo:/usr/local/cargo/registry docker.io/library/rust:trixie \
    sh -c 'apt-get update -qq && apt-get install -y -qq cmake pkg-config libopus-dev >/dev/null &&
           rustup component add clippy >/dev/null 2>&1 &&
           cargo clippy --locked --all-targets --target-dir target/container -- -D warnings &&
           cargo test --locked --target-dir target/container'
