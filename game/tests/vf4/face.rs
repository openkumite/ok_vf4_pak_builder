#![allow(clippy::unwrap_used, clippy::panic)]
use glam::Mat4;
#[test]
fn facial_nodes_match_ps2_captures() {
    let Some(root) = std::env::var_os("OK_VF4_ASSETS") else { return };
    let root = std::path::Path::new(&root);
    let fixture: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_facial_animation.json")).unwrap();
    for row in fixture["poses"].as_array().unwrap() {
        let code = row["character"].as_str().unwrap();
        let setup = vf4_pak::rules::setup(root, [code, "LAU"], "ARE").unwrap();
        let rig = vf4_pak::rules::face::Rig::load(root, setup.fighters[0].char_id, 0).unwrap();
        let id = row["face_motion"].as_u64().unwrap() as u32;
        let name = setup.name_of(0, id).unwrap();
        let (motion, _) = setup.motion(0, name).unwrap();
        let frame = row["frame"].as_f64().unwrap() as f32;
        let got = rig.nodes(&motion.ch, frame);
        for (i, expected) in row["nodes"].as_array().unwrap().iter().enumerate() {
            let expected = Mat4::from_cols_array(&std::array::from_fn(|k| expected[k].as_f64().unwrap() as f32));
            let error = got[i].to_cols_array().iter().zip(expected.to_cols_array()).map(|(a, b)| (a - b).abs()).fold(0.0_f32, f32::max);
            assert!(error < 0.0001, "{code} {name} frame {frame}, node {i}: error {error}; got {:?}, expected {:?}", got[i], expected);
        }
    }
}
/// An entrance starts from the still face, whose parts lie where the head's own face does.
#[test]
fn pais_talking_face_sits_on_the_head() {
    let Some(root) = std::env::var_os("OK_VF4_ASSETS") else { return };
    let root = std::path::Path::new(&root);
    let setup = vf4_pak::rules::setup(root, ["PAI", "LAU"], "ARE").unwrap();
    for costume in 0..2 {
        let rig = vf4_pak::rules::face::Rig::load(root, setup.fighters[0].char_id, costume).unwrap();
        for entrance in ["PAI_TOJYO_A", "PAI_TOJYO_B", "PAI_TOJYO_C"] {
            let id = setup.info(0, entrance).unwrap().face_motion.unwrap();
            let (motion, _) = setup.motion(0, setup.name_of(0, id).unwrap()).unwrap();
            let deltas = rig.deltas(&motion.ch, 1.0);
            for part in ["n_miken", "n_mayu2_r", "n_mayu2_l", "n_lip1_r", "n_lip1_l", "n_ago", "n_kubi"] {
                let off = deltas[rig.slot(part).unwrap()].length();
                // The seam with the head's own skin, which moves with the neck, must not open.
                assert!(part != "n_kubi" || off < 1e-6, "{entrance}: the neck is {off} m off the head");
                assert!(off < 0.005, "{entrance}, costume {costume}: {part} is {off} m off the head");
            }
        }
    }
}
