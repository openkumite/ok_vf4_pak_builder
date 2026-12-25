//! The game's logic, which goes in the pak: `build_logic.sh` makes it when there is none yet.
use std::{env, path::Path, process::Command};

fn main() {
    println!("cargo::rerun-if-changed=logic/vf4.wasm");
    if Path::new("logic/vf4.wasm").exists() {
        return;
    }
    // (in a target folder of its own: cargo holds the lock of the one it builds in)
    let target = Path::new(&env::var_os("OUT_DIR").unwrap_or_default()).join("logic");
    let made = Command::new("sh").arg("build_logic.sh").env("CARGO_TARGET_DIR", target).status();
    assert!(made.is_ok_and(|s| s.success()), "build_logic.sh failed: it needs sh and `rustup target add wasm32-wasip1`");
}
