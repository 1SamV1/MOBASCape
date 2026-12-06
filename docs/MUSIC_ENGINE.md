# Music engine

`rift-music` is the separate music engine for MobaScape. It composes original
MIDI, renders it through an OSRS, pre-RS3/RS3 or General MIDI SoundFont, keeps a
song library, browses the cache OST, and hot-loads finished songs into the
running client.

It is a development tool and an MCP server. It is not part of the simulation,
and it never adds gameplay logic to the client.

## 1. Legal boundary

The repository ships **code and metadata only**.

- SoundFonts are Jagex-derived or third-party material. They live under
  `.cache/soundfonts/` and are gitignored.
- Rendered WAVs live under `.cache/music/` and are gitignored.
- MIDI composed by the engine is original work and is safe to keep under
  `data/music/midi/` when you want to share or version a song.
- Cache tracks are read from `.cache/osrs-235/cache` at runtime. Exporting one
  is for local remixing only; do not commit the export.

The engine never downloads a bank silently. `soundfont fetch` is an explicit
command with a URL you choose.

## 2. Layout

```
crates/music/                  MIDI model, composer, SF2 render, library, OST
crates/music-tool/             rift-music CLI + MCP stdio server + studio UI
data/music/library.json        song catalogue (original metadata)
data/music/soundfonts.json     local bank names and paths
data/music/midi/<id>.mid       composed or imported editable MIDI
.cache/music/audio/<id>.wav    rendered/prepared playable track
.cache/music/cache/<i>_<t>.mid cache-track exports
.cache/music/sfx/<id>.wav      rendered cache synth effects
.cache/soundfonts/*.sf2        user-supplied SoundFonts
```

## 3. Build and run

```sh
cargo build -p rift-music-tool --release

# Human CLI
target/release/rift-music soundfonts list
target/release/rift-music compose "petrified jungle battle in D minor, 32 bars" --assign match
target/release/rift-music library
target/release/rift-music ost status

# MCP server (stdio)
target/release/rift-music serve
```

Run from the repository root, or pass `--root /path/to/MobaScape` and
`--cache /path/to/cache`.

### Music Studio UI

The studio is a separate standalone AppImage:

```sh
tools/appimage/build-music.sh
dist/MobaScape-Music-Studio-x86_64.AppImage
# or install it:
tools/appimage/build-music.sh --install
```

It contains `rift-music-ui` and `rift-music` only — no game client, splash or
game process. It still uses the checkout as its workspace for
`data/music/library.json`, `data/music.json` and the local
`.cache/soundfonts`, `.cache/music` folders. Use the installed **MobaScape
Music Studio** desktop entry or pass the AppImage path directly. It opens a
dark OSRS-styled studio with:

- the song library and live filter;
- prompt composer with bank, key, BPM, bars, seed and loop controls;
- automatic field detection: pasting a description fills the title, BPM, key
  and bar count, and shows a short detection summary; **Detect from text**
  reapplies it after manual edits;
- a piano roll: click empty space to add a note, drag to move it, right-click
  to erase, hover for key/velocity, and inspect start/length/velocity/program
  in the right panel;
- save, undo, transpose, quantize, render, render-and-play, and OST assignment;
- a **sound set** selector in the piano-roll toolbar lists every installed
  SoundFont. Picking a different bank re-renders the same MIDI and starts
  playback without moving or changing any notes; missing registry banks stay
  visible but disabled;
- the **Parts** inspector assigns a General MIDI program to each channel
  independently. Choosing an instrument re-renders that part with the new
  sound while preserving every note's pitch, start, length, velocity and bank;
  the percussion channel stays a GM drum kit. If a channel contains mixed
  programs, the row shows `mixed programs` and picking one unifies the part;
- delete a song from the library or inspector, with a confirmation dialog and
  an optional "also delete MIDI and WAV" checkbox;
- cache track browsing/import and SoundFont status;
- drag-and-drop MIDI/WAV/OGG/MP3 import.

`--screenshot <png>` is a development flag that captures the studio and exits.
Composition and rendering both run on worker threads, so the piano roll stays
responsive even for a five-minute arrangement. If the rendered WAV is already
newer than the MIDI for the selected bank, **Render + Play** reuses it
immediately instead of rendering again. The status bar shows compose/render
time, playback and whether an audio device is available.

The UI uses the same library, MIDI and rendering paths as the CLI and MCP
server, so edits are immediately available to the game and the MCP tools.

## 4. SoundFont setup

The tool expects these local files by default:

| Bank id | Category | Path |
|---|---|---|
| `osrs` | OSRS | `.cache/soundfonts/osrs.sf2` |
| `rs3` | RS3 / pre-RS3 | `.cache/soundfonts/rs3.sf2` |
| `gm` | fallback | `.cache/soundfonts/gm.sf2` |

Use `data/music/soundfonts.json` to add more banks or change paths. The
SoundFont must be General MIDI compatible: the composer writes GM program
numbers (0–127, drums on channel 9).

```sh
# See what is installed and whether it loads
rift-music soundfonts list

# Inspect/classify presets: GM family + OSRS timbre
rift-music soundfonts presets osrs --query strings --limit 20

# Explicit download of a direct SF2 URL into the configured path
rift-music soundfonts fetch osrs --url https://example.invalid/osrs.sf2

# Local file also works
rift-music soundfonts fetch rs3 /path/to/pre-rs3.sf2 --force
```

Community OSRS and pre-RS3 soundbanks exist on Rune-Server, Musical Artifacts
and archive projects. They are not redistributable with this repository; put
them in `.cache/soundfonts/` yourself. Starting points (verify the licence and
use them only locally):

- OSRS GM soundfont archive: <https://www.musical-artifacts.com/artifacts/6871>
- OSRS soundbank thread: <https://rune-server.org/threads/204-soundbank-data-sf2-format.702247/>
- Pre-RS3 soundfont thread: <https://rune-server.org/threads/772-pre-rs3-soundfont-release.659967/>
- RS3 music archive (finished audio): <https://archive.org/details/runescape-music>

Do not use `soundfont fetch` with a link you do not have permission to use.

If no bank is installed, composing still saves the MIDI. Rendering returns a
clear error telling you where the bank belongs. `compose_song` reports the entry
with `rendered: false` and a `render_error` instead of failing the whole draft.

### RS3 finished audio

RS3 music is mostly recorded audio rather than MIDI. Use:

```sh
rift-music import-audio /path/to/track.ogg --bank rs3 --title "City of Senntisten"
```

WAV, OGG and MP3 are decoded through `rodio`, converted to stereo 16-bit WAV
under `.cache/music/audio/`, trimmed, and catalogued. That finished track can
then be assigned to an OST slot exactly like a rendered composition.

## 5. Compose from a prompt

```sh
rift-music compose "mysterious crypt in A minor, 24 bars, loop" --bank osrs
rift-music compose "triumphant radiant victory fanfare, 110 bpm" --assign victory
rift-music compose "tribal jungle chase at 150 bpm" --seed 42 --json
```

New songs default to **100 BPM** unless the prompt or a field names another
tempo. Existing songs keep their saved BPM.

The prompt parser understands:

- moods: battle/combat, mysterious/dark/spooky, triumphant/victory, sad/defeat,
  tribal/jungle, desert, menu/login, calm/forest, adventure (default);
- keys: `D minor`, `F# major`, `A dorian`, `E phrygian`, and the other modes;
- tempo: `140 bpm` or `at 140`;
- length: `16 bars`;
- `loop` / `looping`;
- `no drums` / `without percussion`;
- `rs3` selects the rs3 bank hint;
- `called <title>` / `titled <title>`.

Everything is deterministic. The same prompt and seed produce the same MIDI.
Change the seed for a variation.

### Long-form programme notes

The same parser accepts a full description. A prompt file is the easiest way
to pass one:

```sh
rift-music analyze --prompt-file song.txt
rift-music compose --prompt-file song.txt --bank osrs
```

`analyze` prints the detected fields without writing anything. It reports the
title, BPM, key, bars, duration, section count, instruments, chords and a
one-line summary. The studio uses the same analysis to autofill its form while
you type or paste.

The parser reads:

- a title from the first sentence (`<title> is a ...`) or an explicit
  `titled` / `called` phrase;
- tempo, key/mode and time signature from prose (`110 BPM`, `G Dorian`,
  `4/4`);
- labelled sections such as
  `Section A: Opening Cadenza (~16 bars | 0:00-0:35)`;
- section clock ranges, using them to derive bar counts when they agree with
  the written count; the close-out cadenza in the reference example is
  stretched to 14 bars so the piece lands at 5:27 rather than truncating;
- chord symbols (`Gm9`, `Cmaj7/G`, `Ebmaj7`) and roman numerals
  (`I - iv - V7 - vi`, `bVI`, `V7/V`, `I6`, `I64`);
- instrument names from the orchestration prose and tables, mapped to General
  MIDI programs and roles (`lead`, `harmony`, `arp`, `bass`, `pad`, `choir`,
  `percussion`, `timpani`).

Roman numerals are interpreted in the detected key. Plain numerals follow the
mode (`VI` in A minor is F); accidentals are measured from the major scale, so
`bVI` and `bVII` in A minor are F and G. Secondary dominants (`V7/V`) and
inversions (`I6`) are supported. Chord symbols accept ASCII and Unicode
accidentals (`Bb` or `B♭`).

The long-form arranger uses the section map instead of a fixed pop layout:

- a chord plan per section, built from the written progression or a modal
  fallback that uses the vocabulary found in the text (for example G Dorian
  `Gm9` / `Cmaj7/G` with a borrowed `Ebmaj7`);
- sustained strings, pads and choir with open voicings; the beds, arpeggios
  and melody share one upper-structure register per section, and voicings are
  screened to avoid minor seconds and minor ninths;
- bass patterns that follow the section energy and chord roots;
- harp, celesta, piano and guitar arpeggios, including the opening and closing
  cadenzas;
- a four-bar melody cell relayed between the section's lead instruments
  (ocarina -> piano -> nylon guitar), varied by diminution, sequence and
  augmentation with phrase-end fills; every note is snapped to the current
  chord voicing;
- arpeggios that alternate between instruments and patterns, with a safe
  two-octave extension, rests and accents;
- bass patterns that change every two bars rather than repeating one cell;
- long chords re-articulated at their midpoint, with voice-led inversions
  between spans;
- time-signature-aware accompaniment: in 3/4 the bass takes the downbeat and
  the fifth on beats two and three, pizzicato answers on two and three, and a
  light waltz kit uses bass drum on one and snare on two and three;
- a named piano solo/interlude can select the secondary progression from the
  text (for example the relative-minor bridge), while progressions are
  deduplicated by harmonic identity rather than spelling;
- sections can declare a new key (`Section B1: Key Change to C Minor`); prose
  such as `Modulates to E-flat Major` and `Returns to C Minor` also sets the
  section key. The arranger uses that key's progression and writes a MIDI
  key-signature change at the section boundary. A rondo that returns home is
  not dragged back into its middle key by the global midpoint rule. A looping
  modulating piece can end with the dominant of the opening key for a seamless
  restart;
- a global key paragraph can declare a modulation plan, for example
  "opens in E minor, then a major-third downward modulation to C minor
  halfway through before returning to E minor for the loop". The parser
  assigns section keys around the midpoint (or from an explicitly named
  section), writes the key signatures, and adds the return-to-loop key;
- letter-notation blocks (`Bar 1 (Cm): C5(q) G4(8) ...`) are parsed into
  themes with their exact pitches, rhythms and bar-labelled chords. A theme
  labelled `A` is reused by `A'` and `A''`; a counterpoint reprise puts it on
  slow strings/choir above the harpsichord, and a final statement gives it to
  the full ensemble. Untranscribed sections still use the generated melody.
  Notation and tab blocks remain excluded from structural and instrument
  detection so they cannot create phantom sections or patches;
- sustained beds and arpeggios omit chord tones that would sit a minor second
  or a non-dominant tritone against an active notated melody note. The
  functional V7 third/seventh tritone is kept;
- a final section that does not divide evenly into theme phrases ends with a
  held tonic cadence. An explicit `ritardando` / `outro cadence` writes a
  tempo map over the last two bars; the opening tempo is always written at
  beat 0 so MIDI players do not fall back to 120 BPM;
- synth bass, atmosphere/sci-fi FX, orchestral harp and sustained violins are
  mapped to their General MIDI programs (39, 99, 103, 46 and 40), alongside
  harpsichord (6), nylon guitar (24), vibraphone (11), sitar (104),
  String Ensemble 2 / slow strings (49), Pad 4 choir (91) and acoustic bass
  (32);
- wind leads (flute, oboe, clarinet, recorder) sit an octave lower than the
  bright bell register and are velocity-capped, so they blend with the strings
  instead of overpowering them;
- congas, ride bells, china cymbals and toms where the text names them;
- timpani and low choir at the climax;
- a quiet loop tail at the end when the description asks for a seamless loop.

Short prompts still use the original intro/verse/chorus/climax/outro generator
with its fixed palette. Sections carry `start`/`end` beats and an intensity
value. The story returned by the tool lists the key, tempo, sections, palette
and detected harmony.

## 6. Fine tuning

`data/music/midi/<id>.mid` is the source of truth. Edit it with the MCP tools or
the CLI; re-render when the notes are right.

Note times are **quarter-note beats**, not seconds:

```json
{
  "start": 4.0,
  "duration": 0.5,
  "key": 62,
  "velocity": 96,
  "channel": 0,
  "program": 24,
  "bank": 0,
  "percussion": false
}
```

Useful programs for the OSRS palette:

| Role | GM program |
|---|---|
| piano / keys | 0 |
| music box / bells | 10, 14 |
| marimba / xylophone | 12, 13 |
| nylon guitar / pluck | 24, 25 |
| harp | 46 |
| strings / pad | 48, 49, 89 |
| choir | 52 |
| brass / fanfare | 56, 61, 62 |
| flute / pipe | 73, 74, 75 |
| sitar / ethnic pluck | 104 |

MCP/CLI edits:

- `song_get` / `show` — full notes, tempo, sections and analysis;
- `song_set_notes` — add notes, or `replace: true` to rewrite the part;
- `song_patch` / `patch` — title, BPM, key, tags, loop flag;
- `song_transpose` / `transpose`;
- `song_quantize` / `quantize`;
- `render_song` / `render` — re-render after edits.

`render_song` uses 44.1 kHz stereo, enables the SF2 reverb/chorus, and normalizes
the peak to about -1.7 dBFS. The returned stats include duration, peak and RMS.

## 7. Live OST loading

`data/music.json` is still the game's slot book. A slot may now contain:

```json
{
  "index": 6,
  "track": 0,
  "name": "Petrified Jungle",
  "gain": 0.0,
  "file": ".cache/music/audio/petrified_jungle.wav",
  "bank": "osrs"
}
```

The client:

- polls `data/music.json` every 0.5 s;
- swaps the bed when the slot or a WAV's mtime changes, with a crossfade;
- keeps cache-MIDI playback exactly as before when `file` is absent;
- supports custom files for jingles, biomes and champion stings too.

Slots:

- `menu`, `select`, `match`, `combat`, `victory`, `defeat`;
- `biome:<id>` (e.g. `biome:river`);
- `jingle:<name>` (e.g. `jingle:first_blood`);
- `champion:<id>` (creates a `pick_<id>` jingle and maps the champion).

```sh
rift-music ost status
rift-music ost assign match petrified_jungle
rift-music ost assign champion zulrah coil_sting --gain 0.5
rift-music ost assign-cache match --index 6 --track 362 --name "Karamja Jam"
rift-music ost clear match
```

After `render_song`, assigning the same song again refreshes the file and the
running client crossfades to the new render without a restart.

## 8. Cache library and synth effects

```sh
rift-music cache list --index 6 --limit 20
rift-music cache get 362
rift-music cache export 362 --out /tmp/karamja.mid
rift-music cache import 362 --title "Karamja Jam (Rift Mix)"
rift-music cache sounds --limit 20
rift-music cache sound 2498
rift-music cache sound-export 2498
```

- Index 6 is music, index 11 is jingles/fanfares.
- Names are taken from `data/music.json` where the project has one; unknown
  tracks are listed by id. Add a `data/music/cache_names.json` map such as
  `{ "6:362": "Karamja Jam" }` to name more tracks for the library view.
- `cache sound` reports oscillator waveforms, detune, delays, filters, gates,
  delays and a coarse classification (`sine`, `square`, `saw`, `noise`,
  `filtered`, `modulated`, `gated`, `percussive`).
- `cache sound-export` writes a WAV for sampling or for `import_audio`.

## 9. MCP

OpenCode configuration (global or project):

```jsonc
{
  "mcp": {
    "rift-music": {
      "type": "local",
      "command": [
        "/absolute/path/to/MobaScape/target/release/rift-music",
        "--root",
        "/absolute/path/to/MobaScape",
        "serve"
      ],
      "enabled": true
    }
  }
}
```

Claude Desktop-style clients use the same command/args under `mcpServers`.

The server speaks newline-delimited JSON-RPC 2.0 on stdio and logs to stderr.
Tools:

| Area | Tools |
|---|---|
| library | `library_list`, `library_reload`, `library_get`, `library_remove` |
| compose | `analyze_prompt`, `compose_song`, `import_midi`, `import_audio` |
| edit | `song_get`, `song_set_notes`, `song_patch`, `song_set_tempo`, `song_transpose`, `song_quantize`, `song_analyze` |
| render | `render_song` |
| banks | `soundfonts_list`, `soundfont_presets`, `soundfont_fetch` |
| OST | `ost_status`, `ost_assign`, `ost_assign_cache`, `ost_clear` |
| cache | `cache_music_list`, `cache_music_get`, `cache_music_export`, `cache_music_import`, `cache_sound_list`, `cache_sound_get`, `cache_sound_export` |
| help | `help` |

Typical assistant workflow:

1. `soundfonts_list` — check for `osrs.sf2`.
2. `compose_song` — prompt + bank + bars + seed.
3. `song_get` / `song_analyze` — listen conceptually; inspect parts and ranges.
4. `song_set_notes` — fix or add a melody/harmony line.
5. `render_song` — write the WAV.
6. `ost_assign` — hot-load it.
7. `library_list` — keep the catalogue tidy.

The MCP server is a normal local process; no network service or API key is
involved.

## 10. Tests

```sh
cargo test -p rift-music
cargo test -p rift-music-tool
cargo test -p rift-client music::
```

Tests cover MIDI round-trips, tempo maps (including a late ritardando that must
not hide the opening tempo), transposition, quantization, deterministic
composition, long-form section/chord/instrument analysis, notated themes and
rondo key changes, melody-aware harmony, roman numerals and borrowed harmony,
WAV I/O, library/OST edits, MCP initialization,
SoundFont registry defaults, and the client's custom-file pick parsing. SF2
rendering itself is exercised manually when a bank is installed; no Jagex asset
is required in CI.

Manual bank check:

```sh
cargo run -p rift-music-tool -- soundfonts list
cargo run -p rift-music-tool -- compose "calm menu loop in C major, 8 bars"
cargo run -p rift-music-tool -- render <id> --bank gm
```
