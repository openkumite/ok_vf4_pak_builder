//! Virtua Fighter 4 Evolution's pak builder: the game's logic (`game/`, built into `logic/vf4.wasm`) and the player's own disc, as
//! `ok_vf4_converter` reads it, become one pak.

use anyhow::{ensure, Result};
use ok_pak_common::builder::{Game, Input, Job, Kind, Out, Pak, PakBuilder, Renamed, Sources};
use ok_vf4_converter::pack;

const LOGIC: &[u8] = include_bytes!("../logic/vf4.wasm");
const MANIFEST: &str = include_str!("../logic/manifest.json");

const GAME: Game = Game {
    id: "vf4",
    name: "Virtua Fighter 4 Evolution",
    stage: Some("ALPHA"),
    inputs: &[Input {
        id: "vf4",
        name: "Virtua Fighter 4 Evolution",
        about: "PlayStation 2, USA (SLUS-20616).",
        choose: "Choose its disc image: the .cue (its .bin file beside it), .iso, .chd, or a .zip of it.",
        required: true,
        kind: Kind::Image,
        optional: &[],
    }],
};

pub struct Vf4;

impl PakBuilder for Vf4 {
    fn games(&self) -> &'static [Game] {
        &[GAME]
    }
    fn build(&self, game: &str, from: &Sources, job: &Job, out: &mut dyn Out) -> Result<()> {
        ensure!(game == GAME.id, "no game {game}");
        let disc = job.disc(from, GAME.id)?;
        let pak = Pak::new(MANIFEST, LOGIC, job, out)?;
        // (the manifest beside its assets is a copy of the one in them)
        let files = Renamed { to: &pak, name: &|path| path.strip_prefix("assets/").map(Into::into) };
        pack::convert_disc(&job.ctx(&files), disc)?;
        pak.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logic_and_its_manifest_make_a_pak_of_the_game() {
        let file = std::env::temp_dir().join(format!("ok_vf4_{}.pak", std::process::id()));
        let manifest: kumite_pak::Manifest = serde_json::from_str(MANIFEST).unwrap();
        let pak = kumite_pak::Writer::new(std::fs::File::create(&file).unwrap(), &manifest, LOGIC).unwrap();
        pak.finish().unwrap();
        let made = kumite_pak::Pak::open(std::fs::File::open(&file).unwrap()).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!((made.manifest().id.as_str(), made.manifest().name.as_str()), (GAME.id, GAME.name));
    }
}
