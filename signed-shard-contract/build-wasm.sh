#!/usr/bin/env bash
# Rebuilds signed_shard_contract.wasm reproducibly and prints its code hash.
#
#   ./build-wasm.sh          rebuild and overwrite the committed wasm
#   ./build-wasm.sh --check  rebuild and fail if it differs from the committed wasm
#
# Runs inside the flake's dev shell so the toolchain is the one pinned in
# flake.lock. Changing the wasm changes every shard's contract key.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(dirname "$here")"
committed="$here/signed_shard_contract.wasm"

check=0
case "${1:-}" in
  "") ;;
  --check) check=1 ;;
  *) echo "usage: $0 [--check]" >&2; exit 2 ;;
esac

if [ -z "${SIGNED_SHARD_WASM_IN_NIX:-}" ]; then
  exec nix develop "$root" --command env SIGNED_SHARD_WASM_IN_NIX=1 "$0" "$@"
fi

target="$root/target/signed-shard-wasm"
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
sysroot="$(rustc --print sysroot)"

echo "toolchain: $(rustc -V)" >&2

# Source paths end up in panic messages; remap them so the output does not
# depend on where the repo, the cargo registry or the toolchain live.
# The release profile strips debuginfo; force it in case the environment
# overrides it (nixpkgs' cargoBuildHook sets CARGO_PROFILE_RELEASE_STRIP=false).
env -u CARGO_ENCODED_RUSTFLAGS -u CARGO_BUILD_RUSTFLAGS -u CARGO_BUILD_TARGET \
  CARGO_TARGET_DIR="$target" \
  CARGO_PROFILE_RELEASE_STRIP=debuginfo \
  RUSTFLAGS="--remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$root=/src --remap-path-prefix=$sysroot=/rust-sysroot" \
  cargo build --locked --release --target wasm32-unknown-unknown \
    --package signed-shard-contract

built="$target/wasm32-unknown-unknown/release/signed_shard_contract.wasm"

if grep -q '\.debug_' "$built"; then
  echo "error: $built contains .debug_* sections; nodes reject it" >&2
  exit 1
fi

if [ "$check" = 1 ]; then
  if ! cmp -s "$built" "$committed"; then
    echo "error: rebuilt wasm differs from committed $committed" >&2
    exit 1
  fi
  echo "committed wasm matches rebuild" >&2
else
  cp "$built" "$committed"
fi

cargo run --locked --quiet --package signed-shard-contract \
  --features publisher --example code-hash
