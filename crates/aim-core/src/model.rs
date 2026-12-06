//! Raw events pulled out of a demo. Everything the metrics need, nothing more.

use serde::{Deserialize, Serialize};

/// Steam ID 64 of a player. `0` means a bot or unknown player.
pub type SteamId = u64;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlayerInfo {
    pub steam_id: SteamId,
    pub name: String,
    /// Team the player was on at the end of the match.
    #[serde(default)]
    pub team: Team,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Team {
    #[default]
    Unknown,
    T,
    Ct,
}

impl Team {
    pub fn from_num(n: i32) -> Self {
        match n {
            2 => Self::T,
            3 => Self::Ct,
            _ => Self::Unknown,
        }
    }
}

/// Final score of the match, by side at the end of the game.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Score {
    pub t: i32,
    pub ct: i32,
}

impl Score {
    pub fn for_team(&self, team: Team) -> Option<(i32, i32)> {
        match team {
            Team::T => Some((self.t, self.ct)),
            Team::Ct => Some((self.ct, self.t)),
            Team::Unknown => None,
        }
    }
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

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Kill {
    pub tick: u32,
    pub attacker: SteamId,
    pub victim: SteamId,
    pub weapon: String,
    pub headshot: bool,
    /// Bullet went through a wall or object first.
    pub wallbang: bool,
    pub through_smoke: bool,
    /// Sniper kill without scoping in.
    pub noscope: bool,
    /// Killer was flashed.
    pub attacker_blind: bool,
    pub attacker_in_air: bool,
    /// Map callouts (e.g. "BombsiteA") where the victim and killer were.
    pub victim_place: String,
    pub attacker_place: String,
    /// Player who got the assist, 0 if none.
    #[serde(default)]
    pub assister: SteamId,
    /// The assist was for flashing the victim.
    #[serde(default)]
    pub flash_assist: bool,
    /// Grenades the victim was still carrying.
    #[serde(default)]
    pub victim_nades: u8,
}

/// A player being flashed.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Blind {
    pub tick: u32,
    pub victim: SteamId,
    pub seconds: f32,
    /// Who threw the flash, 0 if unknown.
    #[serde(default)]
    pub attacker: SteamId,
}

/// Damage from anything that isn't a gun (grenades, fire, knife, Zeus).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OtherHit {
    pub tick: u32,
    pub attacker: SteamId,
    pub victim: SteamId,
    pub weapon: String,
    pub damage: i32,
}

/// One round, from the end of freeze time until the round is over.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Round {
    pub start_tick: u32,
    pub end_tick: u32,
    pub winner: Team,
}

/// Where a living player was and where they were looking on one tick.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct PlayerState {
    pub id: SteamId,
    pub team: Team,
    /// Feet position in game units (1 unit ≈ 2.5 cm).
    pub pos: [f32; 3],
    /// Up/down view angle in degrees, negative is up.
    pub pitch: f32,
    /// Left/right view angle in degrees.
    pub yaw: f32,
    pub on_ground: bool,
    /// 0 standing, 1 fully crouched.
    pub duck: f32,
    /// Player slot (controller entity index - 1), used by `spotted_by`.
    pub slot: u8,
    /// Bit `n` is set when the player in slot `n` can see this player
    /// (the game's own line-of-sight check, the same one the radar uses).
    pub spotted_by: u64,
    /// Health, 0 to 100.
    #[serde(default)]
    pub health: u8,
    /// Value of everything the player carries, in $.
    #[serde(default)]
    pub equip: u16,
}

impl PlayerState {
    /// Can `other` see this player?
    pub fn seen_by(&self, other: &PlayerState) -> bool {
        other.slot < 64 && self.spotted_by & (1u64 << other.slot) != 0
    }

    /// Eye (and roughly head) position.
    pub fn eye(&self) -> [f32; 3] {
        [
            self.pos[0],
            self.pos[1],
            self.pos[2] + 64.0 - 18.0 * self.duck,
        ]
    }
}

/// Kind of grenade.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum NadeKind {
    Smoke,
    Fire,
    Flash,
    He,
}

/// A grenade going off, for the replay. `end_tick` is when a smoke or fire
/// went away (same as `tick` for flashes and HEs).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Nade {
    pub tick: u32,
    pub end_tick: u32,
    pub kind: NadeKind,
    pub pos: [f32; 3],
    /// Steam ID of the thrower, 0 if unknown.
    pub thrower: SteamId,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum BombKind {
    Planted,
    Defused,
    Exploded,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BombEvent {
    pub tick: u32,
    pub kind: BombKind,
    /// Where it happened (the planter's or defuser's position), if known.
    pub pos: Option<[f32; 3]>,
}

/// All living players on one tick of a live round.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Frame {
    pub tick: u32,
    pub players: Vec<PlayerState>,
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
    pub score: Option<Score>,
    pub players: Vec<PlayerInfo>,
    pub shots: Vec<Shot>,
    pub hits: Vec<Hit>,
    pub kills: Vec<Kill>,
    pub blinds: Vec<Blind>,
    pub rounds: Vec<Round>,
    #[serde(default)]
    pub other_hits: Vec<OtherHit>,
    #[serde(default)]
    pub nades: Vec<Nade>,
    #[serde(default)]
    pub bomb: Vec<BombEvent>,
    /// Player positions and view angles for every tick of every live round.
    /// Shared so filtered copies of a match (e.g. one side only) are cheap.
    #[serde(skip)]
    pub frames: std::sync::Arc<Vec<Frame>>,
}

impl MatchData {
    /// A copy with only events inside the given tick ranges (frames are shared).
    pub fn only_ticks(&self, ranges: &[(u32, u32)]) -> MatchData {
        let keep = |t: u32| ranges.iter().any(|&(a, b)| t >= a && t <= b);
        MatchData {
            map: self.map.clone(),
            tick_rate: self.tick_rate,
            score: self.score,
            players: self.players.clone(),
            shots: self
                .shots
                .iter()
                .filter(|x| keep(x.tick))
                .cloned()
                .collect(),
            hits: self.hits.iter().filter(|x| keep(x.tick)).cloned().collect(),
            kills: self
                .kills
                .iter()
                .filter(|x| keep(x.tick))
                .cloned()
                .collect(),
            blinds: self
                .blinds
                .iter()
                .filter(|x| keep(x.tick))
                .cloned()
                .collect(),
            rounds: self
                .rounds
                .iter()
                .filter(|r| keep(r.start_tick))
                .cloned()
                .collect(),
            other_hits: self.other_hits.iter().filter(|x| keep(x.tick)).cloned().collect(),
            nades: self.nades.iter().filter(|x| keep(x.tick)).cloned().collect(),
            bomb: self.bomb.iter().filter(|x| keep(x.tick)).cloned().collect(),
            frames: self.frames.clone(),
        }
    }

    /// Which side a player was on in each round: `(round, team)`.
    pub fn side_in_round(&self, id: SteamId, round: &Round) -> Option<Team> {
        let start = self.frames.partition_point(|f| f.tick < round.start_tick);
        self.frames[start..]
            .iter()
            .take_while(|f| f.tick <= round.end_tick)
            .find_map(|f| f.players.iter().find(|p| p.id == id).map(|p| p.team))
            .filter(|t| *t != Team::Unknown)
    }

    /// The frame for `tick`, or the closest earlier one if it's at most a few ticks old.
    pub fn frame_at(&self, tick: u32) -> Option<&Frame> {
        let i = self.frames.partition_point(|f| f.tick <= tick);
        let f = self.frames.get(i.checked_sub(1)?)?;
        (tick - f.tick <= 4).then_some(f)
    }

    pub fn state_at(&self, tick: u32, id: SteamId) -> Option<&PlayerState> {
        self.frame_at(tick)?.players.iter().find(|p| p.id == id)
    }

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
