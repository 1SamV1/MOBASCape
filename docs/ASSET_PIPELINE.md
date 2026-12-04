# Asset pipeline

This document is the operational guide for getting modern OSRS assets into the
engine. It records what we verified against the pinned cache, what the decoders
currently support, and which external tools are useful when our decoder is not
enough.

## 1. Pinned cache

Development uses **OpenRS2 cache 2392, build 235 (2025-12-17)**:

- `https://archive.openrs2.org/caches/runescape/2392/disk.zip`
- `https://archive.openrs2.org/caches/runescape/2392/keys.json`
- 167 MB compressed cache, 2,668 valid XTEA keys.

Why this snapshot: builds 241+ on OpenRS2 currently report **0 archived XTEA
keys**, which blocks map-location extraction. Build 235 is recent enough to
include modern content and has a complete key set. Do not chase "latest" until
the key situation is understood.

Layout used by the tools:

```
.cache/osrs-235/cache/
  main_file_cache.dat2
  main_file_cache.idx0 ... idx24, idx255
  keys.json
```

The cache is gitignored. The repo ships the reader and tools, not the data.

### Cache 2757 / build 242 note

Cache 2757 / build 242 is a useful **character/model** source (per the
community quickstart), but it is not a permanent "latest" target. If we need
newer character content than 235, treat it as a second, explicitly versioned
source and keep model/sequence IDs and hashes with the asset. Do not mix IDs
from different builds silently.

## 2. Verified cache format

Our Rust reader (`crates/cache`) implements the following. These details were
verified against cache 2392 with Python and RuneLite's cache library.

### Store

- `main_file_cache.dat2`: 520-byte sectors; 512 data bytes + 8-byte header.
- Index file entry: **6 bytes** — 3-byte group length, 3-byte first sector.
- Sector header: `group id` u16, `chunk index` u16, `next sector` u24,
  `next chunk` u8.
- Group header: compression u8, compressed length u32.
- The decompressed length follows, then the compressed payload.
- For encrypted map groups, XTEA starts at **byte 5** (after compression and
  compressed length) and includes the 4-byte decompressed length.
- Compression:
  - `0` none
  - `1` bzip2 — the `BZh<level>` stream header is stripped; prepend `BZh9`
  - `2` gzip — the 8-byte gzip trailer is damaged/foreign; decompress the raw
    deflate stream and ignore the trailer
  - `3` LZMA — implemented with `lzma-rs`, not exercised by cache 2392

### Index map (expected, verified in M0 for the used indices)

| Index | Contents |
|---|---|
| 0 | animation frames |
| 1 | frame sets |
| 2 | configs (underlay 1, identkit 3, overlay 4, object 6, npc 9, item 10, sequence 12, spotanim 13, …) |
| 3 | interfaces |
| 4 | sounds |
| 5 | maps (terrain + locations) |
| 6 | music |
| 7 | models |
| 8 | sprites |
| 9 | textures |
| 255 | reference tables |

Map groups are named `m{x}_{y}` (terrain) and `l{x}_{y}` (locations) and are
stored in pairs; the locations group is `terrain + 1`. `keys.json` gives the
locations group name and XTEA key.

### Reference tables

Index 255 group `i` decompresses to `IndexData` for index `i`:

- protocol 5–7, revision, flags (named, sized)
- archive IDs (delta-encoded), name hashes, CRCs, sizes, revisions
- per-archive file counts and file IDs
- per-file name hashes when named

`Cache::archive_files` splits multi-file archives using the chunk table at the
end of the decompressed group: last byte = chunk count, then `chunks × files × 4`
bytes of cumulative size deltas, then interleaved file data.

## 3. What our decoders support

| Data | Status | Notes |
|---|---|---|
| Terrain | ✅ | 4 planes × 64×64, attribute opcodes, height/overlay/underlay/settings |
| Locations | ✅ | object ID deltas, packed position, shape, rotation, plane |
| Object configs | ✅ | full opcode parser including params and conditional ops |
| Underlay/overlay | ✅ | RGB + texture ID, hide-underlay flag |
| Models type 2 | ✅ | positions, faces, colors, render types, textures, groups |
| Models type 3 | ✅ | positions, faces, colors, textures, groups, v12 normals |
| Models type 1 / old | ❌ | return a clear error; add if a needed model uses them |
| Sequences/frames | ✅ | sequence configs 2/12; frame archives 0; framemaps 1; classic vertex animation |
| Sprites/icons | ✅ | index 8 sprite groups; `rift-tools sprite <id> <out.png>` |
| Textures | ✅ | index 9 definitions → index 8 sprites; `rift-tools texture <id> <out.png>` |
| Sounds | ✅ | index 4 synth effects; `rift-tools sound <id> --out` |
| Music/fanfares | ✅ | indices 6/11 rebuilt as standard MIDI; `rift-tools music <id> --out` |

Model type detection: last two bytes are `ff fd` (type 3), `ff fe` (type 2),
`ff ff` (type 1), otherwise old format. Type 2 and 3 headers are read from the
tail and blocks are addressed by explicit offsets, not sequential parsing.

### Animation format (verified)

- A sequence frame ID is `frame_archive << 16 | frame_file_id`.
- The frame file's first two bytes are its **framemap ID**; load that framemap
  from index 1.
- A frame contains flags (one per framemap group) and short-smart transforms.
- A framemap has per-group types and vertex-group labels. Types: 0 = translate
  root/group, 1 = translate, 2 = rotate, 3 = scale, 5 = alpha (ignored).
- Sequence frame lengths are client ticks of 20 ms. The client interpolates
  between the current and next frame.
- Animaya (sequence opcode 13/15) is decoded and applied. See §3b below.

Commands:

```sh
cargo run -p rift-tools -- npc 23
cargo run -p rift-tools -- sequence 222
cargo run -p rift-tools -- animate 7744 222
cargo run -p rift-tools -- animate 7744 219
```

### Music format (verified)

- Cache index 6 holds music, index 11 short fanfares/jingles.
- A track is column-oriented: all event opcodes, then a delta-time varint per
  event, then per-controller value columns, then tempo bytes. The last three
  bytes are track count and ticks-per-quarter.
- `crates/cache/src/music.rs` rebuilds a standard MIDI file from those columns
  (the OpenRS `Track.java` algorithm). 855 of 859 index-6 groups in the pinned
  cache decode; the four missing groups are absent or malformed.
- The client parses the MIDI and streams it through a small oscillator synth;
  nothing is rendered to disk or committed.
- `data/music.json` picks the menu, select, match, victory and defeat tracks
  and the first-blood/streak/shutdown/objective fanfares.

Commands:

```sh
cargo run -p rift-tools -- music 0 --out /tmp/login.mid
cargo run -p rift-tools -- music 362 --out /tmp/karamja.mid
cargo run -p rift-tools -- music-list --index 11
```

## 3b. Animaya (skeletal animations)

Modern bosses use Animaya instead of classic vertex-group frames. The decoder
lives in `crates/cache/src/animaya.rs` and follows the client's `Animaya`,
`Skeleton`, `Bone` and `Frames` classes:

| Cache location | Contents |
|---|---|
| Sequence config (index 2 / archive 12) | opcode 13: `anim_maya_id` packed as `group << 16`; opcode 15: start/end frame |
| Index 22 archive `anim_maya_id >> 16`, file 0 | skeleton id, curve target enum, bone/matrix index, channel enum, keyframes |
| Framemap (index 1) tail | `u16` bone count, `u8` matrix count, then per bone an `i16` parent and per matrix 16 floats (bind matrix) plus 3 auxiliary floats |
| Model (index 7) type 3 | when the Animaya header flag is set, a per-vertex list of `(bone index, weight)` pairs after the vertex skin bytes |

A posed frame builds a local matrix per bone from rotation/translation/scale
curves, composes parents, and sums `weight / 255 × (bind⁻¹ × world)` matrices
over each vertex. Curve tangents are read but evaluated linearly, which is
visually sufficient at the engine's 30 Hz tick. `AnimationClip::load` attaches
a `MayaClip`, and `Model::animated_positions` returns its skinned cache-space
vertices. If an archive is missing or malformed the clip falls back to its
classic frames (or the rest pose), with a warning.

Verified with `rift-tools animate 49298 10337` (Vardorvis idle) and an in-engine
screenshot: model 49298 now animates and renders as the axe-wielding boss
instead of a static mesh.

## 4. Working commands

```sh
cargo run -p rift-tools -- cache-info
cargo run -p rift-tools -- terrain 44 47
cargo run -p rift-tools -- locations 44 47
cargo run -p rift-tools -- underlay 50
cargo run -p rift-tools -- overlay 16
cargo run -p rift-tools -- object 1282
cargo run -p rift-tools -- find-object tree --limit 10
cargo run -p rift-tools -- model 1715
cargo run -p rift-tools -- export-obj 1715 /tmp/tree.obj
cargo run -p rift-tools -- terrain-obj 44 47 /tmp/terrain.obj
```

Use Blender to inspect exported OBJs quickly:

```sh
blender /tmp/tree.obj
```

## 5. External fallback tools

Use these to unblock or cross-check our decoder. They are not runtime
dependencies.

- **osrscachereader** (JS, BSD-2-Clause): cache reading, model/GLTF export,
  animation loading, XTEA. Good for a second opinion on model/sequence layout.
- **RuneLite cache library** (Java, BSD-2-Clause): the reference for model,
  terrain, location, config, sequence, and sprite decoders.
- **OpenRS2**: cache snapshots, keys, reference tables, archive metadata.
- **OSRS Environment Exporter**: terrain + placed objects to glTF. The tested
  older combo is exporter 2.4.2 + cache 1703/build 219; newer caches can produce
  malformed geometry with older decoders. Verify one region visually.
- **rs-map-viewer**: scene and collision decoding reference.
- **RuneLite Model Exporter**: meshes and sampled OBJ animation frames to
  `.runelite/models/`; disable animation smoothing when collecting source
  frames.
- **RuneMonk**: inspection; animation lists can lag the cache.
- **skelspanels.com/sprites**: PNG sprites if cache sprite decoding is not ready.
  Record the pack date/snapshot so IDs stay traceable.

Known caveats from the community quickstart:

- Modern content may use **Animaya** animations; our type 3 decoder reads the
  flag but does not yet apply Animaya data.
- The inspected glTF exporter bakes animation into morph targets without an
  editable skeleton. Our engine uses vertex animation frames, so this is fine for
  playback but not for retargeting.
- A successful file export does not prove correctness. Verify colours, textures,
  and animation visually against the game.

## 6. Ground texture scrape

The terrain and grass arrays now resolve their source sprites directly from
the pinned cache (index 9 texture definition → index 8 sprite): grass IDs
`129, 203, 18, 197, 195, 205`, base-layer IDs
`129 (grass), 32 (dirt), 10 (stone), 38 (sand), 1 (water), 126 (path)`.
A clean checkout therefore renders cache ground without any exported PNGs.

`assets/osrs-ground/*.png` remains an override/fallback for art experiments.
To regenerate that folder, scrape the cache (never commit it):

```sh
cargo run -p rift-tools -- dump-textures --out assets/cache-scrape --sprites
cp assets/cache-scrape/textures/texture_0129.png assets/osrs-ground/grass.png
cp assets/cache-scrape/textures/texture_0203.png assets/osrs-ground/grass_lush.png
cp assets/cache-scrape/textures/texture_0018.png assets/osrs-ground/grass_dry.png
cp assets/cache-scrape/textures/texture_0197.png assets/osrs-ground/grass_steppe.png
cp assets/cache-scrape/textures/texture_0195.png assets/osrs-ground/grass_dire.png
cp assets/cache-scrape/textures/texture_0205.png assets/osrs-ground/grass_straw.png
```

The base terrain array keeps `grass, dirt, stone, sand, water, path`. The six
grass variants are loaded separately into a 512px mirror-tiled array (classic,
lush, dry, steppe, dire, straw) so the grass pattern repeats every four tiles
instead of every one and a half, with no mirror seams.

Terrain vertices also carry a packed cache ground identity: the low byte is
the grass variant, bits 8–15 are an overlay texture ID, and bits 16–23 are
its blend weight. Textured overlay definitions (common in the biome pockets
and paths) are sampled from the 256-layer cache texture array at a 128-unit
world repeat; underlays in this cache are colour-only.

## 7. Visual verification checklist

For every new asset class:

1. Export one asset (e.g. a tree, an NPC, one terrain region).
2. Compare silhouette, scale, colours, and facing against RuneLite or an OSRS
   screenshot.
3. If animated, play the full sequence and check looping and root motion.
4. Record cache ID, model ID, sequence ID, and source build in the PR/test note.
5. Check the asset in engine space: 1 tile = 128 units, height ×8, Y flipped.

## 8. Legal and distribution

Jagex owns the cache and assets. This repository does **not** include them.
Users must obtain their own cache and run the extractor locally. Do not
redistribute extracted assets, cache files, or screenshots of game assets in the
repo. Keep the repository private until the distribution policy is decided.
