//! What the game keeps for the player.
use crate::rules as vf4;
use serde::{Deserialize, Serialize};

/// (the names it had in the engine's own save: what a player has there is read once more)
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// Evolution's per-player, per-character VS personal records.
    pub vf4: vf4::versus::Records,
    /// Command Training clears and fastest full-list time, keyed by CMTR bank.
    pub vf4_command: std::collections::BTreeMap<String, vf4::command::Record>,
    pub vf4_actions: Vec<vf4::training_files::ActionFile>,
    /// Online: the nickname and the server used last.
    pub online_name: String,
    pub online_server: String,
}

impl Saved {
    pub fn load() -> Self {
        kumite_sdk::saved("records").and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn save(&self) -> bool {
        serde_json::to_vec(self).is_ok_and(|b| kumite_sdk::save("records", &b))
    }
}

#[test]
fn records_of_the_engines_own_save_are_read() {
    let mut old = Saved::default();
    old.vf4_command.insert("aki".into(), vf4::command::Record { cleared: [32, 34].into(), best_frames: Some(3600) });
    let mut whole = serde_json::to_value(&old).unwrap();
    whole["difficulty"] = 1.into();
    assert_eq!(serde_json::from_value::<Saved>(whole).unwrap(), old);
    assert_eq!(serde_json::from_str::<Saved>("{}").unwrap(), Saved::default());
}
