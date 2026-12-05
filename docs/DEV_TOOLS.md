# Developer tools

Debugging and art-iteration aids built into `rift-client`. None of them
change normal play: they are CLI flags or function keys.

## AppImage launcher (`tools/appimage`)

`tools/appimage/build.sh` writes `dist/MobaScape-x86_64.AppImage`
(`--install` also copies it to `~/Applications` and adds a game menu entry).
The music studio lives in its own AppImage, built by
`tools/appimage/build-music.sh`:

```sh
tools/appimage/build-music.sh            # dist/MobaScape-Music-Studio-x86_64.AppImage
tools/appimage/build-music.sh --install  # ~/Applications + menu entry
```

It contains `rift-music-ui` and `rift-music`, not the game client or splash, so
it never starts the game. Use the Music Studio menu entry or run the AppImage
directly.
The AppImage is splash-first and fast by default. Every launch it:

1. shows the original **Rift is starting** 3D splash immediately;
2. finds the checkout (`$MOBASCAPE_REPO`, then `~/.config/mobascape/repo`,
   then the path baked in at build time, else a folder picker);
3. runs the snapshot client bundled in the AppImage from the checkout root,
   by default with `--ui-live`. It does not run git or cargo on this path;
4. closes the splash when the client presents its first frame (or when the
   splash watchdog expires).

Any arguments replace that default and are passed through. For development:

- `MOBASCAPE_LIVE=1` builds the checkout incrementally and uses that binary
  (no network fetch).
- `MOBASCAPE_UPDATE=1` fast-forwards the upstream branch when the tree is
  clean, then builds and uses the checkout binary.
- `MOBASCAPE_NO_BUILD=1` skips cargo; `MOBASCAPE_NO_SPLASH=1` skips the splash.

If a requested build fails, it runs the last good binary in `target/release`,
then the snapshot bundled in the AppImage. The log is at
`~/.local/state/mobascape/launcher.log` (the previous run's is kept as
`launcher.log.1`). Started without a terminal, the client's own output goes
to that log too, and a crash shows an error dialog with the last lines.
Rebuild the AppImage when the client, splash or artwork changes. It contains
no cache or `assets/` (the OSRS cache stays in `.cache/`).

Packing needs no external tools. `crates/appimage` (`rift-appimage`) writes
the squashfs (gzip, via `backhand`) and appends it to its own runtime
(`rift-appimage-runtime`). The runtime is a standard type-2 layout: `AI\x02`
at ELF offset 8, with the squashfs starting at the end of the ELF section
headers. It extracts once into `~/.cache/rift-appimage/<content hash>`
(older copies are removed) and runs `AppRun`, so FUSE is not needed. A warm
start adds about 20 ms. `--appimage-extract [DIR]`, `--appimage-offset` and
`--appimage-version` behave like the reference runtime's.

## Batch screenshots (`--shots`)

One load, many camera presets, one PNG each, then the client exits.

```sh
cargo run --release -p rift-client -- --champion monkey --ui-live \
  --window-size 1600x900 --present-mode immediate \
  --shots tools/shots/terrain.txt --shot-dir .cache/shots
```

A shot list has one preset per line (`#` starts a comment):

```text
# name      tile_x tile_y [pitch=R] [yaw=R] [distance=U] [view=NAME]
base        2730   3150
low_angle   2860   3000   pitch=0.35 distance=2400
jungle_ao   2830   3080   view=ao
```

- The hero is teleported to the tile and the camera follows it. Options
  that are left out use `--pitch` / `--distance` (or the defaults), with a
  yaw of 0 and the `--debug-view` view.
- `--screenshot-after N` is the warm-up per shot (default 90 frames).
- Use `--present-mode immediate`: with vsync, a hidden or unfocused window
  can stall presentation, and several clients launched at once block each
  other.
- `tools/shots/terrain.txt` covers the base, lane, jungle, river, a low
  angle and an AO view. Six shots take about 12 s, compared with about
  2 minutes per shot before.
- Output goes under `.cache/`, which is gitignored. Screenshots of cache art
  must never be committed.

`--screenshot PATH` now also exits once the frame is written (it used to keep
running until it was killed).

`--cursor X Y` starts with the cursor at that window pixel, for screenshots
of hover states (tooltips, hot buttons). A real mouse over the window
overrides it on its first move.

`--demo-gfx 76,77,78` plays those cache spot animations in a labelled grid
beside the hero, looping, so spell graphics can be checked by eye. Add
`--distance 1500` to bring the camera in. A label ending in `?` failed to
load. The verified ids are listed in [SPELLS.md](SPELLS.md).

`--demo-tower` stands the hero 4 tiles from the nearest red tower one
second in, so tower shots and their Surge hit splashes can be checked.

`--spells ice_barrage,vengeance` picks a magic hero's battle spells (D then
F) by id; without it the lane call's pair is used, and non-magic heroes get
none. `--demo-spells` casts D one second in and F at three seconds, at the
nearest enemy hero. Pair it with `--demo-duel` so there is one beside you:

```sh
target/release/rift-client --ui-live --champion kolodion --distance 1100 \
    --demo-duel --spells vengeance,heal_group --demo-spells \
    --screenshot out.png --screenshot-after 330
```

`--items thrall_ghostly,rune_scimitar` puts items straight into the bag
with their stats. `--demo-thrall` reads the first thrall scroll in the bag
one second in:

```sh
target/release/rift-client --ui-live --champion kolodion --demo-attack \
    --items thrall_ghostly --demo-thrall --screenshot out.png --screenshot-after 900
```

`--demo-fusion abyssal_tentacle` grants gold, opens the shop on Fusions
with that fusion selected, presses Buy every half second (each press buys
the next missing part, the recipe last) until the bag fuses it, then at
four seconds closes the shop and uses its active from its slot:

```sh
target/release/rift-client --ui-live --champion kril --demo-duel \
    --demo-fusion dinhs_bulwark --screenshot out.png --screenshot-after 262
```

On hero select (`--start-select bot`), `--spell-picker 0` or `1` opens the
battle spell picker for D or F, so it can be screenshotted.

`--demo-scroll` reads the teleport scroll (T) toward the middle of the map
half a second in, and logs the channel and the arrival. Take a screenshot
around frame 400 to see the channel, and after frame 760 to see the arrival.

## Shader hot reload

- `--hot-shaders` watches `crates/client/src/scene.wgsl` and recompiles it
  on save (it checks every 15 frames).
- **F5** reloads it on demand, with or without the flag, and reloads
  `data/lighting.json` (ambient, sun, shadow floor, fog-of-war tint, grass,
  `unit_rim`, `shadow_softness`, and `ssao_strength` / `ssao_radius` /
  `ssao_power`; set `ssao_strength` to 0 to turn SSAO off for comparisons).
- The WGSL is parsed and validated with naga first. A broken edit logs the
  naga diagnostic, with line and column, and keeps the old pipelines, so the
  client never panics. The reload rebuilds the scene and water pipelines in
  about 10 ms.
- Only `scene.wgsl` is hot. Rust-side changes (terrain build, meshes) still
  need a rebuild.

## Hotkeys (in the match and in spectator mode)

| Key | Action |
|---|---|
| F1 | Log the hotkey list |
| F2 / Shift+F2 | Next / previous debug view: lit, albedo, normal, lighting, fog, lights, shadow, ao |
| F5 | Reload `scene.wgsl` and `data/lighting.json` |
| F7 | Log the hero tile and camera as a ready-to-paste `--shots` line |
| F9 | Screenshot to `.cache/screenshots/shot-<ms>.png` |
| F10 | Pause or resume the simulation (rendering continues) |

Typical loop: walk to a spot, press F7 and paste the line into a shot list.
Edit `scene.wgsl` and let `--hot-shaders` reload it, or press F5. Then
re-run `--shots` for before/after captures.

## Startup timing

The log prints each startup phase: `startup: cache open`, `scene build`,
`animated scene`, `textures + renderer`, and `first frame after N s`. Use
it to see where load time goes before optimising.

## Combat checks

- `--demo-attack`: park the hero 1,000 units from the nearest jungle camp
  and basic-attack it (attack clip, reach, projectile, impact).
- `--hold-indicator SLOT`: draw the held ability indicator for slot 0-3
  aimed at that camp, as if right mouse were held.
- `--balance-report docs/BALANCE.md`: write the paper balance report
  (effective health, basic and ability DPS, burst, shields, mana per
  rotation at level 1 / rank 1 and level 11 / top ranks) and exit without
  opening a window. Numbers at least 1.35x or at most 0.7x their group's
  median (melee or ranged) are flagged. Re-run after changing champion
  numbers; the model is described at the top of
  `crates/client/src/balance.rs`.
- `--demo-awowogei` (with `--champion monkey`): spawn a rival beside the
  king and cast Bananarang at it (1 s), a Banana Peel under it (3.2 s),
  Greegree (4.4 s) and Vine Swing past it (5.6 s); at 9 s it logs the
  king's health and position, the rival's health and what is still in
  play. With `--fixed-dt 0.016667`: frame ~350 catches the grab, ~392 the
  top of the swing and ~428 the landing.
- `--demo-rosh`: teleport beside the Rift Colossus, force phase 2 and
  phase 3, kill it, claim the dropped Aegis and die once to exercise the
  second life. The log reports health, the drop, the holder and the
  phase transitions.
- `--demo-result` (with `--bots`): fill the score book with hero damage
  and kills, then set the match finished so the `--ui-live` results panel
  can be captured without playing a full match.
- `--mute`: no sound. `--shots` and `--benchmark` are always silent.
- `--no-music`: keep sound effects but leave the cache music bed off. The
  bed follows the screen: menu, hero select, match, victory or defeat.
- `rift-music` is the separate music engine: prompt-to-MIDI, SF2 rendering,
  the song library, cache remixes, and MCP. Use `rift-music serve` for the MCP
  server or `rift-music compose "..." --assign match` for the CLI; see
  `docs/MUSIC_ENGINE.md`.
- `rift-tools music ID --out track.mid` rebuilds a standard MIDI file from
  cache index 6. `--index 11` dumps a fanfare instead. `music-list` decodes
  every group and reports failures and track counts.
- `rift-tools sound ID --out sound.wav` decodes a cache sound effect,
  prints its instruments and writes it as a WAV to audition.
  `rift-tools sounds` decodes all of them and lists every animation
  that plays one; `rift-tools sounds --sequences A,B --out dir` lists
  (and writes) the sounds of particular animations.
- `--demo-ranks SLOT`: level the hero to 7, spend four skill points (Q
  twice, W and R once), leave two unspent so the slots glow, and hold the
  cursor on slot 0-3 so its ability tooltip is in the screenshot.
- Combine with `--screenshot out.png --screenshot-after N` and step `N` to
  capture a projectile in flight.
- `--bots --bot-heroes venenatis,big_frog`: those heroes take the bot
  slots first (blue's allies, then red), so one kit can be watched in a
  bot match.
- `--demo-abilities --demo-nest`: stands the hero 300 short of the
  nearest scenery, lays E on it and walks straight across, logging how
  many frames were spent on tiles that normally block (Web Nest check).
- `--fixed-dt SECONDS` advances every frame by that much game time instead
  of the wall clock, so `--screenshot-after N` lands on the same moment of
  a demo every run (N frames = N x SECONDS). Without it the frame rate,
  and so what frame N shows, changes from run to run. For example
  `--champion pestilent_bloat --demo-abilities --fixed-dt 0.016667
  --screenshot hook.png --screenshot-after 95` catches the Flesh Hook's
  anchor in flight.
- `rift-tools spotanim ID`, `rift-tools spotanims --from A --to B --sheet
  out.png` and `rift-tools skeleton-anims SEQ --model M --sheet out.png`
  inspect projectile graphics and find attack clips.
- `rift-tools model-sheet 9146 o587 o3248 --out props.png` renders cache
  models (or objects, `o` + object id) in a labelled contact sheet with
  their sizes, for picking map props by eye.
- `python3 tools/dress_radiant.py` rewrites the radiant pockets' set
  dressing in `map.json` (places, biome scatters, scenery budgets). It
  checks every placement against lanes, river, camps, structures and pocket
  bounds and writes nothing if one fails. Re-running replaces only the
  radiant entries, so edit the script, run it, then `--shots` to check.

## Existing switches (for reference)

`--debug-view`, `--debug-hud`, `--gpu-timing`, `--benchmark N`,
`--graphics classic`, `--shadows off|blob|map`, `--msaa 1|4`,
`--render-scale`, `--spawn X Y`, `--pitch`, `--distance`, `--timescale`
and the `--demo-*` scenarios are listed in the README.
