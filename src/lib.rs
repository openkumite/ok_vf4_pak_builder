//! Virtua Fighter 4 Evolution's pak builder: the game's logic (`game/`, built into `logic/vf4.wasm`) and the player's own disc, as
//! `ok_vf4_converter` reads it, become one pak.

use anyhow::{ensure, Result};
use ok_pak_common::builder::{Game, Input, InputKind, Job, OldSave, Out, Pak, PakBuilder, Renamed, Saves, Sources};
use ok_vf4_converter::pack;

const LOGIC: &[u8] = include_bytes!("../logic/vf4.wasm");

pub const GAME: Game = Game {
    id: "vf4",
    name: "Virtua Fighter 4 Evolution",
    // (the builder's: OpenKumite offers a pak its new logic only when they differ)
    version: env!("CARGO_PKG_VERSION"),
    data: 0,
    stage: Some("ALPHA"),
    inputs: &[Input {
        id: "vf4",
        name: "Virtua Fighter 4 Evolution",
        about: "PlayStation 2, USA (SLUS-20616).",
        choose: "Choose its disc image: the .cue (its .bin file beside it), .iso, .chd, or a .zip of it.",
        required: true,
        kind: InputKind::Image,
        types: &[],
        bytes: 2_600_000_000,
        optional: &[],
    }],
};

pub struct Vf4;

impl PakBuilder for Vf4 {
    fn games(&self) -> &'static [Game] {
        &[GAME]
    }
    fn logic(&self) -> &'static [u8] {
        LOGIC
    }
    fn build(&self, game: &str, from: &Sources, job: &Job, out: &mut dyn Out) -> Result<()> {
        ensure!(game == GAME.id, "no game {game}");
        let disc = job.disc(from, GAME.id)?;
        let pak = Pak::new(&GAME, LOGIC, job, out)?;
        // (the manifest beside its assets is a copy of the one in them)
        let files = Renamed { to: &pak, name: &|path| path.strip_prefix("assets/").map(Into::into) };
        pack::convert_disc(&job.ctx(&files), disc)?;
        pak.finish()
    }
    fn old_saves(&self, _: &str, _: &dyn Saves) -> Vec<OldSave> {
        vec![OldSave::json("records", "openkumite_save_vf4.json")]
    }
}
