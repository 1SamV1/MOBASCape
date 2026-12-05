//! Edits to the game's `data/music.json` slot book.
//!
//! The client already understands cache tracks. This module adds a `file` key
//! to the same `TrackPick` objects, so assigning a composed song is an ordinary
//! config edit and the running game can hot-reload it.

use std::path::Path;

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::error::{Error, Result};

pub const OST_PATH: &str = "data/music.json";

#[derive(Debug, Clone, Serialize)]
pub struct OstStatus {
    pub slot: String,
    pub name: String,
    pub source: String,
    pub file: Option<String>,
    pub file_exists: bool,
    pub gain: f32,
}

fn load(root: &Path) -> Result<Value> {
    let path = root.join(OST_PATH);
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|err| Error::Other(format!("{}: {err}", path.display()))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(err) => Err(Error::io(&path, err)),
    }
}

fn save(root: &Path, value: &Value) -> Result<()> {
    let path = root.join(OST_PATH);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
    }
    let text = serde_json::to_string_pretty(value)
        .map_err(|err| Error::Other(format!("{}: {err}", path.display())))?;
    std::fs::write(&path, format!("{text}\n")).map_err(|e| Error::io(&path, e))
}

fn slot_key(slot: &str) -> (String, &str) {
    match slot {
        "menu" => ("menu".into(), "base"),
        "select" | "hero_select" => ("select".into(), "base"),
        "match" | "match_track" => ("match_track".into(), "base"),
        "combat" => ("combat".into(), "base"),
        "victory" => ("victory".into(), "base"),
        "defeat" => ("defeat".into(), "base"),
        other if other.starts_with("biome:") => {
            (other.trim_start_matches("biome:").to_string(), "biome")
        }
        other if other.starts_with("jingle:") => {
            (other.trim_start_matches("jingle:").to_string(), "jingle")
        }
        other if other.starts_with("champion:") => (
            other.trim_start_matches("champion:").to_string(),
            "champion",
        ),
        other => (other.to_string(), "base"),
    }
}

fn root_object<'a>(value: &'a mut Value, key: &str) -> &'a mut Map<String, Value> {
    if !value.is_object() {
        *value = json!({});
    }
    let object = value.as_object_mut().expect("object was just ensured");
    if !object.get(key).is_some_and(Value::is_object) {
        object.insert(key.into(), json!({}));
    }
    object
        .get_mut(key)
        .and_then(Value::as_object_mut)
        .expect("object was just ensured")
}

fn pick_object<'a>(value: &'a mut Value, container: &str, key: &str) -> &'a mut Map<String, Value> {
    let root = root_object(value, container);
    if !root.get(key).is_some_and(Value::is_object) {
        root.insert(key.into(), json!({}));
    }
    root.get_mut(key)
        .and_then(Value::as_object_mut)
        .expect("object was just ensured")
}

pub fn assign(
    root: &Path,
    slot: &str,
    file: &str,
    name: &str,
    gain: f32,
    bank: Option<&str>,
) -> Result<()> {
    let mut value = load(root)?;
    let (key, kind) = slot_key(slot);
    let object = match kind {
        "base" => {
            if !value.is_object() {
                value = json!({});
            }
            let root = value.as_object_mut().expect("object was just ensured");
            if !root.get(&key).is_some_and(Value::is_object) {
                root.insert(key.clone(), json!({}));
            }
            root.get_mut(&key)
                .and_then(Value::as_object_mut)
                .expect("object was just ensured")
        }
        "biome" => pick_object(&mut value, "biomes", &key),
        "jingle" => pick_object(&mut value, "jingles", &key),
        "champion" => {
            let jingle = format!("pick_{key}");
            {
                let object = pick_object(&mut value, "jingles", &jingle);
                object.insert("index".into(), json!(11));
                object.insert("track".into(), json!(0));
                object.insert("name".into(), json!(name));
                object.insert("gain".into(), json!(gain));
                object.insert("file".into(), json!(file));
                if let Some(bank) = bank {
                    object.insert("bank".into(), json!(bank));
                }
            }
            let champions = root_object(&mut value, "champion_stings");
            champions.insert(key.clone(), json!(jingle));
            save(root, &value)?;
            return Ok(());
        }
        _ => return Err(Error::Other(format!("unknown OST slot '{slot}'"))),
    };
    if !object.contains_key("index") {
        object.insert("index".into(), json!(6));
    }
    if !object.contains_key("track") {
        object.insert("track".into(), json!(0));
    }
    object.insert("name".into(), json!(name));
    object.insert("gain".into(), json!(gain));
    object.insert("file".into(), json!(file));
    if let Some(bank) = bank {
        object.insert("bank".into(), json!(bank));
    }
    save(root, &value)
}

pub fn assign_cache(
    root: &Path,
    slot: &str,
    index: u32,
    track: u32,
    name: &str,
    gain: f32,
) -> Result<()> {
    let mut value = load(root)?;
    let (key, kind) = slot_key(slot);
    let object = match kind {
        "base" => {
            if !value.is_object() {
                value = json!({});
            }
            let root = value.as_object_mut().expect("object was just ensured");
            if !root.get(&key).is_some_and(Value::is_object) {
                root.insert(key.clone(), json!({}));
            }
            root.get_mut(&key)
                .and_then(Value::as_object_mut)
                .expect("object was just ensured")
        }
        "biome" => pick_object(&mut value, "biomes", &key),
        "jingle" => pick_object(&mut value, "jingles", &key),
        _ => return Err(Error::Other(format!("unknown cache OST slot '{slot}'"))),
    };
    object.insert("index".into(), json!(index));
    object.insert("track".into(), json!(track));
    object.insert("name".into(), json!(name));
    object.insert("gain".into(), json!(gain));
    object.remove("file");
    object.remove("bank");
    save(root, &value)
}

pub fn clear(root: &Path, slot: &str) -> Result<()> {
    let mut value = load(root)?;
    let (key, kind) = slot_key(slot);
    if kind == "champion" {
        root_object(&mut value, "champion_stings").remove(&key);
    } else if let Some(object) = value.as_object_mut() {
        let container = match kind {
            "biome" => Some("biomes"),
            "jingle" => Some("jingles"),
            _ => None,
        };
        if let Some(container) = container {
            if let Some(entry) = object
                .get_mut(container)
                .and_then(Value::as_object_mut)
                .and_then(|map| map.get_mut(&key))
                .and_then(Value::as_object_mut)
            {
                entry.remove("file");
                entry.remove("bank");
            }
        } else if let Some(entry) = object.get_mut(&key).and_then(Value::as_object_mut) {
            entry.remove("file");
            entry.remove("bank");
        }
    }
    save(root, &value)
}

pub fn status(root: &Path) -> Result<Vec<OstStatus>> {
    let value = load(root)?;
    let mut rows = Vec::new();
    for (slot, key) in [
        ("menu", "menu"),
        ("select", "select"),
        ("match", "match_track"),
        ("combat", "combat"),
        ("victory", "victory"),
        ("defeat", "defeat"),
    ] {
        if let Some(object) = value.get(key).and_then(Value::as_object) {
            rows.push(status_row(root, slot, object));
        }
    }
    for (container, prefix) in [("biomes", "biome:"), ("jingles", "jingle:")] {
        if let Some(map) = value.get(container).and_then(Value::as_object) {
            for (key, entry) in map {
                if let Some(object) = entry.as_object() {
                    rows.push(status_row(root, &format!("{prefix}{key}"), object));
                }
            }
        }
    }
    if let Some(map) = value.get("champion_stings").and_then(Value::as_object) {
        for (champion, jingle) in map {
            if let Some(name) = jingle.as_str()
                && let Some(object) = value
                    .get("jingles")
                    .and_then(Value::as_object)
                    .and_then(|map| map.get(name))
                    .and_then(Value::as_object)
            {
                rows.push(status_row(root, &format!("champion:{champion}"), object));
            }
        }
    }
    Ok(rows)
}

fn status_row(root: &Path, slot: &str, object: &Map<String, Value>) -> OstStatus {
    let file = object.get("file").and_then(Value::as_str);
    let file_exists = file.is_some_and(|file| {
        let path = Path::new(file);
        if path.is_absolute() {
            path.is_file()
        } else {
            root.join(path).is_file()
        }
    });
    let index = object.get("index").and_then(Value::as_u64).unwrap_or(6);
    let track = object.get("track").and_then(Value::as_u64).unwrap_or(0);
    OstStatus {
        slot: slot.into(),
        name: object
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .into(),
        source: if let Some(file) = file {
            file.into()
        } else {
            format!("cache {index}:{track}")
        },
        file: file.map(str::to_string),
        file_exists,
        gain: object.get("gain").and_then(Value::as_f64).unwrap_or(0.0) as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rift-music-ost-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::write(dir.join(OST_PATH), "{}\n").unwrap();
        dir
    }

    #[test]
    fn assigning_a_file_updates_the_slot() {
        let root = temp_root();
        assign(
            &root,
            "menu",
            ".cache/music/audio/theme.wav",
            "Theme",
            0.3,
            Some("osrs"),
        )
        .unwrap();
        let value: Value =
            serde_json::from_str(&std::fs::read_to_string(root.join(OST_PATH)).unwrap()).unwrap();
        assert_eq!(value["menu"]["file"], ".cache/music/audio/theme.wav");
        assert_eq!(value["menu"]["bank"], "osrs");
        let rows = status(&root).unwrap();
        assert!(
            rows.iter()
                .any(|row| row.slot == "menu" && row.file.is_some())
        );
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn champion_stings_create_a_jingle_and_a_mapping() {
        let root = temp_root();
        assign(
            &root,
            "champion:zulrah",
            ".cache/music/audio/zulrah.wav",
            "Coil",
            0.5,
            Some("osrs"),
        )
        .unwrap();
        let value: Value =
            serde_json::from_str(&std::fs::read_to_string(root.join(OST_PATH)).unwrap()).unwrap();
        assert_eq!(value["champion_stings"]["zulrah"], "pick_zulrah");
        assert_eq!(
            value["jingles"]["pick_zulrah"]["file"],
            ".cache/music/audio/zulrah.wav"
        );
        std::fs::remove_dir_all(root).ok();
    }
}
