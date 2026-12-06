use crate::champion::ChampionConfig;
use crate::menu::MatchMode;

/// Filter tabs: the hero types.
pub const FILTERS: [&str; 4] = ["ALL", "MELEE", "RANGED", "MAGIC"];

/// Seconds to pick before the highlighted hero is locked in for you.
pub const PICK_SECONDS: f32 = 30.0;

/// Roster section order: heroes are grouped by type.
/// Short identity line shown under a hero's flavour text. The label names
/// the cache theme/sting in `data/music.json` rather than baking any art.
pub fn identity_line(id: &str) -> Option<&'static str> {
    match id {
        "zulrah" => Some("THEME: COIL  -  VENOM"),
        "skotizo" => Some("THEME: DARKLY ALTARED  -  SHADOW"),
        "vardorvis" => Some("THEME: BLOOD RUSH  -  BLEED"),
        _ => None,
    }
}

pub const CLASS_ORDER: [&str; 3] = ["MELEE", "RANGED", "MAGIC"];

fn class_rank(class: &str) -> usize {
    CLASS_ORDER
        .iter()
        .position(|c| c.eq_ignore_ascii_case(class))
        .unwrap_or(CLASS_ORDER.len())
}

/// A lane a player calls for. It is a note to the team, not a rule: two
/// players may call the same lane, anyone may change their call until the
/// match starts, and nothing in the match holds a player to it. Bots call
/// the lane they will really play, so the columns read true.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lane {
    Top,
    Jungle,
    Mid,
    Carry,
    Support,
}

impl Lane {
    /// The picker's order, top lane to support.
    pub const ALL: [Lane; 5] = [
        Lane::Top,
        Lane::Jungle,
        Lane::Mid,
        Lane::Carry,
        Lane::Support,
    ];

    /// Read a lane name, any case (`--lane mid`).
    pub fn parse(name: &str) -> Option<Lane> {
        Lane::ALL
            .into_iter()
            .find(|lane| lane.label().eq_ignore_ascii_case(name.trim()))
    }

    pub fn label(self) -> &'static str {
        match self {
            Lane::Top => "Top",
            Lane::Jungle => "Jungle",
            Lane::Mid => "Mid",
            Lane::Carry => "Carry",
            Lane::Support => "Support",
        }
    }

    /// The cache skill icon drawn with the lane (a UI atlas key): Defence,
    /// Hunter, Runecraft, Fletching and Herblore, apart from the Attack,
    /// Ranged and Magic icons the class filters use.
    pub fn icon(self) -> &'static str {
        match self {
            Lane::Top => "stat_defence",
            Lane::Jungle => "skill_hunter",
            Lane::Mid => "skill_runecraft",
            Lane::Carry => "skill_fletching",
            Lane::Support => "skill_herblore",
        }
    }

    /// The bot role that plays the lane: carry and support share bottom.
    pub fn bot_role(self) -> crate::animated::bots::BotRole {
        use crate::animated::bots::BotRole;
        match self {
            Lane::Top => BotRole::Lane(0),
            Lane::Mid => BotRole::Lane(1),
            Lane::Carry | Lane::Support => BotRole::Lane(2),
            Lane::Jungle => BotRole::Jungle,
        }
    }
}

/// The red bots' calls, row by row: every lane once, in draft order (the
/// roles they played before the picker).
pub const RED_LANES: [Lane; 5] = [
    Lane::Top,
    Lane::Mid,
    Lane::Carry,
    Lane::Support,
    Lane::Jungle,
];

/// What blue's four bots call (and play) around the player's call: the
/// lanes nobody has called, in draft order. With no call they leave mid
/// open, as they did before the picker.
pub fn bot_lanes(player: Option<Lane>) -> [Lane; 4] {
    let taken = player.unwrap_or(Lane::Mid);
    let mut free = RED_LANES.into_iter().filter(|&lane| lane != taken);
    std::array::from_fn(|_| free.next().unwrap_or(Lane::Mid))
}

/// One row of a team column: who sits there and what they have picked.
#[derive(Debug, Clone, PartialEq)]
pub struct PickSlot {
    pub name: String,
    /// The locked hero (a champion index); `None` while still choosing.
    /// The player's own row stays `None`: it shows the highlighted hero.
    pub champion: Option<usize>,
    /// Seconds into the countdown when this bot locks in.
    pub at: f32,
    /// The lane this player has called, if any (see [`Lane`]).
    pub lane: Option<Lane>,
}

/// When each bot locks in, as (team, row, seconds into the countdown):
/// red and blue alternate, two to three seconds apart, all done by 22 s.
pub const PICK_SCHEDULE: [(Team, usize, f32); 9] = [
    (Team::Red, 0, 2.5),
    (Team::Blue, 1, 4.5),
    (Team::Red, 1, 7.0),
    (Team::Blue, 2, 9.5),
    (Team::Red, 2, 12.0),
    (Team::Blue, 3, 14.5),
    (Team::Red, 3, 17.0),
    (Team::Blue, 4, 19.5),
    (Team::Red, 4, 22.0),
];

/// Seconds between every hero locking in and the match loading: the
/// reference's "All heroes locked in / Game starting in 5", shown on the
/// select screen itself (there is no separate lobby).
pub const LOCKED_SECONDS: f32 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Team {
    Blue,
    Red,
}

/// State for the pre-match champion picker.
pub struct HeroSelect {
    pub open: bool,
    pub selected: usize,
    pub hover: Option<usize>,
    pub champions: Vec<ChampionConfig>,
    /// Active filter tab.
    pub filter: usize,
    /// Champion indices shown by the current filter, grouped by type.
    pub visible: Vec<usize>,
    /// Seconds spent on the screen, used for the selected-card pulse.
    pub time: f32,
    /// Seconds left to lock in; at zero the highlighted hero is locked.
    pub countdown: f32,
    /// Seconds until the match loads once every hero is locked in (see
    /// [`LOCKED_SECONDS`]); `None` while picking.
    pub locked: Option<f32>,
    /// The match mode picked on the main menu.
    pub mode: MatchMode,
    /// Your team's five rows; row 0 is you.
    pub blue: Vec<PickSlot>,
    /// The enemy team's five rows.
    pub red: Vec<PickSlot>,
    /// Varies the bots' choices between matches.
    pub seed: u32,
    /// The battle spells magic heroes pick from.
    pub spell_book: crate::spells::SpellBook,
    /// Your two battle spells by id, D then F. Lane calls refill them until
    /// you choose one yourself.
    pub spell_picks: [String; 2],
    /// You picked a spell yourself, so lane calls leave them alone.
    pub spells_chosen: bool,
    /// The slot (0 for D, 1 for F) whose spellbook picker is open.
    pub spell_picker: Option<usize>,
}

/// What a team row shows beside its hero: the two battle spells of a
/// magic hero, the teleport scroll for anyone else, or nothing before a
/// hero is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowSpells {
    Spells([String; 2]),
    Scroll,
    Nothing,
}

impl HeroSelect {
    pub fn new(champions: Vec<ChampionConfig>, selected: usize, open: bool) -> Self {
        let selected = selected.min(champions.len().saturating_sub(1));
        let mut select = Self {
            open,
            selected,
            hover: None,
            champions,
            filter: 0,
            visible: Vec::new(),
            time: 0.0,
            countdown: PICK_SECONDS,
            locked: None,
            mode: MatchMode::Bot,
            blue: Vec::new(),
            red: Vec::new(),
            seed: 0,
            spell_book: crate::spells::SpellBook::load(),
            spell_picks: crate::spells::lane_defaults(None).map(str::to_string),
            spells_chosen: false,
            spell_picker: None,
        };
        select.reset_picks(0);
        select.apply_filter();
        select
    }

    /// Empty both team columns for a new pick phase.
    pub fn reset_picks(&mut self, seed: u32) {
        self.seed = seed;
        // Your call is a standing preference: it carries into the next
        // match's pick phase.
        let mine = self.blue.first().and_then(|slot| slot.lane);
        let row = |name: String, team: Team, index: usize| PickSlot {
            name,
            champion: None,
            at: PICK_SCHEDULE
                .iter()
                .find(|(t, i, _)| *t == team && *i == index)
                .map(|(_, _, at)| *at)
                .unwrap_or(f32::INFINITY),
            lane: None,
        };
        self.blue = (0..5)
            .map(|i| {
                let name = if i == 0 {
                    "You".to_string()
                } else {
                    format!("Bot {i}")
                };
                row(name, Team::Blue, i)
            })
            .collect();
        self.red = (0..5)
            .map(|i| row(format!("Bot {}", i + 1), Team::Red, i))
            .collect();
        for (slot, lane) in self.red.iter_mut().zip(RED_LANES) {
            slot.lane = Some(lane);
        }
        self.set_lane(mine);
    }

    /// Call a lane for yourself (or clear the call). Blue's bots move their
    /// own calls to the lanes left open; nothing stops two humans calling
    /// the same lane.
    pub fn set_lane(&mut self, lane: Option<Lane>) {
        if let Some(you) = self.blue.first_mut() {
            you.lane = lane;
        }
        if !self.spells_chosen {
            self.spell_picks = crate::spells::lane_defaults(lane).map(str::to_string);
        }
        for (slot, call) in self.blue.iter_mut().skip(1).zip(bot_lanes(lane)) {
            slot.lane = Some(call);
        }
    }

    /// Click a lane button: call it, or clear the call if it is yours.
    pub fn toggle_lane(&mut self, lane: Lane) {
        let mine = self.blue.first().and_then(|slot| slot.lane);
        self.set_lane(if mine == Some(lane) { None } else { Some(lane) });
    }

    /// Every row's call, in lineup order (you first).
    pub fn lanes(&self) -> (Vec<Option<Lane>>, Vec<Option<Lane>>) {
        let calls = |slots: &[PickSlot]| slots.iter().map(|slot| slot.lane).collect();
        (calls(&self.blue), calls(&self.red))
    }

    /// True when a bot on either team has locked this hero in.
    pub fn is_picked(&self, index: usize) -> bool {
        self.blue
            .iter()
            .chain(&self.red)
            .any(|slot| slot.champion == Some(index))
    }

    /// Lock in every bot whose turn has come. Bots never take the hero
    /// you have highlighted, and prefer a type their team lacks.
    pub fn advance_picks(&mut self) {
        let elapsed = PICK_SECONDS - self.countdown;
        for (team, row, at) in PICK_SCHEDULE {
            if at <= elapsed {
                self.bot_pick(team, row);
            }
        }
    }

    /// Lock in every bot still choosing (you locked in early).
    pub fn fill_picks(&mut self) {
        for (team, row, _) in PICK_SCHEDULE {
            self.bot_pick(team, row);
        }
    }

    fn bot_pick(&mut self, team: Team, row: usize) {
        let slots = match team {
            Team::Blue => &self.blue,
            Team::Red => &self.red,
        };
        if slots.get(row).is_none_or(|slot| slot.champion.is_some()) {
            return;
        }
        let have: Vec<&str> = slots
            .iter()
            .enumerate()
            .filter_map(|(i, slot)| {
                if team == Team::Blue && i == 0 {
                    Some(self.selected)
                } else {
                    slot.champion
                }
            })
            .map(|index| self.champions[index].class.as_str())
            .collect();
        let free: Vec<usize> = (0..self.champions.len())
            .filter(|&i| i != self.selected && !self.is_picked(i))
            .collect();
        let wanted: Vec<usize> = free
            .iter()
            .copied()
            .filter(|&i| {
                !have
                    .iter()
                    .any(|c| c.eq_ignore_ascii_case(&self.champions[i].class))
            })
            .collect();
        let pool = if wanted.is_empty() { &free } else { &wanted };
        if pool.is_empty() {
            return;
        }
        let salt = (team as u32) * 5 + row as u32;
        let roll = crate::menu::hash01(self.seed, salt);
        let choice = pool[((roll * pool.len() as f32) as usize).min(pool.len() - 1)];
        let slots = match team {
            Team::Blue => &mut self.blue,
            Team::Red => &mut self.red,
        };
        slots[row].champion = Some(choice);
        // A highlighted hero is never taken, but a filter fallback can land
        // on one: move off anything picked.
        if self.is_picked(self.selected) {
            self.cycle(1);
        }
    }

    /// The final lineups (champion indices), you first.
    pub fn lineups(&self) -> (Vec<usize>, Vec<usize>) {
        let blue = self
            .blue
            .iter()
            .enumerate()
            .filter_map(|(i, slot)| {
                if i == 0 {
                    Some(self.selected)
                } else {
                    slot.champion
                }
            })
            .collect();
        let red = self.red.iter().filter_map(|slot| slot.champion).collect();
        (blue, red)
    }

    /// Open the picker for a fresh match: full timer, all heroes shown.
    pub fn begin(&mut self, mode: MatchMode) {
        self.open = true;
        self.mode = mode;
        self.countdown = PICK_SECONDS;
        self.locked = None;
        self.time = 0.0;
        self.hover = None;
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() ^ d.as_secs() as u32)
            .unwrap_or(0);
        self.reset_picks(seed);
        self.set_filter(0);
    }

    /// Count the pick timer down. True on the frame it runs out.
    pub fn tick_countdown(&mut self, dt: f32) -> bool {
        if !self.open || self.locked.is_some() || self.countdown <= 0.0 {
            return false;
        }
        self.countdown = (self.countdown - dt).max(0.0);
        self.advance_picks();
        self.countdown <= 0.0
    }

    /// Whole seconds shown on the timer (rounded up, so 0.2 s shows 1).
    pub fn seconds_left(&self) -> u32 {
        self.countdown.ceil().max(0.0) as u32
    }

    /// Lock your highlighted hero in. Every bot still choosing locks in
    /// with you and the "Game starting in" count begins. The hero is fixed
    /// from here; lane calls stay open, being notes, not picks.
    pub fn lock_in(&mut self) {
        if self.locked.is_none() {
            self.spell_picker = None;
            self.fill_picks();
            self.locked = Some(LOCKED_SECONDS);
            self.hover = None;
        }
    }

    pub fn is_locked(&self) -> bool {
        self.locked.is_some()
    }

    /// Count down to the match. It stops at zero, the frame that shows
    /// "Loading the arena..."; see [`HeroSelect::ready_to_load`].
    pub fn tick_locked(&mut self, dt: f32) {
        if let Some(left) = self.locked.as_mut() {
            *left = (*left - dt).max(0.0);
        }
    }

    /// Whole seconds on "Game starting in" (rounded up); 0 while loading.
    pub fn starting_in(&self) -> Option<u32> {
        self.locked.map(|left| left.ceil().max(0.0) as u32)
    }

    /// Cut the count short (Enter on the locked screen). It keeps a sliver
    /// so the next frame still shows the loading line before the load.
    pub fn skip_countdown(&mut self) {
        if let Some(left) = self.locked.as_mut() {
            *left = left.min(1e-3);
        }
    }

    /// True once the count has reached zero and that frame was drawn (the
    /// count is ticked before drawing): load the match now.
    pub fn ready_to_load(&self) -> bool {
        self.locked == Some(0.0)
    }

    /// Recompute the visible roster for the active filter, grouped by type
    /// (melee, ranged, magic) and in file order inside each type.
    pub fn apply_filter(&mut self) {
        let mut visible: Vec<usize> = self
            .champions
            .iter()
            .enumerate()
            .filter(|(_, champion)| self.matches(champion))
            .map(|(index, _)| index)
            .collect();
        visible.sort_by_key(|&index| (class_rank(&self.champions[index].class), index));
        self.visible = visible;
        // Once locked in, a filter only changes what the roster shows.
        if self.locked.is_some() {
            return;
        }
        if !self.visible.contains(&self.selected) || self.is_picked(self.selected) {
            if let Some(&first) = self.visible.iter().find(|&&i| !self.is_picked(i)) {
                self.selected = first;
            }
        }
    }

    fn matches(&self, champion: &ChampionConfig) -> bool {
        match self.filter {
            1 => champion.class.eq_ignore_ascii_case("MELEE"),
            2 => champion.class.eq_ignore_ascii_case("RANGED"),
            3 => champion.class.eq_ignore_ascii_case("MAGIC"),
            _ => true,
        }
    }

    pub fn set_filter(&mut self, filter: usize) {
        self.filter = filter.min(FILTERS.len() - 1);
        self.apply_filter();
    }

    pub fn cycle(&mut self, delta: isize) {
        if self.visible.is_empty() || self.locked.is_some() {
            return;
        }
        let count = self.visible.len() as isize;
        let mut current = self
            .visible
            .iter()
            .position(|&index| index == self.selected)
            .unwrap_or(0) as isize;
        // Step over heroes the bots have taken.
        for _ in 0..count {
            current = (current + delta.signum().max(-1)).rem_euclid(count);
            let index = self.visible[current as usize];
            if !self.is_picked(index) {
                self.selected = index;
                self.spell_picker = None;
                return;
            }
        }
    }

    /// Select by the slot shown in the roster grid (taken heroes cannot be
    /// chosen).
    pub fn select_slot(&mut self, slot: usize) {
        if let Some(&index) = self.visible.get(slot)
            && !self.is_picked(index)
            && self.locked.is_none()
        {
            self.selected = index;
            self.spell_picker = None;
        }
    }

    pub fn selected_champion(&self) -> Option<&ChampionConfig> {
        self.champions.get(self.selected)
    }

    /// The selected champion's position in the filtered roster.
    pub fn selected_slot(&self) -> usize {
        self.visible
            .iter()
            .position(|&index| index == self.selected)
            .unwrap_or(0)
    }

    /// True when the highlighted hero may carry battle spells.
    pub fn selected_is_magic(&self) -> bool {
        self.selected_champion()
            .is_some_and(|champion| crate::spells::is_magic(&champion.class))
    }

    /// Open (or close) the spellbook picker for slot 0 (D) or 1 (F). Only
    /// a magic hero has one, and not once everyone is locked in.
    pub fn toggle_spell_picker(&mut self, slot: usize) {
        if !self.selected_is_magic() || self.locked.is_some() || slot > 1 {
            self.spell_picker = None;
            return;
        }
        self.spell_picker = if self.spell_picker == Some(slot) {
            None
        } else {
            Some(slot)
        };
    }

    /// Put spell `index` (into the book) in `slot`. A spell already in the
    /// other slot swaps over, so the two never match. Closes the picker.
    pub fn choose_spell(&mut self, slot: usize, index: usize) {
        let Some(spell) = self.spell_book.get(index) else {
            return;
        };
        let id = spell.id.clone();
        let slot = slot.min(1);
        let other = 1 - slot;
        if self.spell_picks[other] == id {
            self.spell_picks[other] = self.spell_picks[slot].clone();
        }
        self.spell_picks[slot] = id;
        self.spells_chosen = true;
        self.spell_picker = None;
    }

    /// `--spells`: start with these picks, as if chosen.
    pub fn preset_spells(&mut self, ids: &[String]) {
        for (slot, id) in ids.iter().take(2).enumerate() {
            if let Some(index) = self.spell_book.index_of(id) {
                self.spell_picks[slot] = self.spell_book.spells[index].id.clone();
                self.spells_chosen = true;
            }
        }
    }

    /// The spells in picker order: book by book ([`BOOKS`]), then file
    /// order. Indices into the book.
    pub fn picker_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.spell_book.spells.len()).collect();
        order.sort_by_key(|&i| book_rank(&self.spell_book.spells[i].book));
        order
    }

    /// What a team row shows beside its hero.
    pub fn row_spells(&self, team: Team, row: usize) -> RowSpells {
        let you = team == Team::Blue && row == 0;
        let slots = match team {
            Team::Blue => &self.blue,
            Team::Red => &self.red,
        };
        let Some(slot) = slots.get(row) else {
            return RowSpells::Nothing;
        };
        let shown = if you {
            Some(self.selected)
        } else {
            slot.champion
        };
        let Some(champion) = shown.and_then(|i| self.champions.get(i)) else {
            return RowSpells::Nothing;
        };
        if !crate::spells::is_magic(&champion.class) {
            return RowSpells::Scroll;
        }
        if you {
            RowSpells::Spells(self.spell_picks.clone())
        } else {
            RowSpells::Spells(crate::spells::lane_defaults(slot.lane).map(str::to_string))
        }
    }

    /// The type of each visible slot, for the grouped roster layout.
    pub fn visible_classes(&self) -> Vec<&str> {
        self.visible
            .iter()
            .map(|&index| self.champions[index].class.as_str())
            .collect()
    }
}

/// Outer margin of the select screen.
const MARGIN: f32 = 12.0;
/// Gap between the screen's stone windows.
const GAP: f32 = 8.0;
/// Height of the title bar window.
const TITLE_H: f32 = 72.0;
/// Height of the filter tab bar over the roster.
const TABS_H: f32 = 58.0;
/// Height of the bottom bar with Lock in.
const BOTTOM_H: f32 = 92.0;
/// Inner padding of a stone window (the border is 7px).
const PAD: f32 = 14.0;
/// Gap between carousel cards.
const CARD_GAP: f32 = 8.0;
/// The name line under a roster portrait.
pub const CARD_LABEL: f32 = 18.0;
/// Unselected cards are this fraction of the selected card's side.
const SIDE_CARD: f32 = 0.36;
/// The roster strip takes this share of the centre column's free height;
/// the selected hero's parchment takes the rest.
const ROSTER_SHARE: f32 = 0.30;
/// Floor and ceiling on the roster strip's height.
const ROSTER_MIN_H: f32 = 120.0;
const ROSTER_MAX_H: f32 = 220.0;

type Rect = (f32, f32, f32, f32);

/// Top of the body windows, under the title bar.
fn body_top() -> f32 {
    MARGIN + TITLE_H + GAP
}

/// Width of each team column.
fn side_width(width: f32) -> f32 {
    (width * 0.19).clamp(200.0, 360.0)
}

/// The title bar across the top: mode, title and timer, Leave.
pub fn title_rect(width: f32, _height: f32) -> Rect {
    (MARGIN, MARGIN, width - MARGIN * 2.0, TITLE_H)
}

/// The Leave button at the title bar's right end.
pub fn leave_rect(width: f32, height: f32) -> Rect {
    let (x, y, w, h) = title_rect(width, height);
    let bw = 108.0;
    let bh = 34.0;
    (x + w - PAD - bw, y + (h - bh) * 0.5, bw, bh)
}

pub fn leave_at(width: f32, height: f32, cursor: (f64, f64)) -> bool {
    point_in_rect(leave_rect(width, height), cursor)
}

/// A team's column window: blue down the left, red down the right.
pub fn team_column(width: f32, height: f32, team: Team) -> Rect {
    let w = side_width(width);
    let top = body_top();
    let x = match team {
        Team::Blue => MARGIN,
        Team::Red => width - MARGIN - w,
    };
    (x, top, w, height - top - MARGIN)
}

/// The centre column between the team windows.
fn centre(width: f32, height: f32) -> Rect {
    let side = side_width(width);
    let x = MARGIN + side + GAP;
    let top = body_top();
    (
        (x),
        top,
        (width - 2.0 * x).max(200.0),
        height - top - MARGIN,
    )
}

/// The filter tab bar over the roster.
pub fn tabs_rect(width: f32, height: f32) -> Rect {
    let (x, y, w, _) = centre(width, height);
    (x, y, w, TABS_H)
}

/// The roster window (kept as `roster_column` for its callers).
pub fn roster_column(width: f32, height: f32) -> Rect {
    let (x, y, w, h) = centre(width, height);
    let free = h - TABS_H - BOTTOM_H - GAP * 3.0;
    let strip = (free * ROSTER_SHARE).clamp(ROSTER_MIN_H, ROSTER_MAX_H);
    (x, y + TABS_H + GAP, w, strip)
}

/// The roster's inner strip, inside the stone frame's padding. Cards that
/// cross this edge are off the carousel and are neither drawn nor clickable.
pub fn roster_content(width: f32, height: f32) -> Rect {
    let (x, y, w, h) = roster_column(width, height);
    (x + PAD, y + PAD, w - PAD * 2.0, h - PAD * 2.0)
}

/// The parchment with the highlighted hero's art, stats and abilities.
pub fn detail_rect(width: f32, height: f32) -> Rect {
    let (x, y, w, h) = roster_column(width, height);
    let (_, by, _, _) = bottom_rect(width, height);
    let top = y + h + GAP;
    (x, top, w, (by - GAP - top).max(120.0))
}

/// The bottom bar: hero stats and the Lock in button.
pub fn bottom_rect(width: f32, height: f32) -> Rect {
    let (x, y, w, h) = centre(width, height);
    (x, y + h - BOTTOM_H, w, BOTTOM_H)
}

/// The animated hero's recess on the parchment's left (3:4, like the
/// spotlight render), leaving room under it for the name, the tags and the
/// battle spell slots.
pub fn spotlight_rect(width: f32, height: f32) -> Rect {
    let (x, y, _, h) = detail_rect(width, height);
    let ph = (h - 96.0 - SPELL_ROW).max(64.0);
    let pw = ph * 0.75;
    (x + 22.0, y + 18.0, pw, ph)
}

/// Height the battle spell row takes under the tags.
const SPELL_ROW: f32 = 40.0;
/// A battle spell slot's side on the parchment.
pub const SPELL_SLOT: f32 = 36.0;

/// The two battle spell slots (D, F) under the hero's tags, centred under
/// the recess.
pub fn spell_slot_rects(width: f32, height: f32) -> [Rect; 2] {
    let (sx, sy, sw, sh) = spotlight_rect(width, height);
    let y = sy + sh + 68.0;
    let gap = 10.0;
    let x0 = sx + sw * 0.5 - SPELL_SLOT - gap * 0.5;
    [
        (x0, y, SPELL_SLOT, SPELL_SLOT),
        (x0 + SPELL_SLOT + gap, y, SPELL_SLOT, SPELL_SLOT),
    ]
}

pub fn spell_slot_at(width: f32, height: f32, cursor: (f64, f64)) -> Option<usize> {
    spell_slot_rects(width, height)
        .iter()
        .position(|&rect| point_in_rect(rect, cursor))
}

/// The picker's spellbooks, in order.
pub const BOOKS: [&str; 3] = ["Standard", "Ancient", "Lunar"];

fn book_rank(book: &str) -> usize {
    BOOKS
        .iter()
        .position(|b| b.eq_ignore_ascii_case(book))
        .unwrap_or(BOOKS.len())
}

/// A spell cell in the picker, and the gaps between cells and books.
pub const PICKER_CELL: f32 = 44.0;
const PICKER_GAP: f32 = 8.0;
const PICKER_BOOK_GAP: f32 = 22.0;
/// Narrowest a book's column gets, so its name fits over one cell.
const PICKER_BOOK_MIN: f32 = 72.0;
/// The picker's title line and the book names under it.
const PICKER_TITLE: f32 = 26.0;
const PICKER_LABEL: f32 = 20.0;

/// The open spellbook picker, opening upward from the spell slots: its
/// panel, a cell per spell (`books[i]` is the book of the `i`th spell in
/// picker order) and each book's name with the span it heads.
pub fn spell_picker_layout(
    width: f32,
    height: f32,
    books: &[&str],
) -> (Rect, Vec<Rect>, Vec<(String, Rect)>) {
    // Books in order of first appearance (picker order groups them).
    let mut groups: Vec<(&str, usize)> = Vec::new();
    for &book in books {
        match groups.last_mut() {
            Some((name, count)) if name.eq_ignore_ascii_case(book) => *count += 1,
            _ => groups.push((book, 1)),
        }
    }
    let span = |n: usize| n as f32 * PICKER_CELL + (n.max(1) - 1) as f32 * PICKER_GAP;
    let group_w: Vec<f32> = groups
        .iter()
        .map(|&(_, n)| span(n).max(PICKER_BOOK_MIN))
        .collect();
    let inner = group_w.iter().sum::<f32>() + PICKER_BOOK_GAP * (groups.len().max(1) - 1) as f32;
    let pw = inner + PAD * 2.0;
    let ph = PAD * 2.0 + PICKER_TITLE + PICKER_LABEL + PICKER_CELL;
    let slots = spell_slot_rects(width, height);
    let centre = (slots[0].0 + slots[1].0 + slots[1].2) * 0.5;
    // Kept over the centre column, clear of the team columns.
    let (cx, _, cw, _) = detail_rect(width, height);
    let x = (centre - pw * 0.5).clamp(cx, (cx + cw - pw).max(cx));
    let y = (slots[0].1 - 8.0 - ph).max(MARGIN);
    let panel = (x, y, pw, ph);

    let mut cells = Vec::with_capacity(books.len());
    let mut labels = Vec::with_capacity(groups.len());
    let mut gx = x + PAD;
    let label_y = y + PAD + PICKER_TITLE;
    let cell_y = label_y + PICKER_LABEL;
    for (&(book, n), &gw) in groups.iter().zip(&group_w) {
        labels.push((book.to_string(), (gx, label_y, gw, PICKER_LABEL)));
        let cx = gx + (gw - span(n)) * 0.5;
        for k in 0..n {
            cells.push((
                cx + k as f32 * (PICKER_CELL + PICKER_GAP),
                cell_y,
                PICKER_CELL,
                PICKER_CELL,
            ));
        }
        gx += gw + PICKER_BOOK_GAP;
    }
    (panel, cells, labels)
}

/// Which picker cell (position in picker order) the cursor is over.
pub fn spell_cell_at(width: f32, height: f32, cursor: (f64, f64), books: &[&str]) -> Option<usize> {
    spell_picker_layout(width, height, books)
        .1
        .iter()
        .position(|&rect| point_in_rect(rect, cursor))
}

/// True when the cursor is inside the open picker's panel.
pub fn spell_picker_at(width: f32, height: f32, cursor: (f64, f64), books: &[&str]) -> bool {
    point_in_rect(spell_picker_layout(width, height, books).0, cursor)
}

/// Width of the "Your lane:" label at the bar's left.
const LANE_LABEL: f32 = 96.0;
/// Width of the "Show:" label before the class filters.
const SHOW_LABEL: f32 = 56.0;
/// The class filters are compact icon tabs at the bar's right end, as
/// wide as this at most and as narrow as the smallest tab an icon fits.
const FILTER_W: f32 = 52.0;
const TAB_MIN: f32 = 36.0;
/// Gap between tabs, and the wider gap between the two groups.
const TAB_GAP: f32 = 8.0;
const GROUP_GAP: f32 = 20.0;

/// The bar's shared tab height and top.
fn tab_row(width: f32, height: f32) -> (f32, f32, f32, f32) {
    let (x, y, w, h) = tabs_rect(width, height);
    (x, y + 10.0, w, h - 20.0)
}

/// Class filter tabs, right-aligned in the bar after the "Show:" label. On
/// a narrow bar they shrink first, so the lane tabs keep room for icons.
pub fn filter_rects(width: f32, height: f32) -> Vec<Rect> {
    let (x0, y, w, th) = tab_row(width, height);
    let n = FILTERS.len() as f32;
    let lanes = Lane::ALL.len() as f32;
    let lanes_min = TAB_MIN * lanes + TAB_GAP * (lanes - 1.0);
    let spare = w - PAD * 2.0 - LANE_LABEL - GROUP_GAP - SHOW_LABEL - lanes_min;
    let tab = ((spare - TAB_GAP * (n - 1.0)) / n).clamp(TAB_MIN, FILTER_W);
    let start = x0 + w - PAD - (tab * n + TAB_GAP * (n - 1.0));
    (0..FILTERS.len())
        .map(|index| (start + index as f32 * (tab + TAB_GAP), y, tab, th))
        .collect()
}

/// Where the "Show:" label sits: just before the filter tabs.
pub fn show_label_x(width: f32, height: f32) -> f32 {
    filter_rects(width, height)[0].0 - SHOW_LABEL + 6.0
}

/// The lane tabs after the "Your lane:" label, in [`Lane::ALL`] order,
/// sharing the bar with the filters and taking whatever width they leave.
pub fn lane_rects(width: f32, height: f32) -> Vec<Rect> {
    let (x0, y, _, th) = tab_row(width, height);
    let start = x0 + PAD + LANE_LABEL;
    let end = show_label_x(width, height) - GROUP_GAP;
    let n = Lane::ALL.len() as f32;
    let tab = ((end - start - TAB_GAP * (n - 1.0)) / n).clamp(TAB_MIN, 170.0);
    (0..Lane::ALL.len())
        .map(|index| (start + index as f32 * (tab + TAB_GAP), y, tab, th))
        .collect()
}

/// Which lane tab the cursor is over.
pub fn lane_at(width: f32, height: f32, cursor: (f64, f64)) -> Option<Lane> {
    lane_rects(width, height)
        .iter()
        .position(|&rect| point_in_rect(rect, cursor))
        .map(|index| Lane::ALL[index])
}

pub fn filter_at(width: f32, height: f32, cursor: (f64, f64)) -> Option<usize> {
    filter_rects(width, height)
        .iter()
        .position(|&rect| point_in_rect(rect, cursor))
}

/// The roster: a horizontal carousel of hero cards. The selected card is
/// much larger than the rest; the strip slides so it stays centred (or as
/// close to the edge as the first/last card allows). Cards that cross the
/// roster window are off-screen. The header list is kept for callers and is
/// empty: the tabs filter by class instead.
#[allow(clippy::type_complexity)]
pub fn roster_layout(
    width: f32,
    height: f32,
    classes: &[&str],
    selected: usize,
) -> (Vec<Rect>, Vec<(String, f32)>) {
    let view = roster_content(width, height);
    let count = classes.len();
    if count == 0 {
        return (Vec::new(), Vec::new());
    }
    let selected = selected.min(count - 1);
    // The selected portrait takes the strip's height; the others are small
    // thumbnails. Names share one baseline at the bottom of the strip.
    let label = if view.3 >= 56.0 { CARD_LABEL } else { 0.0 };
    let big = (view.3 - label).clamp(24.0, 176.0);
    let small = (big * SIDE_CARD).clamp(20.0, 64.0).min(big);
    let mut widths = vec![small; count];
    widths[selected] = big;
    let total = widths.iter().sum::<f32>() + CARD_GAP * (count as f32 - 1.0);
    let selected_offset =
        widths[..selected].iter().sum::<f32>() + CARD_GAP * selected as f32 + big * 0.5;
    let mut x = if total <= view.2 {
        view.0 + (view.2 - total) * 0.5
    } else {
        let centred = view.0 + view.2 * 0.5 - selected_offset;
        centred.clamp(view.0 + view.2 - total, view.0)
    };
    let cards = widths
        .iter()
        .map(|&w| {
            let h = w + label;
            let rect = (x, view.1 + (view.3 - h).max(0.0), w, h);
            x += w + CARD_GAP;
            rect
        })
        .collect();
    (cards, Vec::new())
}

/// Which visible slot the cursor is over. Only cards fully inside the roster
/// strip count, matching what is drawn.
pub fn card_at(
    width: f32,
    height: f32,
    cursor: (f64, f64),
    classes: &[&str],
    selected: usize,
) -> Option<usize> {
    let view = roster_content(width, height);
    if !point_in_rect(view, cursor) {
        return None;
    }
    roster_layout(width, height, classes, selected)
        .0
        .iter()
        .position(|&(x, y, w, h)| {
            x >= view.0
                && y >= view.1
                && x + w <= view.0 + view.2 + 0.5
                && y + h <= view.1 + view.3 + 0.5
                && point_in_rect((x, y, w, h), cursor)
        })
}

/// The timer under the title, centred in the title bar.
pub fn timer_rect(width: f32, height: f32) -> Rect {
    let (x, y, w, h) = title_rect(width, height);
    (x + w * 0.5 - 40.0, y + h * 0.5, 80.0, h * 0.5 - 6.0)
}

/// The red "Lock in" button at the bottom bar's right end.
pub fn confirm_rect(width: f32, height: f32) -> Rect {
    let (x, y, w, h) = bottom_rect(width, height);
    let bw = 240.0f32.min(w * 0.3);
    (x + w - PAD - bw, y + PAD, bw, h - PAD * 2.0)
}

pub fn confirm_at(width: f32, height: f32, cursor: (f64, f64)) -> bool {
    point_in_rect(confirm_rect(width, height), cursor)
}

fn point_in_rect(rect: Rect, cursor: (f64, f64)) -> bool {
    let (x, y, w, h) = rect;
    let mx = cursor.0 as f32;
    let my = cursor.1 as f32;
    mx >= x && mx <= x + w && my >= y && my <= y + h
}

/// The five player rows of a team column, under its header.
pub fn team_slot_rects(width: f32, height: f32, team: Team) -> Vec<Rect> {
    let (x, y, w, h) = team_column(width, height, team);
    let header = 44.0;
    let gap = 6.0;
    let top = y + header;
    let row_h = ((h - header - PAD - gap * 4.0) / 5.0).max(40.0);
    (0..5)
        .map(|i| (x + 10.0, top + i as f32 * (row_h + gap), w - 20.0, row_h))
        .collect()
}

/// At most `max_lines` of `text` wrapped to `columns`; when that cuts it
/// short, the last line ends in "..." and the flag is set. `max_lines` 0
/// shows nothing and reports a clip for any text.
pub fn clip_lines(text: &str, columns: usize, max_lines: usize) -> (Vec<String>, bool) {
    let mut lines = wrap_text(text, columns);
    if lines.len() <= max_lines {
        return (lines, false);
    }
    lines.truncate(max_lines);
    if let Some(last) = lines.last_mut() {
        while last.chars().count() + 3 > columns.max(4) {
            match last.rfind(' ') {
                Some(cut) => last.truncate(cut),
                None => {
                    let keep = columns.saturating_sub(3).max(1);
                    *last = last.chars().take(keep).collect();
                    break;
                }
            }
        }
        last.push_str("...");
    }
    (lines, true)
}

/// Wrap a description into fixed-width lines for the detail panel.
pub fn wrap_text(text: &str, columns: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + word.chars().count() + 1 > columns {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
pub(crate) mod tests {
    #[test]
    fn identity_lines_name_the_cache_themes() {
        assert_eq!(
            super::identity_line("zulrah"),
            Some("THEME: COIL  -  VENOM")
        );
        assert_eq!(
            super::identity_line("skotizo"),
            Some("THEME: DARKLY ALTARED  -  SHADOW")
        );
        assert_eq!(super::identity_line("monkey"), None);
    }

    use super::*;
    use crate::champion::ChampionConfig;

    /// A stub hero with neutral numbers (also used by `main`'s tests).
    pub(crate) fn champion(id: &str) -> ChampionConfig {
        ChampionConfig {
            id: id.to_string(),
            name: id.to_string(),
            role: String::new(),
            class: String::new(),
            abilities: Vec::new(),
            ability_icons: Vec::new(),
            kit: None,
            talents: Vec::new(),
            sounds: Default::default(),
            tagline: String::new(),
            model: 0,
            attachments: Vec::new(),
            idle: 0,
            walk: 0,
            scale: 1.0,
            model_yaw: 0.0,
            walk_sway: 1.0,
            walk_arm: 1.0,
            attack_windup: 0.0,
            attack_anim: None,
            attack_hit: 0.5,
            cast_anim: None,
            projectile: None,
            health: 1.0,
            mana: 1.0,
            damage: 1.0,
            armor: 0.0,
            attack_range: 1.0,
            attack_interval: 1.0,
            speed: 1.0,
            ranged_auto: false,
            ranged: 0.0,
            q_damage: 1.0,
            r_damage: 1.0,
            e_heal: 1.0,
            e_shield: 1.0,
            w_distance: 1.0,
            weight: None,
            turn_time: None,
            accel_time: None,
            stop_time: None,
            stride: 0.0,
            bounce: 1.0,
            gait: crate::champion::Gait::Stride,
            step_lift: 0.0,
            weapon: None,
        }
    }

    #[test]
    fn filters_pick_the_right_class() {
        let mut select =
            HeroSelect::new(vec![champion("a"), champion("b"), champion("c")], 0, true);
        select.champions[0].class = "MELEE".to_string();
        select.champions[1].class = "RANGED".to_string();
        select.champions[2].class = "MAGIC".to_string();
        select.set_filter(2);
        assert_eq!(select.visible, vec![1]);
        select.set_filter(0);
        assert_eq!(select.visible.len(), 3);
    }

    #[test]
    fn card_slots_map_to_champions() {
        let mut select = HeroSelect::new(vec![champion("a"), champion("b")], 0, true);
        select.select_slot(1);
        assert_eq!(select.selected, 1);
        select.cycle(1);
        assert_eq!(select.selected, 0);
    }

    #[test]
    fn the_roster_groups_heroes_by_type() {
        let mut heroes = vec![champion("a"), champion("b"), champion("c"), champion("d")];
        heroes[0].class = "MAGIC".to_string();
        heroes[1].class = "MELEE".to_string();
        heroes[2].class = "RANGED".to_string();
        heroes[3].class = "MELEE".to_string();
        let select = HeroSelect::new(heroes, 0, true);
        assert_eq!(select.visible, vec![1, 3, 2, 0]);
        let (cards, headers) = roster_layout(
            1280.0,
            720.0,
            &select.visible_classes(),
            select.selected_slot(),
        );
        assert_eq!(cards.len(), 4);
        // One carousel, left to right; the class tabs replace the headers.
        assert!(headers.is_empty());
        for pair in cards.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            assert!(b.0 > a.0);
            assert!(
                (a.1 + a.3 - b.1 - b.3).abs() < 0.01,
                "names share a baseline"
            );
        }
    }

    #[test]
    fn the_roster_is_a_centred_carousel() {
        let classes: Vec<&str> = std::iter::repeat_n("MELEE", 9)
            .chain(std::iter::repeat_n("RANGED", 3))
            .chain(std::iter::repeat_n("MAGIC", 4))
            .collect();
        for (w, h) in [(1024.0, 600.0), (1280.0, 720.0), (1920.0, 1080.0)] {
            let view = roster_content(w, h);
            for selected in [0, 8, 15] {
                let (cards, _) = roster_layout(w, h, &classes, selected);
                assert_eq!(cards.len(), classes.len(), "{w}x{h}");
                let big = cards[selected];
                let small = cards[(selected + 1) % classes.len()];
                assert!(
                    big.2 >= small.2 * 2.0,
                    "{w}x{h} selected {} vs side {}",
                    big.2,
                    small.2
                );
                assert!(
                    big.0 >= view.0 - 0.5
                        && big.0 + big.2 <= view.0 + view.2 + 0.5
                        && big.1 >= view.1 - 0.5
                        && big.1 + big.3 <= view.1 + view.3 + 0.5,
                    "{w}x{h} selected card inside the strip"
                );
                if selected == 8 {
                    // When the whole strip fits it is centred as a unit;
                    // when it overflows, the selected card is the anchor.
                    let last = cards.last().unwrap();
                    let left_gap = cards[0].0 - view.0;
                    let right_gap = view.0 + view.2 - (last.0 + last.2);
                    if (left_gap - right_gap).abs() > 1.0 {
                        let centre = big.0 + big.2 * 0.5;
                        assert!(
                            (centre - (view.0 + view.2 * 0.5)).abs() <= 1.0,
                            "{w}x{h} selected card is centred"
                        );
                    }
                }
                // One row, no overlaps, names share a baseline.
                for pair in cards.windows(2) {
                    assert!(pair[1].0 >= pair[0].0 + pair[0].2 - 0.01);
                    assert!((pair[0].1 + pair[0].3 - pair[1].1 - pair[1].3).abs() < 0.01);
                }
                // Only fully visible cards are clickable.
                for (slot, &(x, y, cw, ch)) in cards.iter().enumerate() {
                    let point = ((x + cw * 0.5) as f64, (y + ch * 0.5) as f64);
                    let fully_visible = x >= view.0 - 0.5
                        && y >= view.1 - 0.5
                        && x + cw <= view.0 + view.2 + 0.5
                        && y + ch <= view.1 + view.3 + 0.5;
                    assert_eq!(
                        card_at(w, h, point, &classes, selected),
                        fully_visible.then_some(slot),
                        "{w}x{h} slot {slot}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_countdown_locks_in_once() {
        let mut select = HeroSelect::new(vec![champion("a")], 0, false);
        select.begin(MatchMode::Public);
        assert_eq!(select.seconds_left(), PICK_SECONDS as u32);
        assert!(!select.tick_countdown(PICK_SECONDS - 0.5));
        assert_eq!(select.seconds_left(), 1);
        assert!(select.tick_countdown(1.0));
        assert!(!select.tick_countdown(1.0), "fires only once");
        assert_eq!(select.mode, MatchMode::Public);
    }

    fn roster() -> Vec<ChampionConfig> {
        let classes = ["MELEE", "RANGED", "MAGIC"];
        (0..16)
            .map(|i| {
                let mut c = champion(&format!("h{i}"));
                c.class = classes[i % 3].to_string();
                c
            })
            .collect()
    }

    #[test]
    fn bots_pick_on_schedule_without_taking_your_hero() {
        let mut select = HeroSelect::new(roster(), 4, true);
        select.reset_picks(1234);
        select.countdown = PICK_SECONDS;
        select.advance_picks();
        assert!(
            select.red.iter().all(|s| s.champion.is_none()),
            "nobody at 0 s"
        );
        select.countdown = PICK_SECONDS - 5.0;
        select.advance_picks();
        assert!(select.red[0].champion.is_some(), "red opens at 2.5 s");
        assert!(select.blue[1].champion.is_some(), "blue answers at 4.5 s");
        assert!(select.red[1].champion.is_none(), "not yet 7 s");
        select.countdown = 1.0;
        select.advance_picks();
        let (blue, red) = select.lineups();
        assert_eq!((blue.len(), red.len()), (5, 5));
        assert_eq!(blue[0], 4, "you are first, with your highlight");
        let mut all: Vec<usize> = blue.iter().chain(&red).copied().collect();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 10, "ten different heroes");
        assert!(!select.is_picked(4), "your highlight is never taken");
    }

    #[test]
    fn bots_fill_missing_types_first() {
        let mut select = HeroSelect::new(roster(), 0, true);
        select.reset_picks(99);
        select.fill_picks();
        for team in [&select.blue, &select.red] {
            let mut classes: Vec<&str> = team
                .iter()
                .enumerate()
                .filter_map(|(i, slot)| {
                    if std::ptr::eq(team, &select.blue) && i == 0 {
                        Some(select.selected)
                    } else {
                        slot.champion
                    }
                })
                .map(|i| select.champions[i].class.as_str())
                .collect();
            classes.sort();
            classes.dedup();
            assert_eq!(classes.len(), 3, "each team has melee, ranged and magic");
        }
    }

    #[test]
    fn picked_heroes_cannot_be_chosen() {
        let mut select = HeroSelect::new(roster(), 0, true);
        select.reset_picks(7);
        select.red[0].champion = Some(1);
        let slot = select.visible.iter().position(|&i| i == 1).unwrap();
        select.select_slot(slot);
        assert_eq!(select.selected, 0, "click on a picked card is ignored");
        for _ in 0..40 {
            select.cycle(1);
            assert_ne!(select.selected, 1, "cycling steps over it");
        }
        select.reset_picks(7);
        assert!(!select.is_picked(1), "a new pick phase clears the columns");
    }

    #[test]
    fn locking_in_fills_the_teams_and_counts_to_the_match() {
        let mut select = HeroSelect::new(roster(), 0, false);
        select.begin(MatchMode::Bot);
        let mine = select.selected;
        select.lock_in();
        let (blue, red) = select.lineups();
        assert_eq!(
            (blue.len(), red.len()),
            (5, 5),
            "every bot locks in with you"
        );
        assert_eq!(select.starting_in(), Some(LOCKED_SECONDS as u32));
        // The pick timer stops and a second lock-in does not restart the count.
        assert!(!select.tick_countdown(PICK_SECONDS));
        select.tick_locked(1.0);
        select.lock_in();
        assert_eq!(select.starting_in(), Some(4));
        // Your hero is fixed; filters only change what the roster shows.
        select.cycle(1);
        select.select_slot(0);
        select.set_filter(2);
        assert_eq!(select.selected, mine);
        // Lane calls stay open: they are notes, not picks.
        select.toggle_lane(Lane::Top);
        assert_eq!(select.blue[0].lane, Some(Lane::Top));
        // The count ends on a drawn "loading" frame, then the match loads.
        select.tick_locked(3.5);
        assert_eq!(select.starting_in(), Some(1));
        assert!(!select.ready_to_load());
        select.tick_locked(1.0);
        assert_eq!(select.starting_in(), Some(0));
        assert!(select.ready_to_load());
        // The next match starts picking afresh.
        select.begin(MatchMode::Bot);
        assert_eq!(select.locked, None);
    }

    #[test]
    fn enter_cuts_the_count_but_keeps_the_loading_frame() {
        let mut select = HeroSelect::new(roster(), 0, false);
        select.begin(MatchMode::Bot);
        select.skip_countdown();
        assert_eq!(select.locked, None, "nothing to skip before locking in");
        select.lock_in();
        select.skip_countdown();
        assert!(!select.ready_to_load(), "one frame shows the loading line");
        select.tick_locked(0.016);
        assert!(select.ready_to_load());
    }

    #[test]
    fn blue_bots_call_the_lanes_you_leave_open() {
        use std::collections::HashSet;
        // With no call they leave mid for you, as before the picker.
        assert_eq!(
            bot_lanes(None),
            [Lane::Top, Lane::Carry, Lane::Support, Lane::Jungle]
        );
        for lane in Lane::ALL {
            let bots = bot_lanes(Some(lane));
            assert!(!bots.contains(&lane), "{lane:?} left to you");
            let all: HashSet<_> = bots.iter().copied().chain([lane]).collect();
            assert_eq!(all.len(), 5, "{lane:?}: one of each lane");
        }
    }

    #[test]
    fn default_calls_play_the_old_draft_roles() {
        use crate::animated::bots::roles_for;
        let blue: Vec<_> = bot_lanes(None).map(Lane::bot_role).to_vec();
        assert_eq!(blue, roles_for(0, 4));
        let red: Vec<_> = RED_LANES.map(Lane::bot_role).to_vec();
        assert_eq!(red, roles_for(1, 5));
    }

    #[test]
    fn a_lane_call_is_a_note_not_a_rule() {
        let mut select = HeroSelect::new(roster(), 0, true);
        select.begin(MatchMode::Bot);
        assert_eq!(select.blue[0].lane, None, "nobody calls for you");
        select.toggle_lane(Lane::Jungle);
        assert_eq!(select.blue[0].lane, Some(Lane::Jungle));
        assert!(
            select.blue[1..]
                .iter()
                .all(|slot| slot.lane != Some(Lane::Jungle)),
            "bots move off your lane"
        );
        // Clicking your lane again takes the call back.
        select.toggle_lane(Lane::Jungle);
        assert_eq!(select.blue[0].lane, None);
        // A call changes nothing about picking or locking in.
        select.set_lane(Some(Lane::Carry));
        let before = select.selected;
        select.fill_picks();
        let (blue, red) = select.lineups();
        assert_eq!((blue.len(), red.len()), (5, 5));
        assert_eq!(blue[0], before);
        // It carries over to the next pick phase.
        select.begin(MatchMode::Bot);
        assert_eq!(select.blue[0].lane, Some(Lane::Carry));
        assert_eq!(select.lanes().1, RED_LANES.map(Some).to_vec());
    }

    #[test]
    fn lane_names_parse_in_any_case() {
        assert_eq!(Lane::parse("MID"), Some(Lane::Mid));
        assert_eq!(Lane::parse(" support "), Some(Lane::Support));
        assert_eq!(Lane::parse("bot"), None);
    }

    #[test]
    fn lane_and_class_tabs_share_the_bar_without_overlap() {
        for (w, h) in [(1280.0, 720.0), (1920.0, 1080.0), (1024.0, 600.0)] {
            let (bx, by, bw, bh) = tabs_rect(w, h);
            let lanes = lane_rects(w, h);
            let filters = filter_rects(w, h);
            for &(x, y, rw, rh) in lanes.iter().chain(&filters) {
                assert!(x >= bx && x + rw <= bx + bw, "{w}x{h} inside the bar");
                assert!(y >= by && y + rh <= by + bh, "{w}x{h} inside the bar");
            }
            let last = lanes[lanes.len() - 1];
            assert!(
                last.0 + last.2 < show_label_x(w, h),
                "{w}x{h} lanes end before Show:"
            );
            assert!(show_label_x(w, h) < filters[0].0, "{w}x{h}");
            for (index, &(x, y, rw, rh)) in lanes.iter().enumerate() {
                let centre = ((x + rw * 0.5) as f64, (y + rh * 0.5) as f64);
                assert_eq!(lane_at(w, h, centre), Some(Lane::ALL[index]));
                assert_eq!(filter_at(w, h, centre), None);
            }
        }
    }

    #[test]
    fn team_rows_fit_inside_their_columns() {
        for (w, h) in [(1280.0, 720.0), (1920.0, 1080.0), (1024.0, 600.0)] {
            for team in [Team::Blue, Team::Red] {
                let (cx, cy, cw, ch) = team_column(w, h, team);
                for (x, y, rw, rh) in team_slot_rects(w, h, team) {
                    assert!(x >= cx && x + rw <= cx + cw, "{w}x{h} x");
                    assert!(y >= cy && y + rh <= cy + ch + 0.01, "{w}x{h} y");
                }
            }
            let blue = team_column(w, h, Team::Blue);
            let red = team_column(w, h, Team::Red);
            let (rx, _, rw, _) = roster_column(w, h);
            assert!(
                blue.0 + blue.2 < rx && rx + rw < red.0,
                "{w}x{h} columns apart"
            );
        }
    }

    #[test]
    fn the_spotlight_sits_on_the_parchment_under_the_roster() {
        for (w, h) in [(1280.0, 720.0), (1920.0, 1080.0)] {
            let (dx, dy, dw, dh) = detail_rect(w, h);
            let (sx, sy, sw, sh) = spotlight_rect(w, h);
            assert!(sx > dx && sx + sw < dx + dw, "{w}x{h} x");
            assert!(sy > dy && sy + sh < dy + dh, "{w}x{h} y");
            let (_, ry, _, rh) = roster_column(w, h);
            assert!(dy > ry + rh, "{w}x{h} under the roster");
            let (bx, by, bw, bh) = confirm_rect(w, h);
            let (fx, fy, fw, fh) = bottom_rect(w, h);
            assert!(bx >= fx && bx + bw <= fx + fw && by >= fy && by + bh <= fy + fh);
            assert!(by + bh < h, "{w}x{h} lock-in on screen");
            let (lx, ly, lw, lh) = leave_rect(w, h);
            assert!(
                lx + lw < w && ly + lh < dy,
                "{w}x{h} leave in the title bar"
            );
        }
    }

    #[test]
    fn clipped_descriptions_end_in_an_ellipsis() {
        let text = "Every third basic attack also hits enemies within 260 of the target";
        let (lines, clipped) = clip_lines(text, 20, 2);
        assert!(clipped);
        assert_eq!(lines.len(), 2);
        assert!(lines[1].ends_with("..."), "{lines:?}");
        assert!(
            lines.iter().all(|line| line.chars().count() <= 20),
            "{lines:?}"
        );
        assert_eq!(
            clip_lines("short", 20, 1),
            (vec!["short".to_string()], false)
        );
        let (lines, clipped) = clip_lines("anything at all", 20, 0);
        assert!(
            lines.is_empty() && clipped,
            "no lines: all of it is in the tooltip"
        );
        let (lines, _) = clip_lines("Supercalifragilistic expialidocious", 10, 1);
        assert_eq!(lines, vec!["Superca...".to_string()]);
    }

    #[test]
    fn descriptions_wrap_to_the_panel_width() {
        let lines = wrap_text("one two three four five six seven eight", 12);
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|line| line.chars().count() <= 12));
    }

    fn mage(id: &str) -> ChampionConfig {
        let mut champion = champion(id);
        champion.class = "MAGIC".to_string();
        champion
    }

    #[test]
    fn battle_spells_follow_the_lane_call_until_you_choose() {
        let mut select = HeroSelect::new(vec![mage("m0"), champion("c1")], 0, true);
        assert_eq!(select.spell_picks, ["ancient_teleport", "heal_group"]);
        select.set_lane(Some(Lane::Mid));
        assert_eq!(select.spell_picks, ["ancient_teleport", "ice_barrage"]);
        select.set_lane(Some(Lane::Support));
        assert_eq!(select.spell_picks, ["heal_group", "vengeance"]);
        // Choosing one yourself stops the lane refilling them.
        let entangle = select.spell_book.index_of("entangle").unwrap();
        select.choose_spell(0, entangle);
        assert_eq!(select.spell_picks, ["entangle", "vengeance"]);
        select.set_lane(Some(Lane::Mid));
        assert_eq!(select.spell_picks, ["entangle", "vengeance"]);
        // Picking the other slot's spell swaps them.
        let vengeance = select.spell_book.index_of("vengeance").unwrap();
        select.choose_spell(0, vengeance);
        assert_eq!(select.spell_picks, ["vengeance", "entangle"]);
    }

    #[test]
    fn only_a_magic_hero_opens_the_spellbook() {
        let mut select = HeroSelect::new(vec![mage("m0"), champion("c1")], 0, true);
        select.toggle_spell_picker(1);
        assert_eq!(select.spell_picker, Some(1));
        select.toggle_spell_picker(1);
        assert_eq!(select.spell_picker, None);
        select.toggle_spell_picker(0);
        // Highlighting another hero closes it; a melee hero cannot open it.
        select.select_slot(select.visible.iter().position(|&i| i == 1).unwrap());
        assert_eq!(select.spell_picker, None);
        select.toggle_spell_picker(0);
        assert_eq!(select.spell_picker, None);
    }

    #[test]
    fn team_rows_show_spells_for_mages_and_the_scroll_for_everyone_else() {
        let mut select = HeroSelect::new(vec![mage("m0"), champion("c1"), mage("m2")], 0, true);
        select.set_lane(Some(Lane::Mid));
        assert_eq!(
            select.row_spells(Team::Blue, 0),
            RowSpells::Spells(["ancient_teleport".into(), "ice_barrage".into()])
        );
        assert_eq!(select.row_spells(Team::Red, 0), RowSpells::Nothing);
        select.red[0].champion = Some(1);
        assert_eq!(select.row_spells(Team::Red, 0), RowSpells::Scroll);
        // A magic bot shows its lane call's pair.
        select.red[4].champion = Some(2);
        select.red[4].lane = Some(Lane::Support);
        assert_eq!(
            select.row_spells(Team::Red, 4),
            RowSpells::Spells(["heal_group".into(), "vengeance".into()])
        );
    }

    #[test]
    fn the_picker_groups_books_and_its_cells_are_hit_where_drawn() {
        let select = HeroSelect::new(vec![mage("m0")], 0, true);
        let order = select.picker_order();
        let books: Vec<&str> = order
            .iter()
            .map(|&i| select.spell_book.spells[i].book.as_str())
            .collect();
        assert_eq!(
            books,
            [
                "Standard", "Standard", "Ancient", "Ancient", "Lunar", "Lunar"
            ]
        );
        for (w, h) in [(1920.0, 1080.0), (1280.0, 720.0), (1024.0, 600.0)] {
            let (panel, cells, labels) = spell_picker_layout(w, h, &books);
            assert_eq!(cells.len(), 6);
            assert_eq!(labels.len(), 3);
            let inside = |r: Rect, p: Rect| {
                r.0 >= p.0 && r.1 >= p.1 && r.0 + r.2 <= p.0 + p.2 && r.1 + r.3 <= p.1 + p.3
            };
            assert!(
                panel.0 >= 0.0 && panel.0 + panel.2 <= w,
                "{w}x{h} panel on screen"
            );
            for (n, &cell) in cells.iter().enumerate() {
                assert!(inside(cell, panel), "{w}x{h} cell {n} inside the panel");
                let centre = ((cell.0 + 22.0) as f64, (cell.1 + 22.0) as f64);
                assert_eq!(spell_cell_at(w, h, centre, &books), Some(n));
            }
            // The picker opens above the slots, which sit under the recess.
            let slots = spell_slot_rects(w, h);
            assert!(panel.1 + panel.3 <= slots[0].1);
            let (_, sy, _, sh) = spotlight_rect(w, h);
            assert!(slots[0].1 >= sy + sh, "{w}x{h} slots under the hero");
            let detail = detail_rect(w, h);
            assert!(
                slots[0].1 + slots[0].3 <= detail.1 + detail.3,
                "{w}x{h} slots on the parchment"
            );
            let centre = ((slots[1].0 + 5.0) as f64, (slots[1].1 + 5.0) as f64);
            assert_eq!(spell_slot_at(w, h, centre), Some(1));
        }
    }
}
