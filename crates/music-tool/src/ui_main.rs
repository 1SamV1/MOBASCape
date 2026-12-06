//! Rift Music Studio: a native editor for the music engine.
//!
//! The window is deliberately small and direct: library on the left, a piano
//! roll in the middle, inspector on the right, and a bottom status/audition
//! bar. It uses the same `Engine` as the CLI and MCP server, so every edit
//! lands in `data/music/library.json` and the same rendered WAVs.

#![recursion_limit = "512"]

use std::collections::BTreeMap;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;

use anyhow::{Context, Result};
use clap::Parser;
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2,
};
use rift_music::compose::{ComposeOptions, PromptAnalysis};
use rift_music::library::SongEntry;
use rift_music::song::{Note, Song};
use rift_music::soundfont::BankStatus;
use rift_music::{GmFamily, program_name};
use rodio::{Decoder, Sink};

#[allow(dead_code)]
#[path = "engine.rs"]
mod engine;

use engine::{CacheTrackInfo, ComposeResult, Engine, RenderResult, SongPatch};

const GOLD: Color32 = Color32::from_rgb(220, 184, 98);
const MINT: Color32 = Color32::from_rgb(126, 224, 158);
const MUTED: Color32 = Color32::from_rgb(144, 158, 145);
const BG: Color32 = Color32::from_rgb(10, 15, 12);
const PANEL: Color32 = Color32::from_rgb(17, 24, 19);
const INK: Color32 = Color32::from_rgb(224, 232, 220);

#[derive(Parser, Debug)]
#[command(name = "rift-music-ui", about = "Rift Music Studio")]
struct Cli {
    #[arg(long, default_value = ".")]
    root: PathBuf,
    #[arg(long, default_value = ".cache/osrs-235/cache")]
    cache: PathBuf,
    /// Dev: capture the studio to a PNG and exit.
    #[arg(long)]
    screenshot: Option<PathBuf>,
    /// Dev: render this library id and start playback once the studio opens.
    #[arg(long, hide = true)]
    render_play: Option<String>,
    /// Dev: prefill the compose prompt from a text file and open a new theme.
    #[arg(long, hide = true)]
    compose_prompt_file: Option<PathBuf>,
    /// Dev: start composing as soon as the studio opens.
    #[arg(long, hide = true)]
    compose_now: bool,
    /// Dev: open the delete confirmation for this library id.
    #[arg(long, hide = true)]
    delete_song: Option<String>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Rift Music Studio")
            .with_active(true)
            .with_inner_size([1420.0, 900.0])
            .with_min_inner_size([1040.0, 680.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Rift Music Studio",
        options,
        Box::new(move |cc| {
            let mut studio = Studio::new(
                cc,
                cli.root,
                cli.cache,
                cli.screenshot,
                cli.render_play,
                cli.compose_prompt_file,
            );
            studio.auto_compose = cli.compose_now;
            studio.pending_delete = cli.delete_song;
            Ok(Box::new(studio) as Box<dyn eframe::App>)
        }),
    )
    .map_err(|err| anyhow::anyhow!("{err}"))
}

struct Player {
    output: Option<(rodio::OutputStream, rodio::OutputStreamHandle)>,
    sink: Option<Sink>,
    volume: f32,
}

impl Player {
    fn new() -> Self {
        let output = match rodio::OutputStream::try_default() {
            Ok(output) => Some(output),
            Err(err) => {
                eprintln!("music ui: no audio output ({err})");
                None
            }
        };
        Self {
            output,
            sink: None,
            volume: 0.8,
        }
    }

    fn play(&mut self, path: &Path) -> Result<()> {
        self.stop();
        if self.output.is_none() {
            // The device may not have been ready when the studio opened.
            match rodio::OutputStream::try_default() {
                Ok(output) => self.output = Some(output),
                Err(err) => anyhow::bail!("no audio output device: {err}"),
            }
        }
        let Some((_, handle)) = &self.output else {
            anyhow::bail!("no audio output device");
        };
        let file =
            std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let source = Decoder::new(BufReader::new(file))
            .with_context(|| format!("decoding {}", path.display()))?;
        let sink = Sink::try_new(handle).map_err(|err| anyhow::anyhow!("{err}"))?;
        sink.set_volume(self.volume);
        sink.append(source);
        self.sink = Some(sink);
        eprintln!(
            "music ui: playing {} ({:.1} MB)",
            path.display(),
            std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) as f64 / 1_048_576.0
        );
        Ok(())
    }

    fn available(&self) -> bool {
        self.output.is_some()
    }

    fn stop(&mut self) {
        if let Some(sink) = self.sink.take() {
            sink.stop();
        }
    }

    fn playing(&self) -> bool {
        self.sink.is_some()
    }

    fn set_volume(&mut self, volume: f32) {
        self.volume = volume;
        if let Some(sink) = &self.sink {
            sink.set_volume(volume);
        }
    }
}

struct MetaForm {
    title: String,
    key: String,
    bpm: f64,
    tags: String,
    loops: bool,
}

impl Default for MetaForm {
    fn default() -> Self {
        Self {
            title: String::new(),
            key: String::new(),
            bpm: 120.0,
            tags: String::new(),
            loops: false,
        }
    }
}

#[derive(Clone, Default)]
struct AutoFields {
    title: String,
    key: String,
    bpm: f64,
    bars: u32,
}

struct ComposeForm {
    prompt: String,
    title: String,
    key: String,
    bpm: f64,
    bars: u32,
    seed: u64,
    bank: String,
    loops: bool,
    detected: String,
    auto: AutoFields,
}

impl Default for ComposeForm {
    fn default() -> Self {
        Self {
            prompt: "tribal war drum arena in E dorian, 128 bpm, 24 bars, looping".into(),
            title: String::new(),
            key: String::new(),
            bpm: 0.0,
            bars: 0,
            seed: 0,
            bank: "osrs".into(),
            loops: true,
            detected: String::new(),
            auto: AutoFields::default(),
        }
    }
}

impl ComposeForm {
    /// Fill fields that the user has not edited. `force` is used by the
    /// explicit Detect button and overwrites everything it can infer.
    fn apply_detection(&mut self, analysis: &PromptAnalysis, force: bool) {
        let previous = self.auto.clone();
        let title = analysis.title.clone().unwrap_or_default();
        if force || self.title.trim().is_empty() || self.title == previous.title {
            self.title = title.clone();
        }
        let key = analysis.key.clone().unwrap_or_default();
        if force || self.key.trim().is_empty() || self.key == previous.key {
            self.key = key.clone();
        }
        let bpm = analysis.bpm.unwrap_or(0.0);
        if force
            || self.bpm <= 0.0
            || (previous.bpm > 0.0 && (self.bpm - previous.bpm).abs() < 0.01)
        {
            self.bpm = bpm;
        }
        let bars = analysis.bars.unwrap_or(0);
        if force || self.bars == 0 || (previous.bars > 0 && self.bars == previous.bars) {
            self.bars = bars;
        }
        let lower = self.prompt.to_ascii_lowercase();
        if force || (self.bank == "osrs" && lower.contains("rs3")) {
            self.bank = if lower.contains("rs3") {
                "rs3".into()
            } else {
                "osrs".into()
            };
        }
        if force || (analysis.sections >= 2 && !analysis.loops) {
            self.loops = analysis.loops;
        } else if analysis.loops && !self.loops {
            self.loops = true;
        }
        self.detected = analysis.summary.clone();
        self.auto = AutoFields {
            title,
            key,
            bpm,
            bars,
        };
    }
}

struct NoteDrag {
    index: usize,
    beat_offset: f64,
    key_offset: i32,
}

struct Studio {
    engine: Engine,
    songs: Vec<SongEntry>,
    banks: Vec<BankStatus>,
    selected: Option<String>,
    song: Option<Song>,
    meta: MetaForm,
    compose: ComposeForm,
    dirty: bool,
    undo: Vec<Vec<Note>>,
    selected_note: Option<usize>,
    drag: Option<NoteDrag>,
    snap: f64,
    view_start: f64,
    view_beats: f64,
    part_channel: u8,
    part_program: u8,
    bank: String,
    search: String,
    import_path: String,
    cache_index: u32,
    cache_offset: u32,
    cache_tracks: Vec<CacheTrackInfo>,
    cache_loaded: bool,
    ost_slot: String,
    ost_gain: f32,
    status: String,
    error: Option<String>,
    player: Player,
    last_drop: Option<PathBuf>,
    screenshot: Option<PathBuf>,
    screenshot_requested: bool,
    frames: u32,
    render_rx: Option<Receiver<Result<RenderResult>>>,
    render_started: Option<Instant>,
    play_after_render: bool,
    auto_render_play: Option<String>,
    compose_rx: Option<Receiver<Result<ComposeResult>>>,
    compose_started: Option<Instant>,
    pending_delete: Option<String>,
    delete_files: bool,
    auto_compose: bool,
}

impl Studio {
    fn new(
        cc: &eframe::CreationContext<'_>,
        root: PathBuf,
        cache: PathBuf,
        screenshot: Option<PathBuf>,
        render_play: Option<String>,
        compose_prompt_file: Option<PathBuf>,
    ) -> Self {
        let engine = Engine::open(&root, &cache).unwrap_or_else(|err| {
            eprintln!("music ui: cannot open engine: {err:#}");
            panic!("cannot open the music engine: {err:#}");
        });
        let banks = engine.bank_status();
        let bank = banks
            .iter()
            .find(|bank| bank.id == "osrs" && bank.exists)
            .or_else(|| banks.iter().find(|bank| bank.exists))
            .map(|bank| bank.id.clone())
            .unwrap_or_else(|| "osrs".into());
        let mut studio = Self {
            engine,
            songs: Vec::new(),
            banks,
            selected: None,
            song: None,
            meta: MetaForm::default(),
            compose: ComposeForm::default(),
            dirty: false,
            undo: Vec::new(),
            selected_note: None,
            drag: None,
            snap: 0.25,
            view_start: 0.0,
            view_beats: 32.0,
            part_channel: 0,
            part_program: 24,
            bank,
            search: String::new(),
            import_path: String::new(),
            cache_index: 6,
            cache_offset: 0,
            cache_tracks: Vec::new(),
            cache_loaded: false,
            ost_slot: "select".into(),
            ost_gain: 0.0,
            status: "Ready.".into(),
            error: None,
            player: Player::new(),
            last_drop: None,
            screenshot,
            screenshot_requested: false,
            frames: 0,
            render_rx: None,
            render_started: None,
            play_after_render: false,
            auto_render_play: render_play,
            compose_rx: None,
            compose_started: None,
            pending_delete: None,
            delete_files: false,
            auto_compose: false,
        };
        studio.compose.bank = studio.bank.clone();
        studio.refresh_library();
        if let Some(path) = compose_prompt_file {
            match std::fs::read_to_string(&path) {
                Ok(text) => {
                    studio.compose.prompt = text;
                    studio.detect_compose_fields(false);
                }
                Err(err) => eprintln!(
                    "music ui: cannot read compose prompt {}: {err}",
                    path.display()
                ),
            }
        } else if let Some(first) = studio.songs.first().map(|song| song.id.clone()) {
            studio.select_song(&first);
        } else {
            studio.detect_compose_fields(false);
        }
        Self::style(&cc.egui_ctx);
        studio
    }

    fn style(ctx: &egui::Context) {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = BG;
        visuals.window_fill = PANEL;
        visuals.extreme_bg_color = Color32::from_rgb(7, 11, 9);
        visuals.faint_bg_color = Color32::from_rgb(22, 31, 24);
        visuals.code_bg_color = Color32::from_rgb(8, 13, 10);
        visuals.selection.bg_fill = Color32::from_rgb(83, 116, 72);
        visuals.selection.stroke = Stroke::new(1.0_f32, GOLD);
        visuals.override_text_color = Some(INK);
        ctx.set_visuals(visuals);
        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(8.0, 4.0);
        ctx.set_style(style);
    }

    fn refresh_library(&mut self) {
        self.songs = self.engine.library.songs.clone();
    }

    fn info(&mut self, text: impl Into<String>) {
        self.status = text.into();
        self.error = None;
    }

    fn fail(&mut self, error: impl std::fmt::Display) {
        self.error = Some(error.to_string());
    }

    fn selected_entry(&self) -> Option<&SongEntry> {
        self.selected
            .as_deref()
            .and_then(|id| self.engine.library.get(id))
    }

    fn select_song(&mut self, id: &str) {
        if self.selected.as_deref() == Some(id) {
            return;
        }
        if self.dirty && !self.save_all() {
            return;
        }
        self.player.stop();
        self.drag = None;
        match self.engine.load_song(id) {
            Ok(song) => {
                self.selected = Some(id.to_string());
                self.sync_meta(&song);
                self.view_start = 0.0;
                self.view_beats = song.duration_beats().max(8.0);
                self.song = Some(song);
                self.dirty = false;
                self.undo.clear();
                self.selected_note = None;
                if let Some(entry) = self.engine.library.get(id) {
                    self.bank = entry.bank.clone();
                }
                self.info(format!("Loaded {id}"));
            }
            Err(err) => self.fail(format!("{err:#}")),
        }
    }

    fn sync_meta(&mut self, song: &Song) {
        self.meta.title = song.title.clone();
        self.meta.key = song.key.clone();
        self.meta.bpm = song.bpm;
        self.meta.tags = song.tags.join(", ");
        self.meta.loops = song.loop_end > song.loop_start;
    }

    fn reload_song(&mut self, id: &str) {
        self.selected = None;
        self.select_song(id);
    }

    fn new_song(&mut self) {
        if self.dirty && !self.save_all() {
            return;
        }
        self.player.stop();
        self.selected = None;
        self.song = None;
        self.dirty = false;
        self.undo.clear();
        self.selected_note = None;
        self.detect_compose_fields(false);
        self.info("New theme: describe it, then compose.");
    }

    fn push_undo(&mut self) {
        let Some(song) = &self.song else {
            return;
        };
        self.undo.push(song.notes.clone());
        if self.undo.len() > 64 {
            self.undo.remove(0);
        }
    }

    fn save_all(&mut self) -> bool {
        let Some(id) = self.selected.clone() else {
            return true;
        };
        let Some(song) = self.song.as_ref() else {
            return true;
        };
        let tags = self
            .meta
            .tags
            .split(',')
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>();
        let patch = SongPatch {
            title: Some(self.meta.title.clone()),
            bpm: Some(self.meta.bpm),
            key: Some(self.meta.key.clone()),
            tags: Some(tags),
            prompt: None,
            loops: Some(self.meta.loops),
        };
        if let Err(err) = self.engine.patch_song(&id, patch) {
            self.fail(format!("{err:#}"));
            return false;
        }
        if let Err(err) = self.engine.set_notes(&id, song.notes.clone(), true) {
            self.fail(format!("{err:#}"));
            return false;
        }
        self.dirty = false;
        self.refresh_library();
        self.info(format!("Saved {id}"));
        true
    }

    fn detect_compose_fields(&mut self, force: bool) {
        let analysis = rift_music::compose::analyze_prompt(&self.compose.prompt);
        self.compose.apply_detection(&analysis, force);
        if force {
            if analysis.summary.is_empty() {
                self.info("No recognisable structure in that description.");
            } else {
                self.info(format!("Detected {}", analysis.summary));
            }
        }
    }

    fn start_compose(&mut self) {
        if self.compose_rx.is_some() || self.render_rx.is_some() {
            self.info("Another compose or render is already running...");
            return;
        }
        let prompt = self.compose.prompt.trim().to_string();
        if prompt.is_empty() {
            self.fail("Describe the song first.");
            return;
        }
        let options = ComposeOptions {
            prompt,
            id: None,
            title: (!self.compose.title.trim().is_empty()).then(|| self.compose.title.clone()),
            bpm: (self.compose.bpm > 0.0).then_some(self.compose.bpm),
            key: (!self.compose.key.trim().is_empty()).then(|| self.compose.key.clone()),
            bars: (self.compose.bars > 0).then_some(self.compose.bars),
            seed: (self.compose.seed > 0).then_some(self.compose.seed),
            bank: Some(self.compose.bank.clone()),
            loops: Some(self.compose.loops),
            drums: None,
        };
        let root = self.engine.root.clone();
        let cache = self.engine.cache_path.clone();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let result = (|| -> Result<ComposeResult> {
                let mut engine = Engine::open(&root, &cache)?;
                engine.compose(options)
            })();
            let _ = sender.send(result);
        });
        self.compose_rx = Some(receiver);
        self.compose_started = Some(Instant::now());
        self.error = None;
        self.status = "Composing...".into();
        eprintln!("music ui: compose start");
    }

    fn poll_compose(&mut self) {
        let Some(receiver) = self.compose_rx.take() else {
            return;
        };
        match receiver.try_recv() {
            Ok(result) => {
                let elapsed = self
                    .compose_started
                    .take()
                    .map(|start| start.elapsed().as_secs_f32())
                    .unwrap_or(0.0);
                match result {
                    Ok(result) => {
                        if let Err(err) = self.engine.reload() {
                            self.fail(format!("composed, but reload failed: {err:#}"));
                            return;
                        }
                        self.refresh_library();
                        let id = result.entry.id.clone();
                        self.select_song(&id);
                        eprintln!(
                            "music ui: compose done {} in {:.2}s",
                            result.entry.id, elapsed
                        );
                        if let Some(err) = result.render_error {
                            self.fail(format!("MIDI saved, render failed: {err}"));
                        } else {
                            self.info(format!(
                                "Composed {} ({:.1}s) in {:.1}s",
                                result.entry.title, result.entry.duration, elapsed
                            ));
                        }
                    }
                    Err(err) => self.fail(format!("{err:#}")),
                }
            }
            Err(TryRecvError::Empty) => {
                self.compose_rx = Some(receiver);
            }
            Err(TryRecvError::Disconnected) => {
                self.compose_started = None;
                self.fail("compose worker stopped unexpectedly");
            }
        }
    }

    fn delete_song(&mut self, id: &str) {
        if self.compose_rx.is_some() {
            self.fail("Wait for the current composition to finish before deleting a song.");
            return;
        }
        self.player.stop();
        let delete_files = self.delete_files;
        match self.engine.remove_song(id, delete_files) {
            Ok(removed) => {
                self.refresh_library();
                if self.selected.as_deref() == Some(id) {
                    self.selected = None;
                    self.song = None;
                    self.dirty = false;
                    self.undo.clear();
                    self.selected_note = None;
                }
                if let Some(first) = self.songs.first().map(|song| song.id.clone()) {
                    self.select_song(&first);
                }
                self.info(format!(
                    "Deleted {}{}",
                    removed.title,
                    if delete_files { " and its files" } else { "" }
                ));
            }
            Err(err) => self.fail(format!("{err:#}")),
        }
    }

    fn delete_modal(&mut self, ctx: &egui::Context) {
        let Some(id) = self.pending_delete.clone() else {
            return;
        };
        let title = self
            .engine
            .library
            .get(&id)
            .map(|entry| entry.title.clone())
            .unwrap_or_else(|| id.clone());
        let mut open = true;
        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new("Delete song")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(format!("Remove \"{title}\" from the library?"));
                ui.checkbox(
                    &mut self.delete_files,
                    "Also delete the MIDI and rendered WAV",
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Delete").color(Color32::WHITE))
                                .fill(Color32::from_rgb(154, 62, 50)),
                        )
                        .clicked()
                    {
                        confirm = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if confirm {
            self.delete_song(&id);
            self.pending_delete = None;
        } else if cancel || !open {
            self.pending_delete = None;
        }
    }

    fn render(&mut self) {
        self.start_render(false);
    }

    /// True when the WAV on disk is at least as new as the MIDI and was made
    /// with the currently selected bank.
    fn audio_current(&self) -> bool {
        if self.dirty {
            return false;
        }
        let Some(entry) = self.selected_entry() else {
            return false;
        };
        if self.bank != entry.bank {
            return false;
        }
        let (Some(midi), Some(audio)) = (
            entry.midi_path(&self.engine.root),
            entry.audio_path(&self.engine.root),
        ) else {
            return false;
        };
        let modified = |path: &Path| {
            std::fs::metadata(path)
                .and_then(|metadata| metadata.modified())
                .ok()
        };
        match (modified(&midi), modified(&audio)) {
            (Some(midi), Some(audio)) => audio >= midi,
            _ => false,
        }
    }

    fn start_render(&mut self, play_after: bool) {
        if self.render_rx.is_some() || self.compose_rx.is_some() {
            self.info("Another render or compose is already running...");
            return;
        }
        let Some(id) = self.selected.clone() else {
            return;
        };
        if self.dirty && !self.save_all() {
            return;
        }
        let root = self.engine.root.clone();
        let cache = self.engine.cache_path.clone();
        let bank = self.bank.clone();
        let thread_id = id.clone();
        let thread_bank = bank.clone();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let result = (|| -> Result<RenderResult> {
                let mut engine = Engine::open(&root, &cache)?;
                engine.render_song(&thread_id, Some(&thread_bank))
            })();
            let _ = sender.send(result);
        });
        self.render_rx = Some(receiver);
        self.render_started = Some(Instant::now());
        self.play_after_render = play_after;
        self.error = None;
        self.status = format!("Rendering {id} ...");
        eprintln!("music ui: render start {id} ({bank})");
    }

    fn poll_render(&mut self) {
        let Some(receiver) = self.render_rx.take() else {
            return;
        };
        match receiver.try_recv() {
            Ok(result) => {
                let elapsed = self
                    .render_started
                    .take()
                    .map(|start| start.elapsed().as_secs_f32())
                    .unwrap_or(0.0);
                match result {
                    Ok(result) => {
                        if let Err(err) = self.engine.reload() {
                            self.play_after_render = false;
                            self.fail(format!("render finished, but reload failed: {err:#}"));
                            return;
                        }
                        self.refresh_library();
                        self.bank = result.entry.bank.clone();
                        let bank_name = self
                            .banks
                            .iter()
                            .find(|bank| bank.id == result.entry.bank)
                            .map(|bank| bank.name.clone())
                            .unwrap_or_else(|| result.entry.bank.clone());
                        self.info(format!(
                            "Rendered {} with {} in {:.1}s ({:.1}s audio, notes unchanged)",
                            result.entry.title, bank_name, elapsed, result.stats.duration_seconds
                        ));
                        eprintln!(
                            "music ui: render done {} in {:.2}s",
                            result.entry.id, elapsed
                        );
                        if self.play_after_render {
                            self.play_after_render = false;
                            self.play_rendered();
                        }
                    }
                    Err(err) => {
                        self.play_after_render = false;
                        self.fail(format!("{err:#}"));
                    }
                }
            }
            Err(TryRecvError::Empty) => {
                self.render_rx = Some(receiver);
            }
            Err(TryRecvError::Disconnected) => {
                self.render_started = None;
                self.play_after_render = false;
                self.fail("render worker stopped unexpectedly");
            }
        }
    }

    fn play_rendered(&mut self) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        let Some(file) = entry.audio.clone() else {
            self.fail("Render the song first.");
            return;
        };
        let title = entry.title.clone();
        let path = self.engine.root.join(file);
        match self.player.play(&path) {
            Ok(()) => self.info(format!("Playing {title}")),
            Err(err) => self.fail(format!("{err:#}")),
        }
    }

    fn stop_playback(&mut self) {
        self.player.stop();
        self.info("Playback stopped.");
    }

    fn render_and_play(&mut self) {
        if !self.dirty && self.audio_current() {
            self.play_rendered();
            return;
        }
        self.start_render(true);
    }

    /// Swap the GM instrument for one channel, save the MIDI and audition the
    /// result. Note starts, durations, pitches and velocities are untouched.
    fn set_part_program(&mut self, channel: u8, program: u8) {
        if self.render_rx.is_some() || self.compose_rx.is_some() {
            self.info("Wait for the current render or compose to finish.");
            return;
        }
        self.push_undo();
        let Some(song) = self.song.as_mut() else {
            return;
        };
        let changed = song.set_channel_program(channel, program);
        if changed == 0 {
            return;
        }
        self.dirty = true;
        self.part_channel = channel;
        self.part_program = program;
        self.info(format!(
            "Part ch{channel} -> {} ({changed} notes, placement unchanged)",
            program_name(program)
        ));
        if self.save_all() {
            self.render_and_play();
        }
    }

    fn transpose(&mut self, semitones: i32) {
        let Some(id) = self.selected.clone() else {
            return;
        };
        if !self.save_all() {
            return;
        }
        match self.engine.transpose(&id, semitones) {
            Ok(_) => {
                self.reload_song(&id);
                self.info(format!("Transposed {semitones:+} semitones."));
            }
            Err(err) => self.fail(format!("{err:#}")),
        }
    }

    fn quantize(&mut self) {
        let Some(id) = self.selected.clone() else {
            return;
        };
        if !self.save_all() {
            return;
        }
        match self.engine.quantize(&id, self.snap) {
            Ok(_) => {
                self.reload_song(&id);
                self.info(format!("Quantized to {:.2} beats.", self.snap));
            }
            Err(err) => self.fail(format!("{err:#}")),
        }
    }

    fn assign_ost(&mut self) {
        let Some(id) = self.selected.clone() else {
            return;
        };
        if !self.save_all() {
            return;
        }
        match self.engine.ost_assign(&self.ost_slot, &id, self.ost_gain) {
            Ok(()) => self.info(format!("Assigned {id} to {}", self.ost_slot)),
            Err(err) => self.fail(format!("{err:#}")),
        }
    }

    fn import_file(&mut self, path: &Path) {
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let result = if extension == "mid" || extension == "midi" {
            self.engine
                .import_midi(path, None, self.bank.clone(), None)
                .map(|result| {
                    self.refresh_library();
                    let id = result.entry.id.clone();
                    self.select_song(&id);
                    self.info(format!("Imported {}", result.entry.title));
                })
        } else if ["wav", "ogg", "mp3"].contains(&extension.as_str()) {
            self.engine
                .import_audio(path, None, self.bank.clone(), None, true)
                .map(|entry| {
                    self.refresh_library();
                    let id = entry.id.clone();
                    self.select_song(&id);
                    self.info(format!("Imported {}", entry.title));
                })
        } else {
            self.fail(format!("Unsupported file type: {}", path.display()));
            return;
        };
        if let Err(err) = result {
            self.fail(format!("{err:#}"));
        }
    }

    fn import_path(&mut self) {
        let path = PathBuf::from(self.import_path.trim());
        if path.as_os_str().is_empty() {
            self.fail("Enter a MIDI/WAV/OGG/MP3 path or drop a file.");
            return;
        }
        self.import_file(&path);
    }

    fn refresh_cache(&mut self) {
        match self
            .engine
            .cache_list(self.cache_index, self.cache_offset, 50)
        {
            Ok(tracks) => {
                self.cache_tracks = tracks;
                self.cache_loaded = true;
            }
            Err(err) => self.fail(format!("{err:#}")),
        }
    }

    fn import_cache(&mut self, track: u32) {
        match self
            .engine
            .import_cache_music(self.cache_index, track, None, self.bank.clone())
        {
            Ok(result) => {
                self.refresh_library();
                let id = result.entry.id.clone();
                self.select_song(&id);
                self.info(format!("Imported cache track {track} as {id}"));
            }
            Err(err) => self.fail(format!("{err:#}")),
        }
    }

    fn undo(&mut self) {
        let Some(notes) = self.undo.pop() else {
            self.info("Nothing to undo.");
            return;
        };
        if let Some(song) = self.song.as_mut() {
            song.notes = notes;
            song.sort_notes();
            self.dirty = true;
            self.selected_note = None;
            self.info("Undone.");
        }
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("music_top")
            .frame(egui::Frame::new().fill(PANEL).inner_margin(8.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("RIFT").size(25.0).strong().color(GOLD));
                    ui.label(RichText::new("MUSIC STUDIO").size(18.0).strong().color(INK));
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("OSRS // RS3 // CACHE")
                            .size(10.0)
                            .color(MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Reload").clicked() {
                            if let Err(err) = self.engine.reload() {
                                self.fail(format!("{err:#}"));
                            } else {
                                self.banks = self.engine.bank_status();
                                self.refresh_library();
                                self.info("Reloaded library and banks.");
                            }
                        }
                        for bank in &self.banks {
                            let colour = if bank.exists {
                                MINT
                            } else {
                                Color32::from_rgb(180, 88, 72)
                            };
                            ui.label(
                                RichText::new(format!(
                                    "{} {}",
                                    bank.id,
                                    if bank.exists { "OK" } else { "MISS" }
                                ))
                                .size(10.0)
                                .color(colour),
                            );
                        }
                    });
                });
            });
    }

    fn library_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("music_library")
            .resizable(true)
            .default_width(292.0)
            .width_range(230.0..=420.0)
            .frame(egui::Frame::new().fill(PANEL).inner_margin(10.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("LIBRARY");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("New theme").clicked() {
                            self.new_song();
                        }
                    });
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("filter title, tag, prompt"),
                );
                ui.separator();
                let query = self.search.to_ascii_lowercase();
                egui::ScrollArea::vertical()
                    .id_salt("library_scroll")
                    .auto_shrink([false, false])
                    .max_height(390.0)
                    .show(ui, |ui| {
                        let songs = self.songs.clone();
                        for entry in songs {
                            if !query.is_empty()
                                && !entry.title.to_ascii_lowercase().contains(&query)
                                && !entry.tags.join(" ").to_ascii_lowercase().contains(&query)
                                && !entry.prompt.to_ascii_lowercase().contains(&query)
                            {
                                continue;
                            }
                            let selected = self.selected.as_deref() == Some(entry.id.as_str());
                            ui.horizontal(|ui| {
                                let row_width = (ui.available_width() - 24.0).max(80.0);
                                let response =
                                    ui.add(
                                        egui::Button::new(
                                            RichText::new(&entry.title)
                                                .size(13.0)
                                                .color(if selected { BG } else { INK }),
                                        )
                                        .fill(if selected { GOLD } else { Color32::TRANSPARENT })
                                        .min_size(Vec2::new(row_width, 0.0)),
                                    );
                                if response.clicked() {
                                    self.select_song(&entry.id);
                                }
                                if ui.small_button("x").on_hover_text("Delete song").clicked() {
                                    self.pending_delete = Some(entry.id.clone());
                                    self.delete_files = false;
                                }
                            });
                            ui.label(
                                RichText::new(format!(
                                    "{} | {} | {:.0} BPM | {:.0}s",
                                    entry.id, entry.key, entry.bpm, entry.duration
                                ))
                                .size(10.0)
                                .color(Color32::from_rgb(186, 198, 184)),
                            );
                        }
                    });
                ui.separator();
                ui.collapsing("Import", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.import_path)
                            .hint_text("/path/to/song.mid or .ogg"),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Import file").clicked() {
                            self.import_path();
                        }
                        if ui.button("Drop zone").clicked() {
                            self.info("Drop a MIDI/WAV/OGG/MP3 file onto the window.");
                        }
                    });
                });
                ui.collapsing("Cache tracks", |ui| {
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("cache_index")
                            .selected_text(if self.cache_index == 6 {
                                "music 6"
                            } else {
                                "jingles 11"
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.cache_index, 6, "music 6");
                                ui.selectable_value(&mut self.cache_index, 11, "jingles 11");
                            });
                        if ui.button("Load").clicked()
                            || (!self.cache_loaded && self.cache_tracks.is_empty())
                        {
                            self.refresh_cache();
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("<").clicked() {
                            self.cache_offset = self.cache_offset.saturating_sub(50);
                            self.refresh_cache();
                        }
                        if ui.button(">").clicked() {
                            self.cache_offset = self.cache_offset.saturating_add(50);
                            self.refresh_cache();
                        }
                        ui.label(
                            RichText::new(format!("at {}", self.cache_offset))
                                .size(9.0)
                                .color(MUTED),
                        );
                    });
                    egui::ScrollArea::vertical()
                        .max_height(180.0)
                        .show(ui, |ui| {
                            let tracks = self.cache_tracks.clone();
                            for track in tracks {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{:>3}:{:<4} {}",
                                            track.index,
                                            track.track,
                                            track.name.as_deref().unwrap_or("")
                                        ))
                                        .size(10.0),
                                    );
                                    if ui.small_button("import").clicked() {
                                        self.import_cache(track.track);
                                    }
                                });
                            }
                        });
                });
                ui.collapsing("SoundFonts", |ui| {
                    if ui.button("Rescan").clicked() {
                        self.banks = self.engine.bank_status();
                    }
                    for bank in &self.banks {
                        ui.label(
                            RichText::new(format!(
                                "{}: {} ({} presets)",
                                bank.id,
                                if bank.exists { "ready" } else { "missing" },
                                bank.presets.unwrap_or(0)
                            ))
                            .size(10.0)
                            .color(if bank.exists {
                                MINT
                            } else {
                                MUTED
                            }),
                        );
                    }
                });
            });
    }

    fn inspector_panel(&mut self, ctx: &egui::Context) {
        if self.song.is_none() {
            return;
        }
        egui::SidePanel::right("music_inspector")
            .resizable(true)
            .default_width(276.0)
            .width_range(230.0..=390.0)
            .frame(egui::Frame::new().fill(PANEL).inner_margin(10.0))
            .show(ctx, |ui| {
                ui.heading("INSPECTOR");
                ui.separator();
                let mut changed = false;
                ui.label(RichText::new("Song").size(11.0).color(GOLD));
                changed |= ui.text_edit_singleline(&mut self.meta.title).changed();
                ui.horizontal(|ui| {
                    ui.label("BPM");
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut self.meta.bpm)
                                .speed(0.5)
                                .range(20.0..=260.0),
                        )
                        .changed();
                });
                ui.horizontal(|ui| {
                    ui.label("Key");
                    changed |= ui.text_edit_singleline(&mut self.meta.key).changed();
                });
                changed |= ui.text_edit_singleline(&mut self.meta.tags).changed();
                changed |= ui.checkbox(&mut self.meta.loops, "loop").changed();
                if changed {
                    self.dirty = true;
                }
                if ui.button("Apply metadata").clicked() && self.save_all() {
                    self.info("Metadata saved.");
                }
                ui.separator();
                if let Some(note) = self.selected_note.and_then(|index| {
                    self.song
                        .as_mut()
                        .and_then(|song| song.notes.get_mut(index))
                }) {
                    ui.label(RichText::new("Selected note").size(11.0).color(GOLD));
                    let mut note_changed = false;
                    ui.horizontal(|ui| {
                        ui.label("start");
                        note_changed |= ui
                            .add(
                                egui::DragValue::new(&mut note.start)
                                    .speed(0.05)
                                    .range(0.0..=4096.0),
                            )
                            .changed();
                    });
                    ui.horizontal(|ui| {
                        ui.label("length");
                        note_changed |= ui
                            .add(
                                egui::DragValue::new(&mut note.duration)
                                    .speed(0.05)
                                    .range(0.02..=64.0),
                            )
                            .changed();
                    });
                    ui.horizontal(|ui| {
                        ui.label("MIDI key");
                        note_changed |= ui
                            .add(
                                egui::DragValue::new(&mut note.key)
                                    .speed(1.0)
                                    .range(0..=127),
                            )
                            .changed();
                    });
                    ui.horizontal(|ui| {
                        ui.label("velocity");
                        note_changed |= ui
                            .add(
                                egui::DragValue::new(&mut note.velocity)
                                    .speed(1.0)
                                    .range(1..=127),
                            )
                            .changed();
                    });
                    ui.horizontal(|ui| {
                        ui.label("program");
                        note_changed |= ui
                            .add(
                                egui::DragValue::new(&mut note.program)
                                    .speed(1.0)
                                    .range(0..=127),
                            )
                            .changed();
                    });
                    ui.horizontal(|ui| {
                        ui.label("channel");
                        note_changed |= ui
                            .add(
                                egui::DragValue::new(&mut note.channel)
                                    .speed(1.0)
                                    .range(0..=15),
                            )
                            .changed();
                    });
                    note_changed |= ui.checkbox(&mut note.percussion, "percussion").changed();
                    if note_changed {
                        self.dirty = true;
                    }
                    if ui.button("Delete note").clicked() {
                        self.push_undo();
                        if let Some(song) = self.song.as_mut()
                            && let Some(index) = self.selected_note
                            && index < song.notes.len()
                        {
                            song.notes.remove(index);
                            song.sort_notes();
                            self.selected_note = None;
                            self.dirty = true;
                        }
                    }
                } else {
                    ui.label(
                        RichText::new("Click a note in the roll to inspect it.")
                            .size(10.0)
                            .color(MUTED),
                    );
                }
                ui.separator();
                let mut part_change = None;
                if let Some(song) = self.song.as_ref() {
                    ui.label(RichText::new("Parts").size(11.0).color(GOLD));
                    ui.label(
                        RichText::new(
                            "Pick a GM instrument to swap this part's sound. Pitch, timing and velocity stay fixed.",
                        )
                        .size(9.0)
                        .color(MUTED),
                    );
                    let mut parts: BTreeMap<(u8, bool), (u8, usize, bool)> = BTreeMap::new();
                    for note in &song.notes {
                        let percussion = note.percussion || note.channel == 9;
                        let entry = parts
                            .entry((note.channel, percussion))
                            .or_insert((note.program, 0, false));
                        if entry.1 > 0 && entry.0 != note.program {
                            entry.2 = true;
                        }
                        if entry.1 == 0 {
                            entry.0 = note.program;
                        }
                        entry.1 += 1;
                    }
                    let ready = self.render_rx.is_none() && self.compose_rx.is_none();
                    for ((channel, percussion), (program, notes, mixed)) in parts {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("ch{:02}", channel))
                                    .size(10.0)
                                    .color(GOLD),
                            );
                            if percussion {
                                ui.label(
                                    RichText::new(format!("GM drum kit · {notes} notes"))
                                        .size(9.0)
                                        .color(MUTED),
                                );
                            } else {
                                let mut selected = program;
                                let mut picked = false;
                                let selected_text = if mixed {
                                    "mixed programs".to_string()
                                } else {
                                    format!("{:03} {}", program, program_name(program))
                                };
                                ui.add_enabled_ui(ready, |ui| {
                                    egui::ComboBox::from_id_salt(("part_program", channel))
                                        .selected_text(selected_text)
                                        .width(152.0)
                                        .show_ui(ui, |ui| {
                                            egui::ScrollArea::vertical()
                                                .id_salt(("part_program_scroll", channel))
                                                .max_height(260.0)
                                                .show(ui, |ui| {
                                                    for candidate in 0..=127u8 {
                                                        if candidate % 8 == 0 {
                                                            ui.label(
                                                                RichText::new(
                                                                    GmFamily::from_program(candidate)
                                                                        .name(),
                                                                )
                                                                .size(9.0)
                                                                .strong()
                                                                .color(MUTED),
                                                            );
                                                        }
                                                        if ui
                                                            .selectable_value(
                                                                &mut selected,
                                                                candidate,
                                                                format!(
                                                                    "{:03}  {}",
                                                                    candidate,
                                                                    program_name(candidate)
                                                                ),
                                                            )
                                                            .clicked()
                                                        {
                                                            picked = true;
                                                        }
                                                    }
                                                });
                                        });
                                });
                                ui.label(
                                    RichText::new(format!("{notes} notes")).size(9.0).color(MUTED),
                                );
                                if picked && (selected != program || mixed) {
                                    part_change = Some((channel, selected));
                                }
                            }
                        });
                    }
                }
                if let Some((channel, program)) = part_change {
                    self.set_part_program(channel, program);
                }
                ui.separator();
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Delete song").color(Color32::from_rgb(238, 180, 168)),
                        )
                        .fill(Color32::from_rgb(74, 36, 31)),
                    )
                    .clicked()
                    && let Some(id) = self.selected.clone()
                {
                    self.pending_delete = Some(id);
                    self.delete_files = false;
                }
            });
    }

    fn compose_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(18.0);
        ui.label(
            RichText::new("COMPOSE A THEME")
                .size(20.0)
                .strong()
                .color(GOLD),
        );
        ui.label(
            RichText::new("Describe a mood or paste a full programme note. The engine reads sections, timings, roman numerals, chords and instruments, writes editable MIDI, then renders the WAV.")
                .size(11.0)
                .color(MUTED),
        );
        ui.add_space(8.0);
        let prompt_response = ui.add(
            egui::TextEdit::multiline(&mut self.compose.prompt)
                .desired_rows(5)
                .desired_width(f32::INFINITY)
                .hint_text(
                    "Paste a one-line prompt or a full programme note with sections, timings, chords and instruments.",
                ),
        );
        if prompt_response.changed() {
            self.detect_compose_fields(false);
        }
        if !self.compose.detected.is_empty() {
            ui.label(
                RichText::new(format!("Detected: {}", self.compose.detected))
                    .size(10.0)
                    .color(MINT),
            );
        } else {
            ui.label(
                RichText::new(
                    "Title, BPM, key and bars fill automatically when the text names them.",
                )
                .size(10.0)
                .color(MUTED),
            );
        }
        egui::Grid::new("compose_grid")
            .num_columns(4)
            .spacing([10.0, 8.0])
            .show(ui, |ui| {
                ui.label("Title");
                ui.text_edit_singleline(&mut self.compose.title);
                ui.label("Bank");
                let banks = self.banks.clone();
                bank_combo(ui, "compose_bank", &mut self.compose.bank, &banks);
                ui.end_row();
                ui.label("BPM (0 = 100)");
                ui.add(
                    egui::DragValue::new(&mut self.compose.bpm)
                        .range(0.0..=260.0)
                        .speed(1.0),
                );
                ui.label("Bars (0 auto)");
                ui.add(
                    egui::DragValue::new(&mut self.compose.bars)
                        .range(0..=2048)
                        .speed(1.0),
                );
                ui.end_row();
                ui.label("Key (blank auto)");
                ui.text_edit_singleline(&mut self.compose.key);
                ui.label("Seed (0 auto)");
                ui.add(egui::DragValue::new(&mut self.compose.seed).speed(1.0));
                ui.end_row();
                ui.label("Loop");
                ui.checkbox(&mut self.compose.loops, "loop the rendered track");
                ui.label("");
                ui.label("");
                ui.end_row();
            });
        ui.add_space(8.0);
        let compose_ready = self.compose_rx.is_none() && self.render_rx.is_none();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    compose_ready,
                    egui::Button::new(RichText::new("COMPOSE + RENDER").strong()).fill(GOLD),
                )
                .clicked()
            {
                self.start_compose();
            }
            if ui
                .add_enabled(compose_ready, egui::Button::new("Detect from text"))
                .clicked()
            {
                self.detect_compose_fields(true);
            }
            if let Some(start) = self.compose_started {
                ui.spinner();
                ui.label(
                    RichText::new(format!(
                        "composing... {:.1}s",
                        start.elapsed().as_secs_f32()
                    ))
                    .size(10.0)
                    .color(GOLD),
                );
            }
        });
        ui.add_space(18.0);
        ui.separator();
        ui.label(
            RichText::new("Or open a song from the library.")
                .size(11.0)
                .color(MUTED),
        );
    }

    fn editor_panel(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(10.0))
            .show(ctx, |ui| {
                if self.song.is_none() {
                    self.compose_panel(ui);
                    return;
                }
                ui.horizontal(|ui| {
                    ui.heading("PIANO ROLL");
                    ui.separator();
                    if ui.button("Save").clicked() {
                        self.save_all();
                    }
                    if ui.button("Undo").clicked() {
                        self.undo();
                    }
                    let render_ready = self.render_rx.is_none();
                    if ui
                        .add_enabled(render_ready, egui::Button::new("Render"))
                        .clicked()
                    {
                        self.render();
                    }
                    if ui
                        .add_enabled(render_ready, egui::Button::new("Render + Play"))
                        .clicked()
                    {
                        self.render_and_play();
                    }
                    if ui.button(if self.player.playing() { "Stop" } else { "Play" }).clicked() {
                        if self.player.playing() {
                            self.stop_playback();
                        } else {
                            self.play_rendered();
                        }
                    }
                    ui.separator();
                    ui.label(RichText::new("sound set").size(10.0).color(MUTED));
                    let banks = self.banks.clone();
                    let sound_ready = self.render_rx.is_none() && self.compose_rx.is_none();
                    let changed = ui
                        .add_enabled_ui(sound_ready, |ui| {
                            bank_combo(ui, "sound_set", &mut self.bank, &banks)
                        })
                        .inner;
                    if changed {
                        let name = banks
                            .iter()
                            .find(|bank| bank.id == self.bank)
                            .map(|bank| bank.name.clone())
                            .unwrap_or_else(|| self.bank.clone());
                        self.info(format!("Sound set: {name} - re-rendering the same notes"));
                        self.render_and_play();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("snap");
                    ui.add(egui::DragValue::new(&mut self.snap).range(0.03..=4.0).speed(0.01));
                    ui.separator();
                    ui.label("part channel");
                    ui.add(egui::DragValue::new(&mut self.part_channel).range(0..=15));
                    ui.label("program");
                    ui.add(egui::DragValue::new(&mut self.part_program).range(0..=127));
                    ui.separator();
                    if ui.button("- zoom").clicked() {
                        self.view_beats = (self.view_beats * 1.25).min(512.0);
                    }
                    if ui.button("+ zoom").clicked() {
                        self.view_beats = (self.view_beats * 0.8).max(4.0);
                    }
                    if ui.button("fit").clicked() {
                        self.view_start = 0.0;
                        self.view_beats = self
                            .song
                            .as_ref()
                            .map(|song| song.duration_beats())
                            .unwrap_or(32.0)
                            .max(4.0);
                    }
                    if ui.button("transpose +1").clicked() {
                        self.transpose(1);
                    }
                    if ui.button("transpose -1").clicked() {
                        self.transpose(-1);
                    }
                    if ui.button("quantize").clicked() {
                        self.quantize();
                    }
                });
                ui.label(
                    RichText::new("Click empty grid to add a note, drag a note to move it, right-click to erase.")
                        .size(10.0)
                        .color(MUTED),
                );
                ui.add_space(4.0);
                self.piano_roll(ui);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("OST slot");
                    ui.text_edit_singleline(&mut self.ost_slot);
                    ui.label("gain");
                    ui.add(egui::DragValue::new(&mut self.ost_gain).range(0.0..=1.0).speed(0.01));
                    if ui.button("Assign to slot").clicked() {
                        self.assign_ost();
                    }
                });
            });
    }

    fn piano_roll(&mut self, ui: &mut egui::Ui) {
        let Some(song) = self.song.clone() else {
            return;
        };
        let song = &song;
        let duration = song.duration_beats().max(8.0);
        let (min_key, max_key) = key_range(song);
        let available = ui.available_size();
        let desired = Vec2::new(available.x.max(320.0), (available.y - 92.0).max(260.0));
        let (response, painter) = ui.allocate_painter(desired, Sense::click_and_drag());
        let rect = response.rect;
        painter.rect_filled(rect, 4.0, Color32::from_rgb(8, 12, 10));
        let view_beats = self.view_beats.clamp(2.0, 4096.0);
        let view_start = self.view_start.clamp(0.0, (duration - 1.0).max(0.0));
        let key_count = (max_key - min_key + 1) as f32;
        let key_height = (rect.height() / key_count).max(2.0);
        let x_of = |beat: f64| {
            rect.left() + ((beat - view_start) / view_beats).clamp(0.0, 1.0) as f32 * rect.width()
        };
        let beat_of = |x: f32| {
            view_start + ((x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * view_beats
        };
        let y_of = |key: u8| {
            rect.bottom() - ((key.saturating_sub(min_key)) as f32 + 0.5) / key_count * rect.height()
        };
        let key_at = |y: f32| {
            let ratio = (1.0 - (y - rect.top()) / rect.height()).clamp(0.0, 1.0);
            (min_key as f32 + ratio * key_count)
                .floor()
                .clamp(0.0, 127.0) as u8
        };

        for section in &song.sections {
            let x0 = x_of(section.start);
            let x1 = x_of(section.end);
            if x1 <= x0 {
                continue;
            }
            let fill = if section.name.contains("chorus") || section.name.contains("climax") {
                Color32::from_rgba_unmultiplied(50, 88, 58, 42)
            } else {
                Color32::from_rgba_unmultiplied(35, 48, 39, 34)
            };
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x0, rect.top()), Pos2::new(x1, rect.bottom())),
                0.0,
                fill,
            );
            painter.text(
                Pos2::new(x0 + 4.0, rect.top() + 4.0),
                Align2::LEFT_TOP,
                &section.name,
                FontId::proportional(10.0),
                MUTED,
            );
        }
        for beat in (view_start.floor() as i32..=(view_start + view_beats).ceil() as i32).step_by(4)
        {
            let x = x_of(beat as f64);
            painter.line_segment(
                [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                Stroke::new(1.0_f32, Color32::from_rgb(31, 43, 35)),
            );
            painter.text(
                Pos2::new(x + 2.0, rect.bottom() - 10.0),
                Align2::LEFT_BOTTOM,
                format!("{beat}"),
                FontId::proportional(9.0),
                MUTED,
            );
        }
        for key in min_key..=max_key {
            if key % 12 == 0 {
                let y = y_of(key);
                painter.line_segment(
                    [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                    Stroke::new(1.0_f32, Color32::from_rgb(27, 38, 30)),
                );
                painter.text(
                    Pos2::new(rect.left() + 3.0, y - 1.0),
                    Align2::LEFT_BOTTOM,
                    format!("C{}", key as i32 / 12 - 1),
                    FontId::proportional(9.0),
                    MUTED,
                );
            }
        }

        let mut hit = None;
        for (index, note) in song.notes.iter().enumerate().rev() {
            let x0 = x_of(note.start);
            let x1 = x_of(note.end());
            let y = y_of(note.key);
            let note_rect = Rect::from_min_max(
                Pos2::new(x0, y - key_height * 0.42),
                Pos2::new((x1).max(x0 + 2.0), y + key_height * 0.42),
            );
            if response.hovered()
                && let Some(pointer) = response.hover_pos()
                && note_rect.contains(pointer)
            {
                hit = Some(index);
            }
            let selected = self.selected_note == Some(index);
            if selected {
                painter.rect_filled(note_rect.expand(1.5), 2.0, Color32::WHITE);
            }
            painter.rect_filled(note_rect, 2.0, channel_colour(note.channel));
        }
        if let Some(index) = hit {
            if let Some(pointer) = response.hover_pos()
                && let Some(note) = song.notes.get(index)
            {
                painter.text(
                    Pos2::new(pointer.x + 8.0, pointer.y - 8.0),
                    Align2::LEFT_BOTTOM,
                    format!("key {} vel {}", note.key, note.velocity),
                    FontId::proportional(10.0),
                    INK,
                );
            }
        }

        let pointer = response.interact_pointer_pos();
        if response.drag_started()
            && let Some(pointer) = pointer
            && let Some(index) = hit.or_else(|| note_at(song, &x_of, &y_of, &key_height, pointer))
        {
            let note = song.notes[index];
            self.push_undo();
            self.selected_note = Some(index);
            self.drag = Some(NoteDrag {
                index,
                beat_offset: note.start - beat_of(pointer.x),
                key_offset: note.key as i32 - key_at(pointer.y) as i32,
            });
        }
        if response.dragged()
            && let Some(pointer) = pointer
            && let Some(drag) = &self.drag
        {
            let index = drag.index;
            let new_start = snap_to(beat_of(pointer.x) + drag.beat_offset, self.snap).max(0.0);
            let new_key = (key_at(pointer.y) as i32 + drag.key_offset).clamp(0, 127) as u8;
            if let Some(song) = self.song.as_mut()
                && let Some(note) = song.notes.get_mut(index)
            {
                note.start = new_start;
                note.key = new_key;
                self.dirty = true;
            }
        }
        if response.drag_stopped() {
            self.drag = None;
            if let Some(song) = self.song.as_mut() {
                song.sort_notes();
            }
        }
        if response.clicked()
            && let Some(pointer) = pointer
        {
            if let Some(index) = note_at(song, &x_of, &y_of, &key_height, pointer) {
                self.selected_note = Some(index);
            } else {
                let start = snap_to(beat_of(pointer.x), self.snap).max(0.0);
                let key = key_at(pointer.y);
                self.push_undo();
                let note = Note {
                    start,
                    duration: self.snap.max(0.125) * 2.0,
                    key,
                    velocity: 96,
                    channel: self.part_channel,
                    program: self.part_program,
                    bank: if self.part_channel == 9 { 128 } else { 0 },
                    percussion: self.part_channel == 9,
                };
                if let Some(song) = self.song.as_mut() {
                    let start = note.start;
                    let key = note.key;
                    song.notes.push(note);
                    song.sort_notes();
                    self.selected_note = song
                        .notes
                        .iter()
                        .rposition(|candidate| candidate.start == start && candidate.key == key);
                    self.dirty = true;
                }
            }
        }
        if response.secondary_clicked()
            && let Some(pointer) = pointer
            && let Some(index) = note_at(song, &x_of, &y_of, &key_height, pointer)
        {
            self.push_undo();
            if let Some(song) = self.song.as_mut()
                && index < song.notes.len()
            {
                song.notes.remove(index);
                song.sort_notes();
                self.selected_note = None;
                self.dirty = true;
            }
        }
        let wheel = ui.input(|input| input.raw_scroll_delta.y);
        if response.hovered() && wheel != 0.0 {
            let factor = if wheel > 0.0 { 0.85 } else { 1.18 };
            self.view_beats = (self.view_beats * factor).clamp(4.0, 512.0);
        }
        self.view_start = self
            .view_start
            .clamp(0.0, (duration - self.view_beats.min(duration)).max(0.0));
    }
}

impl eframe::App for Studio {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frames += 1;
        self.poll_render();
        self.poll_compose();
        if self.auto_compose {
            self.auto_compose = false;
            self.start_compose();
        }
        if let Some(id) = self.auto_render_play.take() {
            self.select_song(&id);
            self.render_and_play();
        }
        if let Some(path) = self.screenshot.clone() {
            let mut captured = None;
            ctx.input(|input| {
                for event in &input.events {
                    if let egui::Event::Screenshot { image, .. } = event {
                        captured = Some(image.clone());
                    }
                }
            });
            if let Some(image) = captured {
                let mut rgba = image::RgbaImage::new(image.width() as u32, image.height() as u32);
                for (x, y, pixel) in rgba.enumerate_pixels_mut() {
                    let source = image.pixels[(y as usize) * image.width() + x as usize];
                    *pixel = image::Rgba([source.r(), source.g(), source.b(), source.a()]);
                }
                if let Err(err) = rgba.save(&path) {
                    eprintln!("music ui screenshot {}: {err}", path.display());
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if self.frames > 5 && !self.screenshot_requested {
                self.screenshot_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
        }
        // File drops: accept the same formats as the CLI importer.
        let dropped = ctx.input(|input| input.raw.dropped_files.clone());
        for file in dropped {
            if let Some(path) = file.path
                && self.last_drop.as_deref() != Some(path.as_path())
            {
                self.last_drop = Some(path.clone());
                self.import_file(&path);
            }
        }

        self.top_bar(ctx);
        self.library_panel(ctx);
        self.inspector_panel(ctx);
        egui::TopBottomPanel::bottom("music_status")
            .frame(egui::Frame::new().fill(PANEL).inner_margin(6.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("volume").size(10.0).color(MUTED));
                    let mut volume = self.player.volume;
                    if ui
                        .add(egui::Slider::new(&mut volume, 0.0..=1.0).show_value(false))
                        .changed()
                    {
                        self.player.set_volume(volume);
                    }
                    ui.separator();
                    if let Some(start) = self.compose_started {
                        ui.spinner();
                        ui.label(
                            RichText::new(format!(
                                "Composing... {:.1}s",
                                start.elapsed().as_secs_f32()
                            ))
                            .size(11.0)
                            .color(GOLD),
                        );
                    } else if let Some(start) = self.render_started {
                        ui.spinner();
                        ui.label(
                            RichText::new(format!(
                                "Rendering... {:.1}s",
                                start.elapsed().as_secs_f32()
                            ))
                            .size(11.0)
                            .color(GOLD),
                        );
                    } else if let Some(error) = &self.error {
                        ui.label(
                            RichText::new(error)
                                .size(11.0)
                                .color(Color32::from_rgb(238, 124, 104)),
                        );
                    } else {
                        ui.label(RichText::new(&self.status).size(11.0).color(MINT));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(if self.player.available() {
                                "audio ready"
                            } else {
                                "audio off"
                            })
                            .size(10.0)
                            .color(if self.player.available() { MINT } else { MUTED }),
                        );
                    });
                });
            });
        self.editor_panel(ctx);
        self.delete_modal(ctx);
        ctx.request_repaint_after(std::time::Duration::from_millis(120));
    }
}

fn snap_to(value: f64, snap: f64) -> f64 {
    if snap <= 0.0 {
        value
    } else {
        (value / snap).round() * snap
    }
}

/// SoundFont/instrument-set selector. Returns true only when the user picked a
/// different installed bank. Missing registry entries stay visible but
/// disabled, so the reason a bank cannot be used is obvious.
fn bank_combo(ui: &mut egui::Ui, id: &str, current: &mut String, banks: &[BankStatus]) -> bool {
    let selected_name = match banks.iter().find(|bank| bank.id == *current) {
        Some(bank) if !bank.exists => format!("{} (missing)", bank.name),
        Some(bank) => bank.name.clone(),
        None => current.clone(),
    };
    let mut chosen = None;
    egui::ComboBox::from_id_salt(id)
        .selected_text(selected_name)
        .width(190.0)
        .show_ui(ui, |ui| {
            for bank in banks {
                let text = if bank.exists {
                    bank.name.clone()
                } else {
                    format!("{} (missing)", bank.name)
                };
                let response = ui
                    .add_enabled_ui(bank.exists, |ui| {
                        ui.selectable_label(*current == bank.id, text)
                    })
                    .inner;
                if response.clicked() && *current != bank.id {
                    chosen = Some(bank.id.clone());
                }
                let hover = match bank.presets {
                    Some(presets) => format!("{presets} presets\n{}", bank.path),
                    None => bank.path.clone(),
                };
                response.on_hover_text(hover);
            }
        })
        .response
        .on_hover_text(
            "Swap the SoundFont instrument set. MIDI notes, placements and GM program assignments stay unchanged.",
        );
    if let Some(bank) = chosen {
        *current = bank;
        true
    } else {
        false
    }
}

fn key_range(song: &Song) -> (u8, u8) {
    let mut min = 48u8;
    let mut max = 84u8;
    for note in &song.notes {
        min = min.min(note.key);
        max = max.max(note.key);
    }
    let min = min.saturating_sub(2).max(24);
    let max = max.saturating_add(2).min(108);
    if max.saturating_sub(min) < 24 {
        (min.saturating_sub(6), max.saturating_add(6).min(120))
    } else {
        (min, max)
    }
}

fn note_at(
    song: &Song,
    x_of: &dyn Fn(f64) -> f32,
    y_of: &dyn Fn(u8) -> f32,
    key_height: &f32,
    pointer: Pos2,
) -> Option<usize> {
    for (index, note) in song.notes.iter().enumerate().rev() {
        let x0 = x_of(note.start);
        let x1 = x_of(note.end()).max(x0 + 2.0);
        let y = y_of(note.key);
        let note_rect = Rect::from_min_max(
            Pos2::new(x0, y - key_height * 0.42),
            Pos2::new(x1, y + key_height * 0.42),
        );
        if note_rect.contains(pointer) {
            return Some(index);
        }
    }
    None
}

fn channel_colour(channel: u8) -> Color32 {
    match channel {
        0 => GOLD,
        1 => Color32::from_rgb(222, 145, 84),
        2 => Color32::from_rgb(90, 143, 220),
        3 => Color32::from_rgb(92, 194, 164),
        4 => Color32::from_rgb(128, 190, 102),
        5 => Color32::from_rgb(190, 132, 222),
        9 => Color32::from_rgb(224, 92, 82),
        _ => Color32::from_rgb(170, 180, 168),
    }
}
