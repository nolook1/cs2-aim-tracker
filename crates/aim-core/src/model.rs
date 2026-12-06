//! Raw events pulled out of a demo. Everything the metrics need, nothing more.

use serde::{Deserialize, Serialize};

/// Steam ID 64 of a player. `0` means a bot or unknown player.
pub type SteamId = u64;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlayerInfo {
    pub steam_id: SteamId,
    pub name: String,
}

/// One bullet (or one shotgun blast) fired by a player.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Shot {
    pub tick: u32,
    pub shooter: SteamId,
    /// Weapon name without the `weapon_` prefix, e.g. `ak47`.
    pub weapon: String,
}

/// Damage dealt by one player to another.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Hit {
    pub tick: u32,
    pub attacker: SteamId,
    pub victim: SteamId,
    pub weapon: String,
    pub damage: i32,
    pub hitgroup: HitGroup,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Kill {
    pub tick: u32,
    pub attacker: SteamId,
    pub victim: SteamId,
    pub weapon: String,
    pub headshot: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum HitGroup {
    Generic,
    Head,
    Chest,
    Stomach,
    LeftArm,
    RightArm,
    LeftLeg,
    RightLeg,
    Neck,
    Gear,
}

impl HitGroup {
    pub fn from_id(id: i32) -> Self {
        match id {
            1 => Self::Head,
            2 => Self::Chest,
            3 => Self::Stomach,
            4 => Self::LeftArm,
            5 => Self::RightArm,
            6 => Self::LeftLeg,
            7 => Self::RightLeg,
            8 => Self::Neck,
            10 => Self::Gear,
            _ => Self::Generic,
        }
    }
}

/// All events of one demo, ready for analysis.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MatchData {
    pub map: String,
    pub tick_rate: f32,
    pub players: Vec<PlayerInfo>,
    pub shots: Vec<Shot>,
    pub hits: Vec<Hit>,
    pub kills: Vec<Kill>,
}

impl MatchData {
    pub fn player_name(&self, id: SteamId) -> Option<&str> {
        self.players
            .iter()
            .find(|p| p.steam_id == id)
            .map(|p| p.name.as_str())
    }
}

/// Strips `weapon_` and normalises a few aliases so shots and hits agree.
pub fn normalize_weapon(raw: &str) -> String {
    let w = raw.strip_prefix("weapon_").unwrap_or(raw);
    match w {
        "m4a1_silencer" | "m4a1_silencer_off" => "m4a1_s".into(),
        "usp_silencer" | "usp_silencer_off" => "usp_s".into(),
        other => other.to_string(),
    }
}

/// Guns we measure aim with. Knives, grenades, the taser, C4 and fire are left out.
pub fn is_gun(weapon: &str) -> bool {
    !(weapon.is_empty()
        || weapon.contains("knife")
        || weapon == "bayonet"
        || weapon == "taser"
        || weapon == "c4"
        || weapon == "world"
        || weapon == "inferno"
        || weapon.ends_with("grenade")
        || weapon == "flashbang"
        || weapon == "molotov"
        || weapon == "decoy")
}

/// Shotguns fire many pellets per shot, so per-bullet accuracy means little for them.
pub fn is_shotgun(weapon: &str) -> bool {
    matches!(weapon, "nova" | "xm1014" | "sawedoff" | "mag7")
}
