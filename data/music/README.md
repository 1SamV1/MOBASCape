# Music data

- `library.json` is the editable song catalogue. New compositions default to
  100 BPM unless a prompt or field overrides it. Composed MIDI is written to
  `data/music/midi/`; rendered WAVs live in the gitignored
  `.cache/music/audio/`.
- `soundfonts.json` names local SoundFont files. The files themselves are
  never committed. Put them at:
  - `.cache/soundfonts/osrs.sf2`
  - `.cache/soundfonts/rs3.sf2`
  - `.cache/soundfonts/gm.sf2` (optional fallback)
- `../music.json` remains the game's OST slot book. The music engine adds a
  `file` key to a slot when you assign a rendered song.

Run from the repository root:

```sh
cargo run -p rift-music-tool -- serve
cargo run -p rift-music-tool -- compose "petrified jungle battle in D minor, 32 bars" --assign match
cargo run -p rift-music-tool -- soundfonts list
```

SoundFonts and cache audio are Jagex-derived. Keep them out of git and only
use material you are allowed to use locally.
