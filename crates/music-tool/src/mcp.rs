//! Minimal MCP stdio server.
//!
//! The transport is newline-delimited JSON-RPC 2.0, as specified by MCP's
//! stdio transport. Keeping the implementation synchronous means the server
//! starts instantly and has no runtime dependencies beyond the engine.

use std::io::{BufRead, Write};

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::engine::{Engine, SongPatch};
use rift_music::compose::ComposeOptions;
use rift_music::song::Note;

const PROTOCOL_VERSION: &str = "2024-11-05";

pub fn serve(engine: &mut Engine) -> Result<()> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(&line) {
            Ok(request) => request,
            Err(err) => {
                let response = error_response(Value::Null, -32700, &format!("parse error: {err}"));
                write_response(&mut stdout, &response)?;
                continue;
            }
        };
        if let Some(response) = handle(engine, &request) {
            write_response(&mut stdout, &response)?;
        }
    }
    Ok(())
}

fn write_response(stdout: &mut impl Write, response: &Value) -> Result<()> {
    serde_json::to_writer(&mut *stdout, response)?;
    stdout.write_all(b"\n")?;
    stdout.flush()?;
    Ok(())
}

fn handle(engine: &mut Engine, request: &Value) -> Option<Value> {
    let id = request.get("id").cloned();
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
    match method {
        "initialize" => {
            let protocol = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL_VERSION);
            Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": protocol,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": {
                        "name": "rift-music",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "instructions": "Rift's OSRS/RS3 music engine. Use compose_song for a first draft, song_set_notes and song_patch to refine it, render_song to write a WAV, and ost_assign to hot-load it into data/music.json. SoundFonts are user-supplied under .cache/soundfonts and are never committed. Cache tracks are also available through cache_music_list/cache_music_get."
                }
            }))
        }
        "notifications/initialized" => None,
        "ping" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": tools() }
        })),
        "resources/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "resources": [] }
        })),
        "prompts/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "prompts": [] }
        })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let result = call_tool(engine, name, &args);
            Some(match result {
                Ok(value) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": pretty(&value) }],
                        "isError": false
                    }
                }),
                Err(err) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": format!("{err:#}") }],
                        "isError": true
                    }
                }),
            })
        }
        _ if id.is_none() => None,
        _ => Some(error_response(
            id.unwrap_or(Value::Null),
            -32601,
            "method not found",
        )),
    }
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

fn required(args: &Value, key: &str) -> Result<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .with_context(|| format!("missing string argument '{key}'"))
}

fn call_tool(engine: &mut Engine, name: &str, args: &Value) -> Result<Value> {
    match name {
        "library_list" => Ok(engine.library_json(args.get("query").and_then(Value::as_str))),
        "library_reload" => {
            engine.reload()?;
            Ok(engine.library_json(None))
        }
        "library_get" => {
            let id = required(args, "id")?;
            let entry = engine
                .library
                .get(&id)
                .cloned()
                .with_context(|| format!("no song '{id}' in the library"))?;
            Ok(serde_json::to_value(entry)?)
        }
        "library_remove" => {
            let id = required(args, "id")?;
            let delete = args
                .get("delete_files")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Ok(serde_json::to_value(engine.remove_song(&id, delete)?)?)
        }
        "analyze_prompt" => {
            let prompt = required(args, "prompt")?;
            Ok(serde_json::to_value(rift_music::compose::analyze_prompt(
                &prompt,
            ))?)
        }
        "compose_song" => {
            let options: ComposeOptions = serde_json::from_value(args.clone())
                .context("compose_song arguments (prompt, bpm, key, bars, seed, bank, loops)")?;
            let result = engine.compose(options)?;
            let mut value = serde_json::to_value(&result)?;
            if let Some(slot) = args.get("assign_to").and_then(Value::as_str) {
                let gain = args.get("gain").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                match engine.ost_assign(slot, &result.entry.id, gain) {
                    Ok(()) => {
                        value["assigned_to"] = json!(slot);
                    }
                    Err(err) => {
                        value["assign_error"] = json!(format!("{err:#}"));
                    }
                }
            }
            Ok(value)
        }
        "render_song" => {
            let id = required(args, "id")?;
            let bank = args.get("bank").and_then(Value::as_str);
            Ok(serde_json::to_value(engine.render_song(&id, bank)?)?)
        }
        "import_midi" => {
            let path = required(args, "path")?;
            let title = args
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_string);
            let bank = args
                .get("bank")
                .and_then(Value::as_str)
                .unwrap_or("osrs")
                .to_string();
            let category = args
                .get("category")
                .and_then(Value::as_str)
                .map(str::to_string);
            Ok(serde_json::to_value(
                engine.import_midi(path, title, bank, category)?,
            )?)
        }
        "import_audio" => {
            let path = required(args, "path")?;
            let title = args
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_string);
            let bank = args
                .get("bank")
                .and_then(Value::as_str)
                .unwrap_or("rs3")
                .to_string();
            let category = args
                .get("category")
                .and_then(Value::as_str)
                .map(str::to_string);
            let loops = args.get("loops").and_then(Value::as_bool).unwrap_or(true);
            Ok(serde_json::to_value(
                engine.import_audio(path, title, bank, category, loops)?,
            )?)
        }
        "song_get" => {
            let id = required(args, "id")?;
            let song = engine.load_song(&id)?;
            Ok(json!({ "song": song, "analysis": song.analyze() }))
        }
        "song_set_notes" => {
            let id = required(args, "id")?;
            let notes: Vec<Note> = serde_json::from_value(
                args.get("notes").cloned().context("missing notes array")?,
            )
            .context(
                "notes must be a list of {start,duration,key,velocity,channel,program,bank}",
            )?;
            let replace = args
                .get("replace")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Ok(json!({
                "id": id,
                "analysis": engine.set_notes(&id, notes, replace)?,
            }))
        }
        "song_patch" => {
            let id = required(args, "id")?;
            let patch = SongPatch {
                title: args
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                bpm: args.get("bpm").and_then(Value::as_f64),
                key: args.get("key").and_then(Value::as_str).map(str::to_string),
                tags: args.get("tags").and_then(Value::as_array).map(|tags| {
                    tags.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                }),
                prompt: args
                    .get("prompt")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                loops: args.get("loops").and_then(Value::as_bool),
            };
            Ok(serde_json::to_value(engine.patch_song(&id, patch)?)?)
        }
        "song_set_tempo" => {
            let id = required(args, "id")?;
            let bpm = args
                .get("bpm")
                .and_then(Value::as_f64)
                .context("missing bpm")?;
            let patch = SongPatch {
                bpm: Some(bpm),
                ..SongPatch::default()
            };
            Ok(serde_json::to_value(engine.patch_song(&id, patch)?)?)
        }
        "song_transpose" => {
            let id = required(args, "id")?;
            let semitones = args
                .get("semitones")
                .and_then(Value::as_i64)
                .context("missing semitones")? as i32;
            Ok(serde_json::to_value(engine.transpose(&id, semitones)?)?)
        }
        "song_quantize" => {
            let id = required(args, "id")?;
            let grid = args.get("grid").and_then(Value::as_f64).unwrap_or(0.25);
            Ok(serde_json::to_value(engine.quantize(&id, grid)?)?)
        }
        "song_analyze" => {
            let id = required(args, "id")?;
            Ok(serde_json::to_value(engine.analyze_song(&id)?)?)
        }
        "soundfonts_list" => Ok(json!({ "banks": engine.bank_status() })),
        "soundfont_presets" => {
            let bank = required(args, "bank")?;
            let query = args.get("query").and_then(Value::as_str);
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(200) as usize;
            Ok(json!({ "presets": engine.presets(&bank, query, limit)? }))
        }
        "soundfont_fetch" => {
            let bank = required(args, "bank")?;
            let url = required(args, "url")?;
            let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
            Ok(serde_json::to_value(
                engine.fetch_soundfont(&bank, &url, force)?,
            )?)
        }
        "ost_status" => Ok(json!({ "slots": engine.ost_status()? })),
        "ost_assign" => {
            let slot = required(args, "slot")?;
            let id = required(args, "id")?;
            let gain = args.get("gain").and_then(Value::as_f64).unwrap_or(0.0) as f32;
            engine.ost_assign(&slot, &id, gain)?;
            Ok(json!({ "assigned": slot, "song": id, "gain": gain }))
        }
        "ost_assign_cache" => {
            let slot = required(args, "slot")?;
            let index = args.get("index").and_then(Value::as_u64).unwrap_or(6) as u32;
            let track = args
                .get("track")
                .and_then(Value::as_u64)
                .context("missing track")? as u32;
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Cache track");
            let gain = args.get("gain").and_then(Value::as_f64).unwrap_or(0.0) as f32;
            engine.ost_assign_cache(&slot, index, track, name, gain)?;
            Ok(json!({ "assigned": slot, "cache": [index, track] }))
        }
        "ost_clear" => {
            let slot = required(args, "slot")?;
            engine.ost_clear(&slot)?;
            Ok(json!({ "cleared": slot }))
        }
        "cache_music_list" => {
            let index = args.get("index").and_then(Value::as_u64).unwrap_or(6) as u32;
            let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as u32;
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(50) as u32;
            Ok(json!({ "tracks": engine.cache_list(index, offset, limit)? }))
        }
        "cache_music_get" => {
            let index = args.get("index").and_then(Value::as_u64).unwrap_or(6) as u32;
            let track = args
                .get("track")
                .and_then(Value::as_u64)
                .context("missing track")? as u32;
            Ok(serde_json::to_value(engine.cache_track(index, track)?)?)
        }
        "cache_music_export" => {
            let index = args.get("index").and_then(Value::as_u64).unwrap_or(6) as u32;
            let track = args
                .get("track")
                .and_then(Value::as_u64)
                .context("missing track")? as u32;
            let path = args
                .get("path")
                .and_then(Value::as_str)
                .map(std::path::Path::new);
            let path = engine.cache_export(index, track, path)?;
            Ok(json!({ "path": path.display().to_string() }))
        }
        "cache_music_import" => {
            let index = args.get("index").and_then(Value::as_u64).unwrap_or(6) as u32;
            let track = args
                .get("track")
                .and_then(Value::as_u64)
                .context("missing track")? as u32;
            let title = args
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_string);
            let bank = args
                .get("bank")
                .and_then(Value::as_str)
                .unwrap_or("osrs")
                .to_string();
            Ok(serde_json::to_value(
                engine.import_cache_music(index, track, title, bank)?,
            )?)
        }
        "cache_sound_list" => {
            let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as u32;
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(50) as u32;
            Ok(json!({ "sounds": engine.cache_sounds(offset, limit)? }))
        }
        "cache_sound_get" => {
            let id = args
                .get("id")
                .and_then(Value::as_u64)
                .context("missing sound id")? as u32;
            Ok(serde_json::to_value(engine.cache_sound(id)?)?)
        }
        "cache_sound_export" => {
            let id = args
                .get("id")
                .and_then(Value::as_u64)
                .context("missing sound id")? as u32;
            let path = args
                .get("path")
                .and_then(Value::as_str)
                .map(std::path::Path::new);
            let path = engine.cache_sound_export(id, path)?;
            Ok(json!({ "path": path.display().to_string(), "id": id }))
        }
        "help" => Ok(json!({
            "workflow": [
                "1. soundfonts_list - check whether osrs.sf2 / rs3.sf2 are installed.",
                "2. analyze_prompt - detect title, bpm, key, bars, sections, instruments and chords from a long description.",
            "3. compose_song - text prompt, bpm, key, bars, seed, bank.",
                "3. song_get / song_analyze - inspect the draft.",
                "4. song_set_notes or song_patch - refine notes, tempo, key, tags.",
                "5. render_song - render MIDI through the chosen bank to .cache/music/audio/<id>.wav.",
                "6. ost_assign - point a slot at the song; the running client hot-reloads it.",
                "7. library_list / library_get / library_remove - manage the catalogue.",
                "8. cache_music_list / cache_music_get / cache_music_export / cache_music_import - browse and remix the current cache OST.",
                "9. cache_sound_get / cache_sound_export - inspect and render cache synth effects for sampling."
            ],
            "slots": ["menu", "select", "match", "combat", "victory", "defeat", "biome:<id>", "jingle:<name>", "champion:<id>"],
            "notes": "SoundFonts are local-only. The engine never commits cache or SoundFont data."
        })),
        other => anyhow::bail!("unknown tool '{other}'"),
    }
}

fn tools() -> Value {
    json!([
        {
            "name": "library_list",
            "description": "List the song library, optionally filtered by title, tag or prompt text.",
            "inputSchema": {
                "type": "object",
                "properties": { "query": { "type": "string" } }
            }
        },
        {
            "name": "library_reload",
            "description": "Reload data/music/library.json and the SoundFont registry from disk.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "library_get",
            "description": "Show one library entry and its stored metadata.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "library_remove",
            "description": "Remove a song from the library. Set delete_files to also delete its MIDI/WAV.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "delete_files": { "type": "boolean", "default": false }
                }
            }
        },
        {
            "name": "analyze_prompt",
            "description": "Analyze a long-form song description. Returns the detected title, BPM, key, bars, duration, section count, instruments, chords and a summary. Use this to autofill a new-song form before composing.",
            "inputSchema": {
                "type": "object",
                "required": ["prompt"],
                "properties": {
                    "prompt": { "type": "string", "description": "Programme note or prompt, e.g. a full section-by-section song description." }
                }
            }
        },
        {
            "name": "compose_song",
            "description": "Compose a deterministic OSRS/RS3-style song from a text prompt. Long descriptions are parsed into sections, chords (symbols or roman numerals), tempo, key and instrumentation. Returns the library entry, arrangement story, detected fields and render status. Use seed for variations.",
            "inputSchema": {
                "type": "object",
                "required": ["prompt"],
                "properties": {
                    "prompt": { "type": "string", "description": "Mood, setting, instruments, e.g. 'dark jungle battle at 140 bpm in D minor, 32 bars'." },
                    "id": { "type": "string" },
                    "title": { "type": "string" },
                    "bpm": { "type": "number" },
                    "key": { "type": "string", "description": "e.g. 'D minor', 'F# major', 'A dorian'." },
                    "bars": { "type": "integer", "minimum": 4, "maximum": 2048 },
                    "seed": { "type": "integer" },
                    "bank": { "type": "string", "description": "SoundFont bank id, normally osrs or rs3." },
                    "loops": { "type": "boolean" },
                    "drums": { "type": "boolean" },
                    "assign_to": { "type": "string", "description": "Optional OST slot to hot-load after rendering." },
                    "gain": { "type": "number" }
                }
            }
        },
        {
            "name": "render_song",
            "description": "Render a song's MIDI through an SF2 bank and write the playable WAV.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "bank": { "type": "string" }
                }
            }
        },
        {
            "name": "import_midi",
            "description": "Import a Standard MIDI File into the library. It is copied into data/music/midi and can use any configured bank.",
            "inputSchema": {
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": { "type": "string" },
                    "title": { "type": "string" },
                    "bank": { "type": "string", "default": "osrs" },
                    "category": { "type": "string" }
                }
            }
        },
        {
            "name": "import_audio",
            "description": "Import WAV/OGG/MP3 audio (for RS3-style finished tracks), prepare a stereo WAV and catalogue it.",
            "inputSchema": {
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": { "type": "string" },
                    "title": { "type": "string" },
                    "bank": { "type": "string", "default": "rs3" },
                    "category": { "type": "string" },
                    "loops": { "type": "boolean", "default": true }
                }
            }
        },
        {
            "name": "song_get",
            "description": "Return the full song (notes, tempo, sections) and an analysis.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "song_set_notes",
            "description": "Add notes to a song, or replace all notes with replace=true. Times are quarter-note beats.",
            "inputSchema": {
                "type": "object",
                "required": ["id", "notes"],
                "properties": {
                    "id": { "type": "string" },
                    "replace": { "type": "boolean", "default": false },
                    "notes": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["start", "duration", "key"],
                            "properties": {
                                "start": { "type": "number" },
                                "duration": { "type": "number" },
                                "key": { "type": "integer", "minimum": 0, "maximum": 127 },
                                "velocity": { "type": "integer", "minimum": 1, "maximum": 127 },
                                "channel": { "type": "integer", "minimum": 0, "maximum": 15 },
                                "program": { "type": "integer", "minimum": 0, "maximum": 127 },
                                "bank": { "type": "integer" },
                                "percussion": { "type": "boolean" }
                            }
                        }
                    }
                }
            }
        },
        {
            "name": "song_patch",
            "description": "Change a song's title, BPM, key, tags, prompt or loop flag.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "title": { "type": "string" },
                    "bpm": { "type": "number" },
                    "key": { "type": "string" },
                    "tags": { "type": "array", "items": { "type": "string" } },
                    "prompt": { "type": "string" },
                    "loops": { "type": "boolean" }
                }
            }
        },
        {
            "name": "song_set_tempo",
            "description": "Change a song's tempo in BPM and clear its tempo map.",
            "inputSchema": {
                "type": "object",
                "required": ["id", "bpm"],
                "properties": {
                    "id": { "type": "string" },
                    "bpm": { "type": "number" }
                }
            }
        },
        {
            "name": "song_transpose",
            "description": "Transpose every note and update the key label.",
            "inputSchema": {
                "type": "object",
                "required": ["id", "semitones"],
                "properties": {
                    "id": { "type": "string" },
                    "semitones": { "type": "integer" }
                }
            }
        },
        {
            "name": "song_quantize",
            "description": "Snap note starts and durations to a grid in beats (0.25 = sixteenths at 4/4).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "grid": { "type": "number", "default": 0.25 }
                }
            }
        },
        {
            "name": "song_analyze",
            "description": "Return note count, parts, instrument categories, duration and a key estimate.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "soundfonts_list",
            "description": "Show the configured OSRS/RS3/GM banks, their paths and whether each file exists.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "soundfont_presets",
            "description": "List and classify the presets in an installed SF2 bank (GM family + OSRS timbre).",
            "inputSchema": {
                "type": "object",
                "required": ["bank"],
                "properties": {
                    "bank": { "type": "string" },
                    "query": { "type": "string" },
                    "limit": { "type": "integer", "default": 200 }
                }
            }
        },
        {
            "name": "soundfont_fetch",
            "description": "Download a direct SF2 URL to the bank's local path. Explicit action only; never committed.",
            "inputSchema": {
                "type": "object",
                "required": ["bank", "url"],
                "properties": {
                    "bank": { "type": "string" },
                    "url": { "type": "string" },
                    "force": { "type": "boolean", "default": false }
                }
            }
        },
        {
            "name": "ost_status",
            "description": "List the current OST slots, their sources, and whether their WAVs exist.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "ost_assign",
            "description": "Assign a rendered library song to an OST slot. The running game hot-reloads data/music.json.",
            "inputSchema": {
                "type": "object",
                "required": ["slot", "id"],
                "properties": {
                    "slot": { "type": "string" },
                    "id": { "type": "string" },
                    "gain": { "type": "number", "default": 0.0 }
                }
            }
        },
        {
            "name": "ost_assign_cache",
            "description": "Assign a cache music/jingle track to an OST slot.",
            "inputSchema": {
                "type": "object",
                "required": ["slot", "track"],
                "properties": {
                    "slot": { "type": "string" },
                    "index": { "type": "integer", "default": 6 },
                    "track": { "type": "integer" },
                    "name": { "type": "string" },
                    "gain": { "type": "number", "default": 0.0 }
                }
            }
        },
        {
            "name": "ost_clear",
            "description": "Remove a custom file assignment from an OST slot, returning it to its cache default.",
            "inputSchema": {
                "type": "object",
                "required": ["slot"],
                "properties": { "slot": { "type": "string" } }
            }
        },
        {
            "name": "cache_music_list",
            "description": "List cache music (index 6) or jingles (index 11). Names come from data/music.json where known.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "index": { "type": "integer", "default": 6 },
                    "offset": { "type": "integer", "default": 0 },
                    "limit": { "type": "integer", "default": 50 }
                }
            }
        },
        {
            "name": "cache_music_get",
            "description": "Decode one cache track, analyse it, and report its MIDI size.",
            "inputSchema": {
                "type": "object",
                "required": ["track"],
                "properties": {
                    "index": { "type": "integer", "default": 6 },
                    "track": { "type": "integer" }
                }
            }
        },
        {
            "name": "cache_music_export",
            "description": "Export a cache track as a Standard MIDI File for remixing. The file goes to .cache unless a path is given.",
            "inputSchema": {
                "type": "object",
                "required": ["track"],
                "properties": {
                    "index": { "type": "integer", "default": 6 },
                    "track": { "type": "integer" },
                    "path": { "type": "string" }
                }
            }
        },
        {
            "name": "cache_music_import",
            "description": "Copy a cache track into the editable library as a MIDI remix, ready for song_set_notes and render_song.",
            "inputSchema": {
                "type": "object",
                "required": ["track"],
                "properties": {
                    "index": { "type": "integer", "default": 6 },
                    "track": { "type": "integer" },
                    "title": { "type": "string" },
                    "bank": { "type": "string", "default": "osrs" }
                }
            }
        },
        {
            "name": "cache_sound_list",
            "description": "List cache sound-effect ids (index 4) for synth sampling and sound design.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "offset": { "type": "integer", "default": 0 },
                    "limit": { "type": "integer", "default": 50 }
                }
            }
        },
        {
            "name": "cache_sound_get",
            "description": "Decode one cache synth effect and classify its oscillators, filter, gates and envelopes.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "integer" } }
            }
        },
        {
            "name": "cache_sound_export",
            "description": "Render a cache synth effect to a WAV under .cache/music/sfx (or a supplied path).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "integer" },
                    "path": { "type": "string" }
                }
            }
        },
        {
            "name": "help",
            "description": "Describe the composition, rendering, OST and cache workflows.",
            "inputSchema": { "type": "object", "properties": {} }
        }
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_tool_writes_a_midi_entry() {
        let root = std::env::temp_dir().join(format!(
            "rift-music-mcp-compose-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let mut engine = Engine::open(&root, root.join("cache")).unwrap();
        let response = handle(
            &mut engine,
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "compose_song",
                    "arguments": {
                        "prompt": "calm forest menu loop in G major, 8 bars",
                        "id": "test_menu"
                    }
                }
            }),
        )
        .unwrap();
        assert_eq!(response["result"]["isError"], false);
        assert!(root.join("data/music/midi/test_menu.mid").is_file());
        assert!(engine.library.get("test_menu").is_some());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn initialize_advertises_tools() {
        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2024-11-05" }
        });
        let root = std::env::temp_dir().join(format!("rift-music-mcp-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut engine = Engine::open(&root, root.join("cache")).unwrap();
        let response = handle(&mut engine, &request).unwrap();
        assert_eq!(response["result"]["serverInfo"]["name"], "rift-music");
        let list = handle(
            &mut engine,
            &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        )
        .unwrap();
        assert!(list["result"]["tools"].as_array().unwrap().len() > 20);
        std::fs::remove_dir_all(root).ok();
    }
}
