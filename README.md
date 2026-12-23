# ok_vf4_pak_builder

Makes Virtua Fighter 4 Evolution's game pak for [OpenKumite](https://github.com/openkumite/openkumite) from your own disc.

[Download `vf4.builder`](https://github.com/openkumite/ok_vf4_pak_builder/releases/latest) and add it in OpenKumite (GAME DATA, GAME PAKS, ADD A PAK OR BUILDER), then choose your disc. Or make the pak from source:

```sh
sh build_logic.sh
cargo run --release -- vf4 vf4.pak --vf4 "/path/to/Virtua Fighter 4 Evolution.cue"
```

Open the pak with `openkumite vf4.pak`, or add it in the launcher. It holds data from your disc: keep it for your own use.

- `docs/`: [how to play](docs/playing.md) and how the logic is built
- `game/`: the game's logic (rules, menus, modes, picture)
- `build_logic.sh`: builds the logic as WASM into `logic/` (not in git), which goes into the pak
- `src/`: the pak builder. [ok_vf4_converter](https://github.com/openkumite/ok_vf4_converter) reads the disc

`sh check.sh` runs every check.
