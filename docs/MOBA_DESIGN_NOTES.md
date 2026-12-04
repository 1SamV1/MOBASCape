# MOBA design notes

Working notes from the 2026-12-01 feel pass, extended by the 2026-12-02
comeback/readability pass. The goal is to round out the match experience
rather than add another system: make movement read as character, make a
signature ability read as a swoop, give the losing side a brake, and give the
game an audio identity without shipping a single asset.

Every asset named here is read from the pinned OSRS cache at runtime. No cache
bytes, images, models, sounds or music are committed.

## The 2026-12-04 pass: career, codex, Play of the Game and Living Rift

Approved after a second experience research pass. The 2025/26 flow study puts
immediate feedback and skill-linked rewards first; Overwatch/HotS show the
value of a post-match highlight; onboarding clarity remains the biggest MOBA
barrier. This pass adds all four without changing match balance.

| Area | Change | Where |
|---|---|---|
| Career | Local per-champion Rift Mastery (10 tiers, cache skill badges, titles, XP) | `crates/client/src/profile.rs`, `hud/screens.rs::build_profile` |
| Menu | `P` opens the profile; `C` opens the Rift Codex | `main.rs`, `hud/screens.rs` |
| Codex | Two tabs (champions/items), cache icons and the same data the shop uses | `hud/screens.rs::build_codex` |
| POTG | 6 s post-match orbit around the most damaging kill, cache model + fanfare | `animated.rs` highlights, `main.rs::tick_career` |
| Living Rift | 10-minute dawn→day→dusk→night cycle plus a short rain squall | `renderer.rs::set_day_phase/set_weather`, `post.wgsl` |

Mastery XP rewards demonstrated play: kills, assists, CS and hero damage,
plus the win bonus. Matches are banked once (the results panel is recomputed
every frame), saved to the gitignored `.cache/profile.json`. POTG picks the
kill with the highest killer hero damage, keeps the camera on the killer and
hands off to the normal results panel after six seconds; Enter, Escape or a
click skips it.

Living Rift uses the existing sun/fog/sky uniforms rather than new art. Rain
is a post-pass hash streak driven by the previously unused `grade.zw` channels,
so it never covers the UI and costs no extra draw call. The cycle is mild
enough that team colours and danger telegraphs stay readable.

## The 2026-12-04 pass: champions, clarity and audio identity

Follow-up approved by the user after a design review: immediate feedback is
the strongest lever on perceived competence, silhouette clarity beats
spectacle, and adaptive audio should keep critical cues audible. The two new
heroes use cache-only assets; the clarity/audio layers touch every match.

| Area | Change | Where |
|---|---|---|
| Champions | Zulrah (three cache forms, venom/zone/dash/shift) and Skotizo (shadow assassin) | `data/champions/zulrah.json`, `data/champions/skotizo.json` |
| Feedback | Wave-cleared, creep-score and assist banners with cache fanfares and cache icon roles | `animated.rs`, `announcements.rs`, `data/music.json`, `data/ui/theme.json` |
| Audio identity | Per-champion hero-select stings and a lock-in fanfare | `music.rs`, `audio.rs`, `main.rs`, `data/music.json` |
| Ambience | Rate-limited jungle bird and river water cues from cache index 4 | `animated.rs`, `data/sounds.json` |
| Clarity | Transform actions now play their authored cache graphics/sound | `animated/kit_runtime.rs` |

Zulrah's "Coil Shift" cycles the three cache NPC models (2042/2043/2044) and
uses the verified green spotanims 177/178/550-552; Skotizo reads as shadow
through the verified Tele Block purples 342-345 and 559. Both were checked in
engine and tuned until `--balance-report` showed no flags.

## The 2026-12-04 pass: the jungle crab cove

The user asked for the Varlamore rainforest neighbours of the Gemstone Crab to
live in the jungle. All five are cache NPC templates, generated as
non-combat `UnitKind::Ambient` wildlife inside a new `jungle_crab_cove` biome
pocket at the river's middle bend:

- Gemstone Crab (NPC 14779, Animaya idle) as the landmark,
- flying squirrel (14542), squirrel monkey (14566) and gecko (14809) on the
  green bank, with the cache gecko's ochre palette rotated to green,
- pygmy hippo (14550) in the river: its world Y is kept below the waterline
  and faces below that line are clipped, so only the head rides above the
  surface while it paddles a small circuit.

The pocket has its own Jungly 1 match bed in `data/music.json`. The ambient
system stays data-light: only NPC ids, scales, palette swaps and placement
rules are authored; the models, animations and sounds come from the cache. A
shipped-map test asserts the pocket exists.

## The 2026-12-04 pass: expression, adaptive music and the Strangled champion

Approved by the user after a research pass over Riot's emote dev blog, GDC's
juice/readability talks, Dota's announcer packs and OSRS boss music. Everything
below stays inside the cache-only asset rule: only ids and names are authored
in the repo; no cache bytes, WAVs, MIDIs or PNGs are committed.

| Area | Change | Where |
|---|---|---|
| Engine | Decode and apply Animaya skeletal animations | `crates/cache/src/animaya.rs`, `sequence.rs`, `model.rs` |
| Champion | Vardorvis, a bleed/execute melee duelist | `data/champions/vardorvis.json`, `data/items/recommended.json` |
| Expression | Four emotes (G) and four pings (H), with cooldowns, damage-interrupt and mute (M) | `crates/client/src/social.rs`, `animated.rs`, `main.rs`, `crates/ui/src/hud/wheel.rs` |
| Audio | Match bed changes by biome pocket with an 0.8 s debounce and a real A/B fade | `crates/client/src/audio.rs`, `music.rs`, `data/music.json` |
| Audio | Extra objective fanfares: rune, camp, Aegis, four pings | `data/music.json`, `animated.rs` |

### Why these pieces

- **Vardorvis was previously removed because his animations are Animaya.** The
  cache contains the skeletal data in index 22 and the skin weights in model
  49298; decoding it means a modern boss can finally join the roster without
  baking a single frame. His kit uses existing data-driven actions: `bleed`
  on every hit, an axe sweep, a repeating head zone, a two-charge dash with
  `reset_below` + `kill_refund` for executes, and a rooted ultimate whose
  mastery leaves a lingering bleed zone. Cache spotanims 377/1576/1579 carry
  the blood language; cache sounds 7073/7092/7091/7119/7156 are his signature.
- **Expression and strategy are different channels.** Riot's emote post draws
  the line explicitly: pings are communication, emotes are emotion. Both get
  ammo-style cooldowns (4 s / 2.5 s), and taking damage cancels the emote and
  clears its overhead line, so a wheel never covers a teamfight. A wheel can
  be muted locally with M; bots do not see or hear it in this prototype, which
  is flagged as server work in `docs/NETCODE.md`.
- **Music follows place, not just screen.** The match bed crossfades between
  named OSRS tracks for the eight biome pockets (Spooky 2, Morytania, Ogre the
  Top, Deep Wildy, Royale, Camelot, Elven Mist, Gnome Village) with Ambient
  Jungle as the river default. A debounce stops edge thrashing; the old bed
  fades out while the new one fades in and both duck under the combat layer.

## The 2026-12-02 pass: assists, visible bounties and danger

The 2026-12-01 log ended with three open feel gaps: assists only counted on
the scoreboard, a shutdown bounty was invisible until the kill feed printed
it, and nothing at the screen edge told a player they were about to die. The
genre answer is consistent:

- **Assists are part of the economy, not just the stat sheet.** League and
  Dota both pay helpers a share of the kill (50% of the base in League's
  modern formula, split among assistants; Dota's unreliable-gold assist
  pools are more baroque). A helper who sets up a kill should be able to
  finish an item, or the support role quietly starves.
- **A bounty has to be visible before the fight.** The kill-feed line is a
  post-mortem; the target needs to know the enemy carry is worth 300 before
  committing. League surfaces bounties on the scoreboard and in the HUD;
  Dota does it with a gold-tinted streak marker. We put the shutdown gold
  in a dedicated Bounty column so the whole team can read the next target.
- **Low health is a channel, not a number.** Riot's clarity guidance and
  the GDC death-feedback talk both say the player must feel the state
  change, not hunt for it on a bar. A pulsing edge vignette plus a
  heartbeat is the cheapest readable version: it does not move the camera
  or cover the fight, and it is silent above 25%.
- **A new champion is a new question.** The roster had ten melee tanks and
  no committed burrower. The Giant Mole asks "can I make you fight on my
  ground?" rather than "can I out-stat you?": untargetable underground
  movement, ground-break knock-ups and a slow furrow. His counterplay is
  the same as his strength - the landing point is telegraphed by the
  cursor and the tunnel is a straight line.

| Area | Change | Where |
|---|---|---|
| Economy | Assists split half a hero kill's base gold | `animated/score.rs`, `animated.rs` |
| Readability | Bounty column on the Tab scoreboard | `crates/ui/src/hud/scoreboard.rs`, `ui_live.rs` |
| Feel | Red edge pulse and heartbeat under 25% health | `post.wgsl`, `renderer.rs`, `main.rs` |
| Content | The Giant Mole champion, kit, talents and build | `data/champions/giant_mole.json` |
| Content | Mole claw, Moleskin cloak, Mole slippers | `data/items/items.json` |

### Why these numbers

Assist gold uses half of the 300 base hero-kill gold: one helper gets 150,
two get 75 each, three get 50 each. This is deliberately smaller than
League's modern assist pool but larger than a minion wave, and it does not
compound with the shutdown bonus. The killer still gets the full last-hit
gold plus first blood/shutdown, so a solo pick is still the best personal
play; the helper share is what keeps a support's item clock moving.

The Mole's level-1 paper line is 826 effective health, 25 total DPS and 245
burst (the report flags nothing after the first R tuning pass). His ultimate
is a commitment tool, not a free escape: 1400 range, 80 seconds, and a
straight tunnel that can be body-blocked or punished on the landing. The
W max-rank furrow and the R max-rank burning furrow are the mastery
rewards; they turn a clean engage into a zone the enemy has to walk around.

## The 2026-12-02 sixth pass: river runes

Rosh gives the map a central fight; the river still lacked a reason to
rotate through it on ordinary minutes. Dota's river runes are the small,
repeatable answer: two known sites, a visible contest timer, and a reward
that pays a roamer without adding another lane. They also make the river
bridges matter outside the Rosh pull.

This implementation uses the river's own authored polyline, not hardcoded
map coordinates: the sites are the one-third and two-thirds points snapped
to walkable ground. The cycle alternates Bounty and Regeneration so there
is no random reward to learn; the rune is a 60-second window, and the
objective panel and minimap carry the timer. The held marker is the same
cache spot animation the teleport scroll uses, so no new art is shipped.

| Area | Change | Where |
|---|---|---|
| Map | Two river rune sites from the river polyline | `animated.rs` |
| Objective | Bounty (+90 gold, +60 XP) and Regeneration (25% missing) | `animated.rs` |
| Readability | World marker, minimap dot, objectives line | `animated.rs`, `ui_live.rs` |
| Objectives | Rosh phase/health and unclaimed Aegis time | `ui_live.rs` |

## The 2026-12-02 fifth pass: a mobility relic and the Aegis in the map

The item shop already answered burst (Petrify) and control (Sanctify). The
missing counter-verb was **repositioning**: Blink is the genre's classic
"buy an answer to bad positioning" item, and the map needed the dropped
Aegis to stay legible when the camera is elsewhere.

The implementation keeps Blink honest: the target is queued, then resolved
24 steps from the far end back against the actual collision grid, so a
blink into a wall lands at the last walkable tile rather than inside it.
The 30 s cooldown and 700-unit range make it a committed choice, not a
second movement key. The Aegis drop uses the minimap's neutral-camp marks,
so no new map sprite or HUD state is needed for a time-limited objective.

| Area | Change | Where |
|---|---|---|
| Items | Ring of dueling, `blink` active, collision-safe landing | `data/items/items.json`, `animated/gear.rs`, `animated.rs` |
| Readability | Unclaimed Aegis shown as a minimap objective | `ui_live.rs` |

## The 2026-12-02 fourth pass: an answer to healing

The last two item passes added a lot of sustain: regeneration, lifesteal,
second life and a cleanse. That is healthy until every fight becomes two
teams out-sustaining each other. The genre's standard answer is not more
damage but **anti-heal and damage over time** — a threat the support has to
spend a cooldown to answer, and a reason to buy the cleanse.

Ahrim the Blighted is that threat. His basic attacks apply a short heal cut
and venom, his Q and W spread it at range, his E turns the drain into
personal sustain, and his R makes a teamfight's healing window expensive.
The counterplay is explicit: a Holy wrench cleanse, a pre-emptive shield, or
killing him before the storm lands. He is a damage-over-time mage, so the
paper balance model (which counts one hit per ability) undercounts his
zones; the rank tables were tuned to clear the report's burst and DPS bands
anyway.

| Area | Change | Where |
|---|---|---|
| Roster | Ahrim the Blighted, BLIGHT MAGE | `data/champions/ahrim.json` |
| Kit | Heal cut, venom, rot zone, drain, pulsing storm | `data/champions/ahrim.json` |
| Build | `AHRIM` recommended list | `data/items/recommended.json` |

## The 2026-12-02 third pass: the Aegis in hand and music under the fight

Two readability gaps remained after the results screen. The Aegis had an
overhead label but no place in the HUD chrome, so a holder had to look up
from the fight to know the second life was live. And the match bed was one
loop from minute one to the nexus, which flattens the genre's pacing.

The audio references are consistent about two rules: the music should
respond to threat, and it should get out of the way of the sounds that
matter. Lyra drives a 0-1 combat intensity from player damage and nearby
fire; Ghost of Tsushima's threat value gates stems; the practical lesson is
that a **low, continuous combat layer under a ducked match bed** works
better in a busier mix than a full track swap. We used a second looping
cache song for that layer rather than cutting the match theme's phrase.

| Area | Change | Where |
|---|---|---|
| Readability | Aegis chip/bar with cache shield and countdown | `hud.rs`, `ui_live.rs`, `ability_bar.rs` |
| Audio | Combat layer from Attack 1, match bed ducking | `audio.rs`, `data/music.json` |
| Audio | Combat intensity from enemy distance and low health | `main.rs` |

The combat layer is deliberately locked to **visible** enemy champions and
a 900/1500-unit ring, not to a global "in combat" flag: walking past a brush
or a dead lane should not bring the war drums back. The low-health clause
keeps the layer up through a retreat where the player cannot see the
enemy but the fight is not over. On the other side, the match bed ducks only
to 45% of its normal gain, so the melody stays present under the rhythm.

## The 2026-12-02 second pass: closing the match and item counterplay

The first pass ended fights better; the match still ended on a border and a
title. A MOBA's last screen is part of the loop, not decoration: it is where
the player reads what happened, sees who carried, and decides to queue
again. Post-match UX studies and Dota's own post-game tabs agree on the
useful core — K/D/A, damage, gold, CS, items, an MVP, and a single obvious
way back into the game.

The same research applies to the shop. The item roster had plenty of stat
sticks and damage actives, but no way to *answer* a catch: no stasis to dodge
a burst window, no cleanse to break a chain. Those are the item-slot
counterplay verbs in League, Dota and Deadlock, and they make the shop a
live decision rather than a shopping list.

| Area | Change | Where |
|---|---|---|
| Match loop | Results screen with both teams, damage bars, MVP, Play again and Main menu | `crates/ui/src/hud/result.rs`, `ui_live.rs`, `main.rs` |
| Stats | Per-hero damage to heroes on the score book | `animated/score.rs` |
| Items | `stasis` and `cleanse` active types | `item_effects.rs`, `animated/gear.rs` |
| Items | Ring of stone and Holy wrench | `data/items/items.json` |

### Why these pieces

The results panel is deliberately one screen, not a tabbed post-game client:
the match prototype has no server history yet, so the useful payload is the
scoreboard plus damage and an MVP. **Hero damage** is tracked only for
hero-on-hero hits, which is the number players compare after a fight; farm
and structure damage would reward different behaviour and belong in a later
post-game tab. The MVP formula weights kills and assists first, then damage,
farm and net worth, so a support with a high assist count can beat a
high-damage loser.

**Petrify** is a real stasis, not a shield: the holder cannot act either, so
it buys a cooldown window at the cost of tempo. **Sanctify** is the direct
answer to the new web/root/stun chains and to venom/bleed builds; it removes
the damage-over-time fields as well as the control. Both are 45-75 second
actives, so they decide one fight rather than every fight.

## The 2026-12-01 pass: movement, a swoop, a comeback valve and music

## What the genre says

- **Weight is movement plus follow-through.** A heavy body is read from a
  longer turn and wind-up, a low centre of gravity, a committed stop and
  impact feedback (dust, compression, sound) — not from a lower speed alone.
  The animation literature is blunt about it: fast, low-effort action reads as
  light; force reads through longer anticipation and a heavier recovery.
  (Theseus, *Making a Game Character Move*, 4.2; Animotionx, *Gameplay
  Animation*; Egmatic, *Game Feel*.)
- **Readability beats realism.** At MOBA camera distance a body is about
  80–150 pixels tall. Silhouette, arcs and VFX do the work; a flat one-axis
  motion disappears. Curved paths, stretch and a landing hold read from every
  angle. (Theseus character-design thesis; Animotionx, *Readable Silhouette*;
  Runescape reference: the original swing arc was deliberately kept visible.)
- **A snowball needs an explicit brake.** A lead should be spendable, and the
  losing team needs an earned way back. The standard valves are first-blood
  gold, a growing bounty on the leader, and a shutdown payout when the spree
  ends. Riot's own framing: comebacks must be earned by the winning team's
  mistakes, never granted. (Riot, *Quick Gameplay Thoughts: Comeback
  Mechanics*; LoL Wiki, *Champion gold bounties*; Dota 2 comeback guides.)
- **Audio is half the feedback.** A hit or a footfall with no sound barely
  registers; a well-timed layer turns an interaction into an event. Music
  should change with the screen and the match state, not loop forever.
  (Egmatic; GameSoundCon-style layered feedback.)
- **Ambient life sells the world.** Non-combat creatures give the eye motion
  to read scale, biome and mood without adding a rule. They must never be
  targetable, damageable or show plates.
- **A central objective is a place, not a loot pinata.** Roshan works because
  the pit is a known, warded, high-ground fight near the river, the respawn is
  uncertain enough to force vision, and the Aegis changes the next fight and
  can be denied on the floor. (Dota 2 map/Roshan guides, 2026; League's Baron
  and objective-bounty design.) The map layout and reward are as important as
  the boss's stats.

## What this pass changed

| Area | Change | Where |
|---|---|---|
| Heavy movement | Convex weight curve; turn/accel/stop up ~25% at the top | `champion.rs`, `docs/MOVEMENT.md` |
| Heavy movement | Stomp gait: body compression, dust, ground stain, missing heavy thud | `motion.rs`, `animated.rs`, `data/sounds.json` |
| Monkey movement | `weight` 82 → 18, bound gait, 58-unit leap, 300-unit stride | `data/champions/monkey.json` |
| Monkey movement | Squash/stretch around the feet, leaves and landing sound on every bound | `motion.rs`, `animated.rs` |
| Vine Swing | 1500 → 1900 units, 1700 → 1250 speed, lower vine and flatter arc | `animated/awowogei.rs`, `data/champions/monkey.json` |
| Vine Swing | Leaf trail along the swoop; preview still full length | `animated/awowogei.rs` |
| Comeback | First blood pays +100; shutdown pays 100 + 50 per kill past 3 | `animated.rs`, `animated/score.rs` |
| Comeback | Kill-streak titles and feed lines: Killing Spree, Rampage, Unstoppable, Godlike, Legendary | `animated.rs` |
| Audio | Cache MIDI decoder (index 6 and 11) and a streaming synth | `crates/cache/src/music.rs`, `crates/client/src/music.rs` |
| Audio | Mood music: menu, hero select, Karamja Jam match, victory, defeat; cache fanfares for first blood, streaks, shutdowns, structures | `data/music.json`, `audio.rs` |
| Ambience | 14 cache monkeys and 12 cache parrots wandering off-lane | `scene.rs`, `animated.rs` |

## Why those numbers

### Heavy champions

The old curve was linear: weight 90 gave a 0.47 s half-turn and 0.21 s stop,
which was not far enough from a weight 50 champion to feel like a different
creature. The new curve is convex. At weight 90 a champion now takes 0.58 s to
come round, 0.39 s to reach top speed and 0.29 s to stop. The top of the
roster is clearly a different class of body.

The stomp gait puts the weight into the landing, not into a hop. A heavy
champion lifts only a few units and compresses 5.5% on each footfall; dust and
a low thud carry the rest. This follows the animation principle that impact
and follow-through read as mass.

### Monkey King

The monkey was on weight 82, which made the acrobat the second-heaviest hero
in the game. It is now 18. Its bound is one long airborne hump per 300-unit
stride at 420 speed (about 0.7 s per bound), peaking at 58 world units. The
body stretches 11% on take-off and squashes 11% on landing; the landing emits
leaves, a small stain and a soft cache thud. A normal stride's two small hops
would read as running; one long hump per stride reads as leaping.

The Vine Swing was a 1500-unit, high, fast arc (1700 speed, 760-unit vine
hang). It is now a 1900-unit low swoop at 1250 speed with a 420-unit hang and
a flatter lift term. It still climbs only where the terrain demands it. The
trade is deliberate: a little less top speed for a much longer ride and a
lower, more readable curve.

The swing's ground preview remains full length and the cursor only aims. The
ability is a long, committed, visible arc, which is what gives opponents
something to answer.

### Comeback valve

- First hero kill: +100 gold to the killer, announced and fed.
- A hero on 3+ kills: the kill pays an extra 100, plus 50 for every kill past
  the third, to the killer. The victim's streak resets.
- Streak titles (Killing Spree at 3, Rampage at 5, Unstoppable at 7, Godlike
  at 9, Legendary at 12) are announcements and feed lines, not extra power.

This is intentionally a *personal* bounty, like modern League and Dota, not a
team-wide payout. It keeps the leading player honest and gives the trailing
team a concrete target, without turning one kill into a team gold swing.

### Audio

`crates/cache/src/music.rs` reconstructs a standard MIDI file from the cache's
column-oriented packed music (the OpenRS `Track.java` algorithm). The client
parses that MIDI and streams it through a small oscillator bank — plucked,
bowed, blown, struck and noise voices — at 22,050 Hz. There is no sample bank
to ship and no rendered file to store; a four-minute track costs a parsed note
list and a handful of live voices.

Picks in `data/music.json`:

| Screen | Cache track | Name |
|---|---|---|
| Main menu | 6 / 0 | Born to Do This |
| Hero select | 6 / 16 | Scape Main |
| Match | 6 / 362 | Karamja Jam |
| Victory | 6 / 528 | Victory is Mine |
| Defeat | 6 / 331 | Scape Sad |
| First blood | 11 / 9 | First Blood |
| Kill streak | 11 / 3 | Kill Streak |
| Shutdown | 11 / 10 | Shutdown |
| Structure | 11 / 12 | Objective |

The source tracks and names are from the pinned cache's music list. Only the
ids and names are authored in the repo; the audio itself is read from the
cache.

## The Rosh-like objective

Dota's Roshan is not just a big creep. It is a **place** that organises the
map: a pit near the river with a high-ground rim and two entrances, a long
uncertain respawn, a fight that takes several heroes and enough time for the
other team to respond, and a reward that changes the next fight (the Aegis).
The pit is worth warding, the kill is worth contesting, and the reward can be
denied on the floor.

This pass adds that shape in a form the current match length can carry:

| Dota idea | Here |
|---|---|
| Central river pit, high-ground rim, two entrances | Carved caldera between the mid lane and the river, ringed by obsidian boulders with two openings |
| Long, uncertain respawn | 5 minutes, fixed (the match is shorter than Dota's; the HUD objectives line counts it down) |
| Multi-hero fight with phases | 3600 HP, slam telegraphs, a root threshold at 66%, enrage and lava fissures at 33% |
| Aegis second life | Drops on the floor for 45 s; either team can claim or deny; 240 s one-use revive at half health/mana |
| Team reward for the kill | Riftfire, 90 s of +30% damage, +15% speed, +25% cooldown recovery, plus bonus gold/XP |
| Pit worth warding | Warm static light, gold Aegis pulse, objectives line and minimap camp marker |

The Aegis is deliberately **grounded**, not handed to the last hitter: the
killing team has to hold the pit for a moment. That is the Dota feeling the
direct-grant version would have lost.

The pit is intentionally a **neutral** objective. Either team can start it,
either team can collapse on it, and the bot planner prefers it while it is
alive. If one side can take it for free, the map has a problem.

## What to watch in play

- Does a heavy champion feel heavy **without** looking at the stat sheet? If
  the answer is no, the next lever is turn time, not dust.
- Does a monkey bound read as a leap at the default camera, or as a floating
  walk? If it floats, raise `step_lift` before raising `bounce`.
- Does the long swoop still land where the player aimed? The landing falls
  back along the line when blocked; check trees and river banks.
- Do first blood and shutdowns arrive before the player can read the score?
  The announcement is four seconds; shorten it if it obscures a fight.
- Is music audible under a teamfight? It fades in at 22% linear; use
  `--no-music` for A/B.
- Do the ambient monkeys and parrots read as wildlife, not units? They must
  never gain plates, health bars or targeting.

## Next logical steps

1. **Rosh balance.** Play a full 5v5 pit fight and tune 3600 HP, slam
   damage, root duration and the 5-minute respawn to the actual match clock.
2. ~~**Aegis HUD.**~~ Done 2026-12-02: a gold shield chip and countdown in
   both HUDs, with the overhead label kept for the unit.
3. ~~**Assist gold.**~~ Done 2026-12-02: half a hero kill's base gold,
   split evenly, player and bots alike.
4. ~~**Objective bounty UI.**~~ Done 2026-12-02: the Tab scoreboard's
   Bounty column shows the shutdown gold on the row.
5. ~~**Low-health feedback.**~~ Done 2026-12-02: pulsing red edge vignette
   and a slowed cache heartbeat under 25% health.
6. **More gait roles.** Wing-flap for Kree, a run cycle for the Ranger, and a
   heavy Greegree form with its own stomp.
7. ~~**Music by region and combat.**~~ Done 2026-12-02: Attack 1 fades in
   as a combat layer while the match bed ducks under it.
8. **Movement lab.** Play the five drills from `MOVEMENT.md` with the monkey
   and a heavy, then write the tuned values back into the champion files.
9. **Mole feel pass.** The W/R landing points, the E ally cleanse and the
   three new item timings need a person in a real fight.
10. ~~**Results screen.**~~ Done 2026-12-02: dimmed final panel with both
    teams, hero damage, MVP, Play again and Main menu.
11. **Results in the old HUD.** The assembled interface has the final
    screen; the dev overlay still shows only the victory/defeat border.
12. **Utility item feel pass.** Petrify and Sanctify need a live check:
    are their cooldowns short enough to be answers, long enough to be
    choices?
13. **Combat mix by ear.** Check Attack 1 against hit/cast effects on the
    680M speakers; raise the match duck if the layer masks ability cues.
14. **Ahrim feel pass.** Check the Q pierce, the W patch's readability and
    whether the R storm's five pulses are a fight-turner or a screen
    cleaner in a real 5v5.
15. **Blink feel pass.** Check the Ring of dueling's wall-clipped landing
    and its 30 s cooldown in a real chase; it may want a shorter range or a
    longer cooldown once players start using it to escape every gank.
16. **Rune feel pass.** Check the first rune's 45 s timer against the first
    wave and the river bridges; a Bounty or Regeneration at 1:00 should
    create a rotation, not a free pickup for whoever already stands there.
