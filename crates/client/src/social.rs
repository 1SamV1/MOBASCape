//! Cache-native expression: emotes and pings.
//!
//! Emotes are one-shot OSRS emote animations from the cache's classic frame
//! archive. Pings are standardized strategic pings with a cache sprite icon
//! and a cache fanfare. The two channels are deliberately separate: emotes
//! are expression, pings are communication. Both are rate limited and an
//! emote is cancelled by taking damage so a teamfight stays readable.
//!
//! This is a local prototype: only this client predicts and hears its own
//! emotes and pings. Broadcasting and authoritative rate limits belong in
//! the match server once netcode lands (docs/NETCODE.md).

/// An OSRS emote, played on a champion that shares the player skeleton.
#[derive(Debug, Clone, Copy)]
pub struct EmoteDef {
    pub label: &'static str,
    /// Classic sequence id (all use framemap 0).
    pub sequence: u32,
    /// Name of an entry in `data/sounds.json`.
    pub sound: &'static str,
}

/// A strategic ping.
#[derive(Debug, Clone, Copy)]
pub struct PingDef {
    pub label: &'static str,
    /// Theme sprite role used by the live HUD.
    pub icon: &'static str,
    /// Fanfare name in `data/music.json`.
    pub jingle: &'static str,
    /// Shared cache sound played at the ping position.
    pub sound: &'static str,
}

pub const EMOTES: [EmoteDef; 4] = [
    EmoteDef {
        label: "WAVE",
        sequence: 863,
        sound: "emote_wave",
    },
    EmoteDef {
        label: "BOW",
        sequence: 858,
        sound: "emote_bow",
    },
    EmoteDef {
        label: "CLAP",
        sequence: 865,
        sound: "emote_clap",
    },
    EmoteDef {
        label: "DANCE",
        sequence: 866,
        sound: "emote_dance",
    },
];

pub const PINGS: [PingDef; 4] = [
    PingDef {
        label: "ATTACK!",
        icon: "icon.kills",
        jingle: "ping_attack",
        sound: "ping_attack",
    },
    PingDef {
        label: "DEFEND!",
        icon: "icon.team.blue",
        jingle: "ping_defend",
        sound: "ping_defend",
    },
    PingDef {
        label: "HELP!",
        icon: "icon.gold",
        jingle: "ping_help",
        sound: "ping_help",
    },
    PingDef {
        label: "ON MY WAY!",
        icon: "icon.team.red",
        jingle: "ping_omw",
        sound: "ping_omw",
    },
];

/// Which wheel the player has open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocialMode {
    Emote,
    Ping,
}

/// Seconds between two emotes; taking damage also breaks the current one.
pub const EMOTE_COOLDOWN: f32 = 4.0;
/// Seconds between two pings, like Riot's ping ammo.
pub const PING_COOLDOWN: f32 = 2.5;
