#!/usr/bin/env bash
# Builds crates/flatshade-wasm and writes the wasm-bindgen output to packages/flatshade-gl/wasm-pkg,
# which the page loads. Needs rustup with the wasm32-unknown-unknown toolchain and the wasm-bindgen
# command line tool of exactly the version the crate pins (see crates/flatshade-wasm/Cargo.toml).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
root="$(cd "$here/../.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
build_dir="${CARGO_TARGET_DIR:-$root/target}"

cd "$root"
cargo build -p flatshade-wasm --target wasm32-unknown-unknown --release --locked
rm -rf "$here/wasm-pkg"
wasm-bindgen --target web --out-dir "$here/wasm-pkg" "$build_dir/wasm32-unknown-unknown/release/flatshade_wasm.wasm"
echo "wrote $here/wasm-pkg"
