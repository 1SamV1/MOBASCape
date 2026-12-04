//! Local, cache-only career profile: per-champion Rift Mastery.
//!
//! The game has no account service yet, so progress is a small JSON file in
//! the gitignored `.cache/` directory. Only ids, counters and timestamps are
//! stored; every badge and sound it drives is still read from the OSRS cache.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// One hero's career line.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChampionRecord {
    #[serde(default)]
    pub xp: u32,
    #[serde(default)]
    pub matches: u32,
    #[serde(default)]
    pub wins: u32,
    #[serde(default)]
    pub kills: u32,
    #[serde(default)]
    pub deaths: u32,
    #[serde(default)]
    pub assists: u32,
    #[serde(default)]
    pub best_damage: u32,
}

/// Everything persisted between runs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Profile {
    #[serde(default)]
    pub matches: u32,
    #[serde(default)]
    pub wins: u32,
    #[serde(default)]
    pub champions: BTreeMap<String, ChampionRecord>,
}

/// Result of banking one match, for the post-match line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Award {
    pub xp: u32,
    pub level_before: u8,
    pub level_after: u8,
}

fn path() -> PathBuf {
    PathBuf::from(".cache/profile.json")
}

impl Profile {
    /// Load the local profile; a missing or broken file starts a fresh one.
    pub fn load() -> Self {
        let Ok(text) = std::fs::read_to_string(path()) else {
            return Self::default();
        };
        match serde_json::from_str(&text) {
            Ok(profile) => profile,
            Err(err) => {
                tracing::warn!("profile: could not parse {}: {err}", path().display());
                Self::default()
            }
        }
    }

    /// Best-effort save. Progress is a convenience, never match-critical.
    pub fn save(&self) {
        if let Err(err) = std::fs::create_dir_all(".cache")
            .and_then(|_| serde_json::to_string_pretty(self).map_err(std::io::Error::other))
            .and_then(|text| std::fs::write(path(), text))
        {
            tracing::warn!("profile: could not save: {err}");
        }
    }

    /// Bank a finished match. XP rewards demonstrated play first: kills,
    /// assists, farm and hero damage, plus the win bonus.
    #[allow(clippy::too_many_arguments)]
    pub fn record_match(
        &mut self,
        champion: &str,
        won: bool,
        kills: u32,
        deaths: u32,
        assists: u32,
        cs: u32,
        damage: u32,
    ) -> Award {
        let record = self.champions.entry(champion.to_string()).or_default();
        let before = mastery_level(record.xp);
        let xp = 100
            + kills * 30
            + assists * 15
            + cs * 2
            + (damage / 200).min(180)
            + u32::from(won) * 120;
        record.xp = record.xp.saturating_add(xp);
        record.matches = record.matches.saturating_add(1);
        record.wins = record.wins.saturating_add(u32::from(won));
        record.kills = record.kills.saturating_add(kills);
        record.deaths = record.deaths.saturating_add(deaths);
        record.assists = record.assists.saturating_add(assists);
        record.best_damage = record.best_damage.max(damage);
        self.matches = self.matches.saturating_add(1);
        self.wins = self.wins.saturating_add(u32::from(won));
        Award {
            xp,
            level_before: before,
            level_after: mastery_level(record.xp),
        }
    }

    pub fn win_rate(&self) -> f32 {
        if self.matches == 0 {
            0.0
        } else {
            self.wins as f32 / self.matches as f32
        }
    }
}

/// Ten career tiers, each 400 XP.
pub fn mastery_level(xp: u32) -> u8 {
    (1 + xp / 400).min(10) as u8
}

pub fn mastery_title(level: u8) -> &'static str {
    match level {
        1..=2 => "RIFTLING",
        3..=4 => "ADEPT",
        5..=6 => "WARDEN",
        7..=8 => "RIFT KNIGHT",
        _ => "LEGEND",
    }
}

/// Cache skill-icon atlas key for a tier. The icons are the OSRS skill
/// sprites already baked into the HUD atlas (197-220).
pub fn mastery_icon(level: u8) -> &'static str {
    const ICONS: [&str; 10] = [
        "stat_attack",
        "stat_strength",
        "stat_defence",
        "stat_ranged",
        "stat_magic",
        "stat_prayer",
        "stat_agility",
        "stat_hitpoints",
        "stat_attack",
        "stat_defence",
    ];
    ICONS[(level.saturating_sub(1) as usize).min(ICONS.len() - 1)]
}

/// XP inside the current tier, and the XP needed for the next one.
pub fn tier_progress(xp: u32) -> (u32, u32) {
    if mastery_level(xp) >= 10 {
        return (1, 1);
    }
    (xp % 400, 400)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mastery_tiers_advance_every_four_hundred_xp() {
        assert_eq!(mastery_level(0), 1);
        assert_eq!(mastery_level(399), 1);
        assert_eq!(mastery_level(400), 2);
        assert_eq!(mastery_level(3_600), 10);
        assert_eq!(mastery_title(10), "LEGEND");
    }

    #[test]
    fn a_win_banks_more_xp_than_a_loss() {
        let mut profile = Profile::default();
        let win = profile.record_match("zulrah", true, 5, 2, 3, 80, 4_000);
        let mut profile = Profile::default();
        let loss = profile.record_match("zulrah", false, 5, 2, 3, 80, 4_000);
        assert!(win.xp > loss.xp);
        assert_eq!(profile.matches, 1);
    }
}
