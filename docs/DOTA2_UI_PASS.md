# Dota 2 research pass: ability and modifier readability

Date: 2026-12-08

This pass looked at Dota 2's in-match interface and the public design notes
around it, then audited the assembled interface in `crates/ui` against the
same jobs. It is deliberately a readability pass, not a rules change: no
champion, item, map, camera or control changes. Every visual stays
cache-native (cache fonts and sprite panels), and no new image, model or
sound is shipped.

## What Dota 2 does

| Job | Dota 2 behaviour | Why it matters | Source |
|---|---|---|---|
| Ability cost | `AbilityManaCost` is shown in the UI and blocks the cast when the pool cannot pay it. The unit display also says when an ability cannot be cast for want of mana. | A cost the player cannot see is a hidden cooldown. | ModDota, Ability KeyValues; Liquipedia, Head-up Display |
| Cooldown | The icon darkens and a radial swipe empties until the slot is ready. | Readiness is a fraction, not a yes/no. A flat dark square hides whether the next cast is 0.2 s or 8 s away. | Gamedesignskills, MOBA UI; Dota UI cooldown overlay examples |
| Modifiers | Active modifiers sit above the health bar. Buffs carry green borders, debuffs red, and the border drains with the remaining time. A stun bar is drawn above health. | The player can read "stunned", "silenced", "slowed" and "shielded" without decoding an animation. | Liquipedia, Head-up Display |
| Ability tooltip | Hovering an ability lists its mana cost, cooldown, range and per-rank numbers; the same hover draws its range ring in the world. | Planning a fight needs numbers and reach in one glance. | Steam Community, Comprehensive Dota 2 Guide; ModDota, `AoERadius` |
| Error feedback | An unavailable action answers with a short alert ("Not enough mana") rather than silently doing nothing. | Silent refusal reads as a broken input. | Dota 2 7.00 HUD notes; HUD usability checklist |
| Progressive disclosure | The 7.00 HUD reduced permanent chrome, put teammate health/mana/buyback behind ALT, and added one-click level-up and item mana costs on the icons. | Keep the battlefield loud and the secondary data quiet. | Dota 2 7.00 New HUD |

## Audit of our assembled interface

Before this pass the assembled `--ui-live` interface had three concrete
weak points against those jobs:

1. **Mana costs were invisible.** Kits already store `cost` in
   `data/champions/*.json`; the four hand-written kits spend fixed values in
   `AnimatedScene`. `HudState::AbilityState` carried no cost, so the bar and
   tooltip could not show one and an unaffordable slot looked exactly like a
   ready one.
2. **Cooldowns had no fraction.** `ability_bar::draw` covered the icon with a
   flat 48% black rectangle and printed whole seconds. The legacy HUD already
   had a radial wedge, so the two paths disagreed on the genre's most
   important glance.
3. **No modifier row.** `kit::Afflictions` tracks stun, silence, hex, root,
   disarm, Tele Block, fear, taunt, slow, venom, mark, heal cut, duel, evade
   and untargetable timers, plus shield and haste. The interface showed none
   of them; only one camp buff had a chip, in the legacy HUD.

## What changed

- `crates/client/src/animated/ranks.rs` adds `ability_cost(slot)` and
  `ability_costs()`. Data kits read `Ability::cost`; the hand-written kits
  read the same constants their cast functions spend. The bar and tooltip now
  read one source, so the number shown is the number the cast checks.
- `AbilityState` carries `costs`, `max_cooldowns` and `statuses`, with
  `affordable(slot)` as the single affordance test.
- `ability_bar.rs` draws a cost badge in each slot's top-right corner, blue
  when payable and red over a blue wash when not. Cooldowns use a new
  `DrawList::wedge` radial sweep scaled by `cooldown / max_cooldown`.
- `ability_tooltip.rs` prints "Mana N" beside the rank line.
- `ui_live::status_chips` turns the live afflictions and team buffs into a
  compact modifier row under the bar: green-edged buffs, red-edged debuffs,
  with the seconds left. Control is listed before damage-over-time, then
  personal buffs, then team buffs.
- Hero unit plates draw a mana bar under the health bar, and the target
  panel pairs its health bar with mana for champion targets. An enemy's
  remaining spell threat is now part of the unit read, as in Dota 2.
- Tests cover the wedge's area growth, the affordability read, the
  modifier row remaining below the bar, and the mana bars staying inside
  their plates and panels.

## Remaining gaps (not part of this pass)

These are real Dota 2 mechanics or interface jobs that our prototype still
does not have; each is larger than a readability patch and needs its own
design check:

- buyback cost/status on the top bar (7.00);
- health and mana on enemy unit plates and the target panel;
- hover range ring without holding the right mouse button;
- a red cast-denial alert and denial sound for "not enough mana";
- wards, scan, smoke, glyph/fortify and creep denying;
- attack-move, stop/hold and shift-queued orders;
- ultimate-readiness diamonds on ally frames;
- top-bar ALT detail (health, mana, buyback) and item mana costs.

The one source-of-truth risk left is that `ability_cost` mirrors the
hand-written costs in `animated.rs` for the Ranger and the shared bolt kit;
King Awowogei already reads the same `COSTS` table as his casts. If those
casts change, the mirror must change in the same commit. A later refactor
should move every hand-written kit onto `Ability::cost` so the duplication
disappears.
