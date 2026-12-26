#!/bin/sh
# Builds the file for a release from the last commit: dist/audeze-linux-x86_64.
# It happens in a container with an old system, for two reasons: the program then also
# runs on distributions with an older glibc, and holds no paths of this computer.
set -eu
cd "$(dirname "$(readlink -f "$0")")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
if ! grep -q "badge/release-v$version-" README.md; then
    echo "The release badge in README.md does not say v$version." >&2
    exit 1
fi
engine=$(command -v podman || command -v docker)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git archive HEAD | tar x -C "$work"
mkdir -p dist
# The volume keeps the compiler and libraries for the next time.
"$engine" run --rm -v audeze-linux-build:/root -v "$work:/work:ro" -v "$PWD/dist:/dist" \
    docker.io/library/ubuntu:22.04 sh -euc '
        export DEBIAN_FRONTEND=noninteractive CARGO_TARGET_DIR=/root/target
        apt-get update -qq
        apt-get install -y -qq curl ca-certificates gcc g++ pkg-config libfontconfig1-dev >/dev/null
        [ -x /root/.cargo/bin/rustup ] ||
            curl -sSf https://sh.rustup.rs | sh -s -- -y -q --profile minimal
        cd /work
        /root/.cargo/bin/cargo build --release --locked -p audeze-app
        install -m755 /root/target/release/audeze-app /dist/audeze-linux-x86_64
    '
ls -l dist/audeze-linux-x86_64
