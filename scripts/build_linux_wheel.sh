#!/usr/bin/env bash
# Builds the Linux wheel of NormNorm in a container whose glibc is old enough for Ubuntu 22.04 (glibc 2.35) and later:
# Debian 11 has 2.31. Needs Docker and a network (the image and the Rust toolchain in it are fetched on the first run).
#
#   scripts/build_linux_wheel.sh            # dist/normnorm-<version>-py3-none-manylinux_2_31_x86_64.whl
#
# Nothing is installed on the host; the build runs on a copy of the sources, so no target/ of the host is touched.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
image="${NORMNORM_BUILD_IMAGE:-rust:1-bullseye}"

docker run --rm \
  -v "$root":/src:ro \
  -v "$root/dist":/out \
  -e CARGO_TARGET_DIR=/tmp/target \
  "$image" bash -ec '
    cp -r /src /build && cd /build
    cargo build --release -p normnorm-ffi
    cargo test --release -p normnorm-ffi
    python3 tools/build_wheel.py --lib /tmp/target/release/libnormnorm_ffi.so --platform manylinux_2_31_x86_64 --out /out
  '
ls -l "$root"/dist/*.whl
