# MobaScape

A 5v5 MOBA built on a custom Rust engine, inspired by modern Old School RuneScape
for its visual identity. Server-authoritative, data-driven, and
designed for fast-paced low-team-count matches.

> Status: **M5.6 Biome map + Dota style presentation, plus interface stage 3
> steps A, B and 1 through 15 assembled for review**. The cache reader,
> terrain/location/model/sequence decoders, animated NPCs, a 5x5 Karamja block,
> A* pathfinding with collision, hold-to-steer, a bitmap-font HUD, auto-attacks,
> a Q/W/E/R kit with mana/cooldowns/XP/gold, twenty data-driven champions, a
> 131-item OSRS shop with cache-baked icons, tooltips and six inventory slots,
> passive gold and
> fountain healing, three lanes with towers/inhibitors/shielded nexus,
> inhibitor respawn and super minions, minion waves, jungle camps with team
> buffs, brush/fog of war, a fogged minimap with click-to-pan, and a win
> condition are working. **117HD Core** adds sRGB-correct sun/ambient
> lighting, per-face model normals, smooth terrain lighting, a sky with
> clouds, height fog, static and unit blob shadows, and dynamic
> ability/fountain point lights. **M5.1** adds a 1024px sun shadow map with
> PCF, dynamic player/structure/camp casters, alternating shadow updates, and
> baked contact AO. The **UI pass** adds an OSRS-style Fountain Shop window
> with categories, item cards, detail/buy/sell panes, real item icons and tab
> sprites, plus HUD objectives, team, resource, event-log, inventory, and
> shop-button panels. **M5.3/M5.4** adds seamless terrain color smoothing,
> procedural ground detail, and an offscreen post pass with FXAA, color
> grading, and dithering. **M5.5** replaces the cheap glow with a full HDR
> bloom chain (Rgba16Float scene target, bright pass, separable Gaussian,
> ACES tonemap) and samples real OSRS ground sprites from a mipmapped texture
> array. **M5.6** rebuilds the map as a two-sided rift: eight regional biome
> pockets inspired from OSRS regions (dark magic, vampires, ogres, goblins on
> the dire side; human cities, elven lands, gnome stronghold on the radiant
> side), a diagonal river with three bridge crossings, a 282x282 white castle
> perimeter wall with corner bases in the bottom-left and top-right, three
> diagonal lanes, tree lines down every lane, a shadow (not tinted) fog of war,
> and a Dota style scoreboard, unit tooltip, minimap viewport and biome label.
> The interface branch adds stage 3 in `crates/ui`: a cache-backed theme,
> scale by fit, the placing/collapse pass, and every component through the
> assembled whole, accepted at PR #1. Stage 4 has started: `--ui-live` reads
> the live score strip, ability bar, minimap, objectives, unit plates, chat,
> kill feed, shop, shop tooltip, announcements, death overlay (with real
> damage breakdown bars), team frames (now including the player with a
> cache-baked portrait), a click-selected target panel, the
> six-slot inventory, the live gold count from the match, cache-baked OSRS
> item icons and the cache-terrain minimap picture. Every `HudState` slice now
> reads live data. The live shop
> overlay switches categories, scrolls the expanded item list, selects and
> buys items, calls the delivery guard when purchases are stored, and the
> assembled inventory's Shop button opens it. Under
> `--ui-live` the assembled interface owns the screen and the legacy HUD is
> not built. The old HUD remains the running default and its legacy grid still
> shows six entries per
> category while the last interaction gaps and final parity are finished.
> Release on the 680M measures p50 7.4 ms / 134 fps at 1280×720 and p50
> 13.0 ms / 77 fps at 1920×1008 with `--render-scale auto` (0.91×,
> 1746×917), the live interface and the HUD at native resolution. Native
> 1920×1008 scene resolution holds p50 15.3 ms / 66 fps and p95 16.0 ms with
> 4× MSAA and sun shadows. Timestamp queries put the bloom chain at 0.28 ms, post at
> 0.78 ms and the shadow map at 0.05 ms; the scene remains the dominant pass.
> Ground and grass sprites are resolved from the cache at runtime, textured
> cache overlays are blended per tile, the terrain is sculpted with
> deterministic relief, the river surface follows the water mask at 64-unit
> resolution with a depth-biased shallow sheet, three cache-textured wooden
> decks cover the crossings, and 1,839 cache-only plants plus 244 slope
> boulders break up the fields. Combat feedback is cache-native in both HUDs:
> they bake `p11_full`/`p12_full`/`b12_full` from the cache, draw the exact OSRS
> hitmarks (red damage, gold-trimmed max hit, green poison, teal venom, orange
> disease, purple heal, blue miss) with bold numbers stacked down the target,
> tint other champions' hits, and put larger solid team/camp-coloured overhead
> names over health bars with the level chip to the right of the bar. Enemy
> champions also carry the white PK skull and a yellow "NO SAFE" tag. The
> assembled `--ui-live` interface now draws the same hitmarks and camp plates
> through `crates/ui`. The legacy shop, inventory and ability bar use
> cache-rendered item icons and cache champion ability icons, and the old
> external image tree is retired for visuals. See
> [docs/STATUS.md](docs/STATUS.md),
> [docs/UI_ASSETS.md](docs/UI_ASSETS.md) and
> [docs/INTERFACE_STAGE3_REVIEW.md](docs/INTERFACE_STAGE3_REVIEW.md).

## What exists

- `crates/cache` — read-only cache reader:
  - 520-byte sector store, 6-byte index entries, XTEA, gzip/bzip2/LZMA
  - index reference tables, archive splitting with real file IDs
  - terrain (64×64×4), locations, object/NPC/underlay/overlay configs
  - model formats 2 and 3 with flat-shading normals and vertex groups
  - sequences, frames, framemaps, and interpolated vertex animation
  - packed music (index 6) and fanfares (index 11) rebuilt as MIDI
- `crates/sim` — deterministic tile grid, collision, and A* pathfinding
- `crates/tools` — `rift-tools` CLI for cache inspection, OBJ export and
  MIDI dumping
- `crates/music` + `crates/music-tool` — separate music engine:
  prompt-to-MIDI composition, OSRS/RS3 SoundFont rendering, an MCP server,
  a song library, cache track/synth inspection, a standalone
  `MobaScape-Music-Studio-x86_64.AppImage` with a native piano-roll editor,
  and live OST assignment (see [docs/MUSIC_ENGINE.md](docs/MUSIC_ENGINE.md))
- `crates/ui` — interface drawing layer and stage 3 interface: sprites,
  nine-slice panels, bitmap fonts, paragraph wrapping, clipping, whole-number
  scaling, `HudState`, scale by fit, the collapse order, the score strip,
  ability bar, minimap, objectives, team frames, target panel, unit plates,
  inventory, chat, kill feed, announcements, tooltip, shop and death overlay
- `crates/splash` — tiny softbuffer startup splash bundled in the AppImage,
  with the original procedural key art in `tools/appimage/splash.png`
- `crates/client` — native wgpu client: 5x5 Karamja with regional biome
  pockets and a river, animated NPCs, three lanes, towers/inhibitors/nexus,
  minion waves, jungle camps/buffs with aggro and leash, brush/fog of war,
  item shop/inventory, cache-native HUD with OSRS hitmarks, item and ability
  icons, overhead plates, weighted movement with bound/stomp/glide gaits,
  first-blood and shutdown bounties, a TzHaar caldera with the three-phase
  Rift Colossus and its Aegis, river power runes, a Karamja jungle temple,
  a cache-MIDI music bed with a combat layer, a post-match results screen,
  117HD Core lighting/atmosphere, HDR
  bloom, cache-native ground textures, fogged minimap, click-to-move +
  hold-to-steer, auto-attacks, Q, and the stage 3 interface dev screen
- `data/maps/karamja_rift/map.json` — lanes, structures, camps, biome pockets,
  river, a carved caldera with the Rift Colossus, the Karamja jungle temple
  and wave timing
- `docs/INTERFACE_STAGE3_REVIEW.md` — the assembled interface's anchors and
  differences for the reviewer
- `docs/reference` — archived Java-era experiments (not built)

## Requirements

- Rust 1.85+ (developed on 1.97)
- Vulkan / Metal / DX12 capable GPU
- An OSRS cache. Development pins OpenRS2 cache **2392 / build 235** because it
  has a complete XTEA key set. The cache is **not** committed.

## Quick start

```sh
# Download and unpack the pinned cache into .cache/osrs-235/cache
cargo run -p rift-tools -- cache-info

# Inspect Karamja (region 44,47)
cargo run -p rift-tools -- terrain 44 47
cargo run -p rift-tools -- locations 44 47
cargo run -p rift-tools -- find-object tree --limit 5
cargo run -p rift-tools -- find-npc monkey --limit 5
cargo run -p rift-tools -- sequence 222
cargo run -p rift-tools -- animate 7744 222
cargo run -p rift-tools -- model 1715
cargo run -p rift-tools -- sprite 447 /tmp/wood.png
cargo run -p rift-tools -- texture 60 /tmp/leaves.png
cargo run -p rift-tools -- music 362 --out /tmp/karamja_jam.mid
cargo run -p rift-tools -- music-list --index 11

# Music engine: compose, render through a local SF2, and hot-load an OST slot
cargo run -p rift-music-tool -- soundfonts list
cargo run -p rift-music-tool -- compose "calm jungle menu loop in D major, 16 bars" --assign menu
cargo run -p rift-music-tool -- library
tools/appimage/build-music.sh --install            # standalone studio AppImage
cargo run -p rift-music-tool --bin rift-music-ui   # native studio from source
cargo run -p rift-music-tool -- serve              # MCP stdio server

# Render the 5x5 block and open the hero-select screen
cargo run -p rift-client

# Skip hero select with an explicit champion
cargo run -p rift-client -- --champion monkey

# Sound effects but no music bed
cargo run -p rift-client -- --no-music

# Walk the Rift Colossus phases, drop/claim the Aegis and test the revive
cargo run -p rift-client -- --champion monkey --demo-rosh

# Stand in the TzHaar caldera (2848,3020) or the jungle temple (2790,3040)
cargo run -p rift-client -- --champion monkey --spawn 2848 3020

# Visit the JUNGLE crab cove: flying squirrels, monkeys, green geckos and a swimming hippo
cargo run -p rift-client -- --spawn 2807 3007 --distance 1400

# Loop King Awowogei through idle, walk, turn, stop and attack animations
cargo run -p rift-client -- --demo-anim

# Tune the Monkey walk baseline live (0 = frozen arms / no torso strafe)
cargo run -p rift-client -- --demo-anim --walk-arm 0.25 --walk-sway 0.1

# Deterministic combat check: target a dummy and fire Q
cargo run -p rift-client -- --demo-combat

# Pin one OSRS hitmark of every kind over the hero (damage, max hit, poison,
# venom, disease, heal, miss) to check the cache sprites and bold font
cargo run -p rift-client -- --demo-hitsplats

# Enemy champion PK skull + "NO SAFE" tag, and tinted incoming hits
cargo run -p rift-client -- --demo-duel --timescale 4

# The assembled --ui-live interface: same hitmarks, camp plates, PK marker
cargo run -p rift-client -- --ui-live --demo-camp --timescale 4

# Spawn a rival champion for manual Bananarang / Trial by Combat testing
cargo run -p rift-client -- --champion monkey --demo-duel

# Automated Trial by Combat check: R -> Q -> duel result and permanent bonus
cargo run -p rift-client -- --champion monkey --demo-trial --timescale 4

# Fast-forward the lane for tower/minion/nexus verification
cargo run -p rift-client -- --timescale 20

# Teleport to a jungle camp, kill it, and verify the team buff
cargo run -p rift-client -- --demo-camp --timescale 4

# Cast W/E/R and print mana/cooldown/XP state
cargo run -p rift-client -- --demo-kit --timescale 4

# Play a different champion
cargo run -p rift-client -- --champion jad

# Zulrah: three-form venom mage; Skotizo: shadow assassin
cargo run -p rift-client -- --champion zulrah --demo-kit --timescale 4
cargo run -p rift-client -- --champion skotizo --demo-kit --timescale 4

# Blowpipe Ranger: ranged ADC with venom, kiting and a piercing execute
cargo run -p rift-client -- --champion ranger
cargo run -p rift-client -- --champion kree

# Zoom the camera in on the hero (the default distance is 2750 world units)
cargo run -p rift-client -- --distance 1800

# Spawn at a specific map tile (handy for inspecting a watchtower)
cargo run -p rift-client -- --spawn 2911 3032

# Verify watchtower aggro, lock range and target reset
cargo run -p rift-client -- --demo-watchtower

# 117HD Core lighting (default) or the flat classic baseline
cargo run -p rift-client -- --graphics 117hd
cargo run -p rift-client -- --graphics classic

# Benchmark/quality overrides (auto scene scale targets 1.4M pixels)
cargo run --release -p rift-client -- --present-mode immediate --benchmark 8
cargo run --release -p rift-client -- --window-size 1920x1080 --present-mode immediate --benchmark 8
cargo run --release -p rift-client -- --benchmark 8 --gpu-timing   # + per-pass GPU ms
cargo run --release -p rift-client -- --present-mode immediate --msaa 1
cargo run --release -p rift-client -- --window-size 1920x1080 --render-scale 1.0 --present-mode immediate --benchmark 8

# Static models/water distance-cull at 16k by default; tune it
cargo run --release -p rift-client -- --draw-distance 12000 --benchmark 8

# Inspect lighting, normals, albedo, fog, shadows, or AO
cargo run -p rift-client -- --graphics 117hd --debug-view lighting
cargo run -p rift-client -- --graphics 117hd --debug-view normal
cargo run -p rift-client -- --graphics 117hd --debug-view shadow
cargo run -p rift-client -- --graphics 117hd --debug-view ao
cargo run -p rift-client -- --graphics 117hd --shadows off|blob|map
cargo run -p rift-client -- --graphics 117hd --pitch 0.22

# The legacy HUD's item/ability/score icons are cache-native; no external
# image tree is needed. See docs/UI_ASSETS.md.

# Grant gold, open the shop, and buy six items
cargo run -p rift-client -- --demo-shop --timescale 4

# Interface stage 3: the theme sheet, then the assembled interface
cargo run -p rift-client -- --ui-theme-sheet
cargo run -p rift-client -- --ui-layout

# Stage 4: the assembled interface with live match data (press B for the
# shop overlay; the mouse wheel scrolls the 89-item list)
cargo run -p rift-client -- --ui-live

# Verify fountain healing and passive gold
cargo run -p rift-client -- --demo-base --timescale 4

# Destroy an inhibitor, verify super minions and respawn
cargo run -p rift-client -- --demo-inhibitor --timescale 20
```

The cache download is not automated yet; see
[docs/ASSET_PIPELINE.md](docs/ASSET_PIPELINE.md) for the exact URLs and layout.
Put `keys.json` next to `main_file_cache.dat2`, or pass `--keys`.

## Controls (viewer)

- **Hero select**: click a card or press **1-3**; **Enter**/click **Play** to lock in
- **LMB ground tap**: pathfind to the point
- **LMB hold**: steer directly toward the cursor with collision sliding
- **LMB on an enemy**: auto-attack it
- **Q**: fire blast projectile (5 s); King Awowogei throws **Bananarang** (8 s)
- **W**: blink/dash toward the cursor (8 s)
- **E**: heal + shield (12 s)
- **R**: meteor AoE at the cursor (45 s); King Awowogei starts **Trial by Combat** on an enemy champion (90 s)
- **D / F**: battle spells, magic heroes only (Ancient Teleport, Heal Group,
  Vengeance, Ice Barrage, Entangle, Tele Block; see `docs/SPELLS.md`)
- **T**: teleport scroll, a 3 s channel to the allied structure nearest the
  cursor or minimap point (every hero, 80 s)
- **P / C** (main menu): career profile / Rift Codex; `TAB` switches codex tabs, arrows browse
- **G / H**: open the emote / ping wheel; **1-4** choose a slot, **M** mutes its sounds
- After a match: Play of the Game orbit plays first; **Enter / Esc / click** skips to results
- **B**: toggle the Fountain Shop
- **Click a category**: filter shop items
- **Click an item card**: select it; use **Buy** or **Sell** in the detail pane
- **1–6**: quick-buy the matching shop item while the shop is open; with
  the shop closed, read the thrall scroll in that bag slot
- **Click the minimap**: pan the camera to that point (disables follow)
- **Arrow keys**: pan the camera (disables follow)
- **Z / X**: rotate camera
- **Space**: recenter/follow
- `Ctrl` + wheel: zoom (plain wheel is ignored to avoid accidental zoom)
- `Y`: toggle camera follow
- `Esc`: close the shop, or quit

## Design north star

- **OSRS identity, MOBA pacing.** 128-unit tiles, flat per-face shading,
  cache-native models, but 30 Hz authoritative combat and 5v5 match flow.
- **Total conversion.** The client boots into the MOBA; no normal OSRS play.
- **Humans only in production.** Bots fill dev slots and run headless soak tests.
- **Data-driven content.** Champions, abilities, items, maps, waves, and UI live
  in `data/` and hot-reload.
- **Server authority.** The client predicts movement and plays cosmetics; the
  server owns damage, vision, cooldowns, and match state.

## Documentation for agents

Start with [AGENTS.md](AGENTS.md). It defines the rules, repo map, build/test
commands, and how to contribute without breaking determinism or leaking assets.

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- [docs/ASSET_PIPELINE.md](docs/ASSET_PIPELINE.md)
- [docs/ROADMAP.md](docs/ROADMAP.md)
- [docs/STATUS.md](docs/STATUS.md)
- [docs/ENGINE_ROADMAP.md](docs/ENGINE_ROADMAP.md)
- [docs/MAP_FORMAT.md](docs/MAP_FORMAT.md)
- [docs/NETCODE.md](docs/NETCODE.md)
- [docs/SPECTATING.md](docs/SPECTATING.md)
- [docs/MOVEMENT.md](docs/MOVEMENT.md)
- [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md)
- [docs/UI_ASSETS.md](docs/UI_ASSETS.md)
- [docs/KITS.md](docs/KITS.md)
- [docs/DEV_TOOLS.md](docs/DEV_TOOLS.md) — batch screenshots, shader hot reload, F-key debug tools
- [docs/DECISIONS.md](docs/DECISIONS.md)

## License

MIT. OSRS cache data and Jagex assets are not part of this repository and are
not covered by the MIT license. Do not redistribute extracted game assets.
