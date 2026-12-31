//! Virtua Fighter 4 Evolution's own rules, separate from the Tekken games': the fight (`fight`), the command
//! recognizer (`ctrl`), from the pack ok_vf4_converter writes (`data`). Pure: no drawing, no sound, no clock.

/// Most fighters in one match.
pub const MAX_PLAYERS: usize = 4;
pub mod arcade;
pub mod camera;
pub mod cloth;
pub mod command;
pub mod cpu;
pub mod ctrl;
pub mod data;
pub mod destruction;
pub mod drops;
pub mod face;
pub mod fight;
pub mod leaves;
pub mod lighting;
pub mod menu;
pub mod menu_animation;
pub mod pause;
pub mod rain;
pub mod secondary;
pub mod sound;
pub mod splash;
pub mod stage;
pub mod throws;
pub mod training;
pub mod training_files;
pub mod training_input;
pub mod training_record;
pub mod versus;
pub mod water;
pub mod wildlife;

use anyhow::{Context, Result};
use std::path::Path;

/// The pack's manifest (its game root's parent holds it; a folder given as the assets may hold it itself).
pub fn manifest(root: &Path) -> Result<serde_json::Value> {
    let at = [root.join("manifest.json"), root.join("../manifest.json")];
    let bytes = at.iter().find_map(|p| kumite_fs::read(p).ok()).context("the Virtua Fighter 4 pack has no manifest.json")?;
    serde_json::from_slice(&bytes).context("manifest.json: not JSON")
}

/// A fight's setup: fighters `dirs` (AKI, LAU, ...; the second in its 2P costume when both are the same) on stage
/// `code` (ARE, NYC, ...), from the pack's game root `root`.
pub fn setup(root: &Path, dirs: [&str; 2], code: &str) -> Result<fight::Setup> {
    setup_costumes(root, dirs, code, [0, usize::from(dirs[0] == dirs[1])])
}

/// Load the selected models together with their own face rigs and cloth.
pub fn setup_costumes(root: &Path, dirs: [&str; 2], code: &str, costumes: [usize; 2]) -> Result<fight::Setup> {
    let m = manifest(root)?;
    let common = data::Common::load(root)?;
    let a = data::Fighter::load(root, &m, &common, dirs[0], costumes[0])?;
    let b = data::Fighter::load(root, &m, &common, dirs[1], costumes[1])?;
    setup_of(root, &m, common, [a, b], code)
}

/// The setups of four fighters on stage `code`, from their loaded parts.
pub fn party_of(root: &Path, m: &serde_json::Value, common: data::Common, [a, b, c, d]: [data::Fighter; 4], code: &str) -> Result<fight::melee::Party> {
    let scripts = [&c, &d].map(|f| script(&common, f));
    Ok(fight::melee::Party::new(setup_of(root, m, common, [a, b], code)?, [c, d], scripts))
}

/// A fighter's commands with the jumps of its motions.
pub fn script(common: &data::Common, fighter: &data::Fighter) -> ctrl::Script {
    let mut script = ctrl::Script::new(&fighter.ctrl);
    script.jump_motions(common.moves.values().chain(fighter.moves.values()).filter_map(|m| m.air.map(|air| (m.id, air.land_frame))));
    script
}

/// The fight's setup from its loaded parts.
pub fn setup_of(root: &Path, m: &serde_json::Value, common: data::Common, [a, b]: [data::Fighter; 2], code: &str) -> Result<fight::Setup> {
    let floor_y = m["stages"].as_array().into_iter().flatten().find(|s| s["code"].as_str() == Some(code)).and_then(|s| s["floor_y"].as_f64()).context("no such stage in the pack")? as f32;
    let scripts = [&a, &b].map(|fighter| script(&common, fighter));
    let mut stage = fight::Stage::new(&common, code, floor_y);
    // (stages.json's ring kind: a pack without it has no breakable fences)
    let stages: Option<serde_json::Value> = kumite_fs::read(&root.join("gameplay/stages.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if let Some(record) = stages.as_ref().and_then(|v| v["stages"].as_array()?.iter().find(|x| x["code"].as_str() == Some(code))) {
        stage.breakable = record["ring"]["kind"] == "breakable_fence";
        stage.index = record["index"].as_u64().unwrap_or(0) as usize;
        stage.flights = record["flights"].as_array().into_iter().flatten().filter_map(|n| n.as_u64()).map(|n| n as usize).collect();
    } else {
        stage.breakable = false;
    }
    Ok(fight::Setup { cameras: camera::Cameras::load(root)?.into(), common: common.into(), fighters: [a.into(), b.into()], scripts: scripts.map(Into::into), stage: stage.into() })
}

/// Whether stage `code` (the pack's: ARE, NYC, TRA1, ...) draws its objects of display group `group` (vf4conv's
/// `extras.group`), as `disp_stage` 0x291420 does in a fight: per stage number its `put_normal_object` 0x292680
/// groups (jump table 0x557c80; -1 = all), and `disp_stage_fence` 0x291150's fence group drawn with
/// `put_fence_object` 0x2924a0. Some stages' groups hang on main_mode_no 0x43de50 = 3 and sub_mode_no 0x43de68 = 5
/// (or 4..6): so they are in Training FREE (PCSX2 states: 3 / 5; the command training's 3 / 9 is not a fight). The
/// four training rooms share one model and keep one ring each (TRA1 the glass walls of group 0, TRA2 the rail of
/// group 1). (The breakable fences, `disp_effect_fence` 0x267ad0, are effect models, not these groups.)
pub fn stage_draws(code: &str, group: u32) -> bool {
    let groups: &[u32] = match code {
        "ROM" => &[1, 3],
        "NYC" => &[0, 1, 2],
        "CAS" => &[0, 1, 2, 3],
        "SUI" => &[3, 4, 5],
        "YAM" => &[0, 1, 3, 4],
        "UMI" => &[0, 1],
        // (group 2 is what their water shows: the harbour upside down, the cave's depths. It has its own pass there)
        "HBR" | "CAV" => &[0, 1, 2],
        // shortcut: WAV's ring floor (group 3) is drawn into a texture by draw_render_tex 0x290f60 and shown from
        // there (a reflection pass kumite_render lacks); drawn as it is until that is ported
        "WAV" => &[0, 3, 4, 5],
        "BAN" => &[3, 4, 5],
        "TRA1" => &[0, 2, 5, 6],
        "TRA2" => &[1, 3, 5, 6],
        "TRA3" => &[3, 5, 6],
        "TRA4" => &[4, 5, 6],
        "DJO" => &[3],
        "GDN" | "NOH" => &[2],
        "ARE" => &[1, 2, 3],
        "VF1_03" => &[0],
        _ => return true,
    };
    groups.contains(&group)
}

#[cfg(test)]
mod tests {
    /// disp_stage's groups: TRA1 keeps its glass walls (0), its floor ring (2) and the room (5, 6), not the other
    /// training rings (1, 3, 4); a stage without a rule draws all.
    #[test]
    fn a_stage_draws_its_own_groups() {
        // (their water is group 2)
        assert!(super::stage_draws("HBR", 2) && super::stage_draws("CAV", 2) && !super::stage_draws("UMI", 2));
        assert_eq!((0..7).filter(|&g| super::stage_draws("TRA1", g)).collect::<Vec<_>>(), [0, 2, 5, 6]);
        assert!(super::stage_draws("VIP", 9));
    }
}

pub mod scenery;
