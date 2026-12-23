#!/bin/sh
# Every check of this project.
set -e
cd "$(dirname "$0")"
cargo fmt --check -p ok_vf4_pak_builder -p vf4_pak
sh build_logic.sh
cargo clippy --workspace --all-targets --release -- -D warnings
cargo test --workspace --release
