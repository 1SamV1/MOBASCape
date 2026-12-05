//! `rift-music`: CLI and MCP server for the Rift music engine.

#![recursion_limit = "512"]

use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

mod engine;
mod mcp;

use engine::{Engine, SongPatch};

#[derive(Parser, Debug)]
#[command(
    name = "rift-music",
    about = "Compose, render and hot-load OSRS/RS3 music for Rift"
)]
struct Cli {
    /// Workspace root (contains data/music.json).
    #[arg(long, default_value = ".", global = true)]
    root: PathBuf,

    /// Cache directory containing main_file_cache.dat2.
    #[arg(long, default_value = ".cache/osrs-235/cache", global = true)]
    cache: PathBuf,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Run the MCP stdio server.
    Serve,
    /// List the song library.
    Library {
        query: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Show one library entry.
    Show {
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Remove a song from the library.
    Remove {
        id: String,
        #[arg(long)]
        delete_files: bool,
    },
    /// Analyze a description and report the fields it would autofill.
    Analyze {
        /// Long-form description, or use --prompt-file.
        #[arg(required_unless_present = "prompt_file")]
        prompt: Option<String>,
        #[arg(long)]
        prompt_file: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Compose a song from a text prompt.
    Compose {
        #[arg(required_unless_present = "prompt_file")]
        prompt: Option<String>,
        /// Read the prompt from a text/Markdown file (good for long descriptions).
        #[arg(long)]
        prompt_file: Option<PathBuf>,
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        bank: Option<String>,
        #[arg(long)]
        bpm: Option<f64>,
        #[arg(long)]
        key: Option<String>,
        #[arg(long)]
        bars: Option<u32>,
        #[arg(long)]
        seed: Option<u64>,
        #[arg(long)]
        loops: bool,
        /// OST slot to assign after composing.
        #[arg(long)]
        assign: Option<String>,
        #[arg(long, default_value_t = 0.0)]
        gain: f32,
        #[arg(long)]
        json: bool,
    },
    /// Render a song's MIDI through an SF2 bank.
    Render {
        id: String,
        #[arg(long)]
        bank: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Import a Standard MIDI File.
    ImportMidi {
        path: PathBuf,
        #[arg(long)]
        title: Option<String>,
        #[arg(long, default_value = "osrs")]
        bank: String,
        #[arg(long)]
        category: Option<String>,
    },
    /// Import WAV/OGG/MP3 audio (RS3-style finished tracks).
    ImportAudio {
        path: PathBuf,
        #[arg(long)]
        title: Option<String>,
        #[arg(long, default_value = "rs3")]
        bank: String,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        no_loop: bool,
    },
    /// Inspect or fetch SoundFont banks.
    Soundfonts {
        #[command(subcommand)]
        command: SoundfontCommand,
    },
    /// Read or edit the game's OST slots.
    Ost {
        #[command(subcommand)]
        command: OstCommand,
    },
    /// Browse the pinned cache's music.
    Cache {
        #[command(subcommand)]
        command: CacheCommand,
    },
    /// Edit song metadata in one command.
    Patch {
        id: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        bpm: Option<f64>,
        #[arg(long)]
        key: Option<String>,
        #[arg(long)]
        tags: Option<String>,
        #[arg(long)]
        loops: bool,
    },
    /// Transpose a song.
    Transpose { id: String, semitones: i32 },
    /// Quantize a song.
    Quantize {
        id: String,
        #[arg(long, default_value_t = 0.25)]
        grid: f64,
    },
}

#[derive(Subcommand, Debug)]
enum SoundfontCommand {
    /// Show configured banks and whether their files exist.
    List,
    /// List GM presets and their OSRS timbre classification.
    Presets {
        bank: String,
        #[arg(long)]
        query: Option<String>,
        #[arg(long, default_value_t = 40)]
        limit: usize,
    },
    /// Download a direct SF2 URL into the bank's local path.
    Fetch {
        bank: String,
        url: String,
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand, Debug)]
enum OstCommand {
    Status,
    Assign {
        slot: String,
        id: String,
        #[arg(long, default_value_t = 0.0)]
        gain: f32,
    },
    AssignCache {
        slot: String,
        track: u32,
        #[arg(long, default_value_t = 6)]
        index: u32,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, default_value_t = 0.0)]
        gain: f32,
    },
    Clear {
        slot: String,
    },
}

#[derive(Subcommand, Debug)]
enum CacheCommand {
    List {
        #[arg(long, default_value_t = 6)]
        index: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    Get {
        track: u32,
        #[arg(long, default_value_t = 6)]
        index: u32,
    },
    Export {
        track: u32,
        #[arg(long, default_value_t = 6)]
        index: u32,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Import a cache track into the library as an editable remix.
    Import {
        track: u32,
        #[arg(long, default_value_t = 6)]
        index: u32,
        #[arg(long)]
        title: Option<String>,
        #[arg(long, default_value = "osrs")]
        bank: String,
    },
    /// List cache sound effects (index 4) for sampling.
    Sounds {
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// Inspect one cache synth effect.
    Sound { id: u32 },
    /// Render one cache synth effect to WAV.
    SoundExport {
        id: u32,
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let default_level = if matches!(cli.command, Command::Serve) {
        "warn"
    } else {
        "info"
    };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new(format!(
            "rift_music={default_level},rift_music_tool={default_level}"
        ))
    });
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();

    let mut engine = Engine::open(&cli.root, &cli.cache)?;
    match cli.command {
        Command::Serve => mcp::serve(&mut engine),
        Command::Library { query, json } => {
            let value = engine.library_json(query.as_deref());
            if json {
                print_json(&value)?;
            } else {
                let songs: Vec<&rift_music::SongEntry> = match query.as_deref() {
                    Some(query) => engine.library.search(query),
                    None => engine.library.songs.iter().collect(),
                };
                println!("{} song(s)", songs.len());
                for song in songs {
                    println!("  {:<24} {}", song.id, song.summary());
                }
            }
            Ok(())
        }
        Command::Show { id, json } => {
            let entry = engine
                .library
                .get(&id)
                .cloned()
                .with_context(|| format!("no song '{id}' in the library"))?;
            if json {
                print_json(&serde_json::to_value(entry)?)?;
            } else {
                print_entry(&entry);
            }
            Ok(())
        }
        Command::Remove { id, delete_files } => {
            let removed = engine.remove_song(&id, delete_files)?;
            println!("removed {}", removed.summary());
            Ok(())
        }
        Command::Analyze {
            prompt,
            prompt_file,
            json,
        } => {
            let prompt = resolve_prompt(prompt, prompt_file)?;
            let analysis = rift_music::compose::analyze_prompt(&prompt);
            if json {
                print_json(&serde_json::to_value(&analysis)?)?;
            } else {
                if let Some(title) = &analysis.title {
                    println!("title: {title}");
                }
                if let Some(bpm) = analysis.bpm {
                    println!("bpm: {bpm:.0}");
                }
                if let Some(key) = &analysis.key {
                    println!("key: {key}");
                }
                if let Some(bars) = analysis.bars {
                    println!("bars: {bars}");
                }
                if let Some(duration) = analysis.duration_seconds {
                    println!("duration: {:.1}s", duration);
                }
                println!("sections: {}", analysis.sections);
                if !analysis.instruments.is_empty() {
                    println!("instruments: {}", analysis.instruments.join(", "));
                }
                if !analysis.chords.is_empty() {
                    println!("chords: {}", analysis.chords.join(" "));
                }
                println!("loops: {}", analysis.loops);
                if !analysis.summary.is_empty() {
                    println!("summary: {}", analysis.summary);
                }
            }
            Ok(())
        }
        Command::Compose {
            prompt,
            prompt_file,
            id,
            title,
            bank,
            bpm,
            key,
            bars,
            seed,
            loops,
            assign,
            gain,
            json,
        } => {
            let prompt = resolve_prompt(prompt, prompt_file)?;
            let options = rift_music::ComposeOptions {
                prompt,
                id,
                title,
                bpm,
                key,
                bars,
                seed,
                bank,
                loops: if loops { Some(true) } else { None },
                drums: None,
            };
            let result = engine.compose(options)?;
            if let Some(slot) = assign {
                engine.ost_assign(&slot, &result.entry.id, gain)?;
            }
            if json {
                print_json(&serde_json::to_value(&result)?)?;
            } else {
                println!("{}", result.story);
                print_entry(&result.entry);
                if result.rendered {
                    println!("rendered: {}", result.entry.audio.as_deref().unwrap_or(""));
                } else if let Some(err) = &result.render_error {
                    eprintln!("MIDI only: {err}");
                }
            }
            Ok(())
        }
        Command::Render { id, bank, json } => {
            let result = engine.render_song(&id, bank.as_deref())?;
            if json {
                print_json(&serde_json::to_value(&result)?)?;
            } else {
                println!(
                    "rendered {} -> {} ({:.1}s, peak {}, rms {:.0})",
                    result.entry.id,
                    result.path,
                    result.stats.duration_seconds,
                    result.stats.peak,
                    result.stats.rms
                );
            }
            Ok(())
        }
        Command::ImportMidi {
            path,
            title,
            bank,
            category,
        } => {
            let result = engine.import_midi(path, title, bank, category)?;
            print_json(&serde_json::to_value(&result)?)?;
            Ok(())
        }
        Command::ImportAudio {
            path,
            title,
            bank,
            category,
            no_loop,
        } => {
            let entry = engine.import_audio(path, title, bank, category, !no_loop)?;
            print_json(&serde_json::to_value(entry)?)?;
            Ok(())
        }
        Command::Soundfonts { command } => match command {
            SoundfontCommand::List => {
                for bank in engine.bank_status() {
                    println!(
                        "{:<8} {:<28} {:<5} {}",
                        bank.id,
                        bank.name,
                        if bank.exists { "ok" } else { "miss" },
                        bank.path
                    );
                }
                Ok(())
            }
            SoundfontCommand::Presets { bank, query, limit } => {
                let presets = engine.presets(&bank, query.as_deref(), limit)?;
                for preset in presets {
                    println!(
                        "bank {:>3} patch {:>3}  {:<32} {:<22} {}",
                        preset.bank, preset.patch, preset.name, preset.family, preset.timbre
                    );
                }
                Ok(())
            }
            SoundfontCommand::Fetch { bank, url, force } => {
                let result = engine.fetch_soundfont(&bank, &url, force)?;
                println!(
                    "fetched {} -> {} ({} presets)",
                    result.bank, result.path, result.presets
                );
                Ok(())
            }
        },
        Command::Ost { command } => match command {
            OstCommand::Status => {
                for row in engine.ost_status()? {
                    println!(
                        "{:<24} {:<28} {:<5} gain {:.2}  {}",
                        row.slot,
                        row.name,
                        if row.file_exists { "ok" } else { "-" },
                        row.gain,
                        row.source
                    );
                }
                Ok(())
            }
            OstCommand::Assign { slot, id, gain } => {
                engine.ost_assign(&slot, &id, gain)?;
                println!("assigned {id} to {slot}");
                Ok(())
            }
            OstCommand::AssignCache {
                slot,
                track,
                index,
                name,
                gain,
            } => {
                let name = name.unwrap_or_else(|| format!("Cache {index}:{track}"));
                engine.ost_assign_cache(&slot, index, track, &name, gain)?;
                println!("assigned cache {index}:{track} to {slot}");
                Ok(())
            }
            OstCommand::Clear { slot } => {
                engine.ost_clear(&slot)?;
                println!("cleared {slot}");
                Ok(())
            }
        },
        Command::Cache { command } => match command {
            CacheCommand::List {
                index,
                offset,
                limit,
            } => {
                for track in engine.cache_list(index, offset, limit)? {
                    println!(
                        "{:>3}:{:<4} {}",
                        track.index,
                        track.track,
                        track.name.unwrap_or_default()
                    );
                }
                Ok(())
            }
            CacheCommand::Get { track, index } => {
                let detail = engine.cache_track(index, track)?;
                print_json(&serde_json::to_value(detail)?)?;
                Ok(())
            }
            CacheCommand::Export { track, index, out } => {
                let path = engine.cache_export(index, track, out.as_deref())?;
                println!("wrote {}", path.display());
                Ok(())
            }
            CacheCommand::Import {
                track,
                index,
                title,
                bank,
            } => {
                let result = engine.import_cache_music(index, track, title, bank)?;
                print_json(&serde_json::to_value(&result)?)?;
                Ok(())
            }
            CacheCommand::Sounds { offset, limit } => {
                for id in engine.cache_sounds(offset, limit)? {
                    println!("{id}");
                }
                Ok(())
            }
            CacheCommand::Sound { id } => {
                let info = engine.cache_sound(id)?;
                print_json(&serde_json::to_value(info)?)?;
                Ok(())
            }
            CacheCommand::SoundExport { id, out } => {
                let path = engine.cache_sound_export(id, out.as_deref())?;
                println!("wrote {}", path.display());
                Ok(())
            }
        },
        Command::Patch {
            id,
            title,
            bpm,
            key,
            tags,
            loops,
        } => {
            let patch = SongPatch {
                title,
                bpm,
                key,
                tags: tags.map(|tags| {
                    tags.split(',')
                        .map(str::trim)
                        .filter(|tag| !tag.is_empty())
                        .map(str::to_string)
                        .collect()
                }),
                prompt: None,
                loops: if loops { Some(true) } else { None },
            };
            let entry = engine.patch_song(&id, patch)?;
            print_entry(&entry);
            Ok(())
        }
        Command::Transpose { id, semitones } => {
            let entry = engine.transpose(&id, semitones)?;
            print_entry(&entry);
            Ok(())
        }
        Command::Quantize { id, grid } => {
            let entry = engine.quantize(&id, grid)?;
            print_entry(&entry);
            Ok(())
        }
    }
}

fn print_json(value: &serde_json::Value) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn print_entry(entry: &rift_music::SongEntry) {
    println!("{}", entry.summary());
    if let Some(midi) = &entry.midi {
        println!("  midi:  {midi}");
    }
    if let Some(audio) = &entry.audio {
        println!("  audio: {audio}");
    }
    if !entry.tags.is_empty() {
        println!("  tags:  {}", entry.tags.join(", "));
    }
    if !entry.prompt.is_empty() {
        println!("  prompt: {}", entry.prompt);
    }
}

fn resolve_prompt(prompt: Option<String>, prompt_file: Option<PathBuf>) -> Result<String> {
    match (prompt, prompt_file) {
        (Some(prompt), None) => Ok(prompt),
        (None, Some(path)) => std::fs::read_to_string(&path)
            .with_context(|| format!("read prompt file {}", path.display())),
        (Some(_), Some(_)) => anyhow::bail!("pass either a prompt or --prompt-file, not both"),
        (None, None) => anyhow::bail!("pass a prompt or --prompt-file"),
    }
}
