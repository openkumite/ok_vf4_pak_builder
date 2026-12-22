#!/bin/sh
# Build the game's logic into logic/, which the builder puts in the pak. `--check`: say whether it is up to date.
set -e
cd "$(dirname "$0")"
game=vf4
# (what it is built from; shortcut: OpenKumite's SDK and ok_pak_common are not in it, add them once they have versions)
now=$(find game Cargo.toml Cargo.lock -type f ! -name .DS_Store | LC_ALL=C sort | tr '\n' '\0' | xargs -0 shasum -a 256 | shasum -a 256 | cut -d' ' -f1)
if [ "$1" = --check ]; then
    [ "$now" = "$(cat logic/source.sha256)" ] || { echo "logic/$game.wasm is older than its source: sh build_logic.sh" >&2; exit 1; }
    exit 0
fi
rustup target add wasm32-wasip1 >/dev/null 2>&1 || true
# (no path of this computer in what is published)
CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~" cargo build --locked --profile dist --target wasm32-wasip1 -p "${game}_pak"
cp "${CARGO_TARGET_DIR:-target}/wasm32-wasip1/dist/${game}_pak.wasm" "logic/$game.wasm"
echo "$now" > logic/source.sha256
