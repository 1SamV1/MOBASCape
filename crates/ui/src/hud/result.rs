//! The end-of-match results panel (roadmap 7.3): the verdict, both teams'
//! K/D/A, creep score, net worth, items and hero damage, with the match's
//! MVP picked out in gold and Play again / Main menu at the foot.
//!
//! It is deliberately a single dense panel over a dimmed, frozen match: the
//! post-game window is for reading, not for another layer of windows.

use crate::Colour;
use crate::draw::{DrawList, Rect};
use crate::hud::state::{MatchResultState, ScoreRow};
use crate::theme::Theme;

const LAYER: i32 = 52;
pub const WIDTH: i32 = 760;
const TITLE: i32 = 58;
const COLUMNS: i32 = 18;
const TEAM_HEAD: i32 = 20;
const ROW: i32 = 28;
const GAP: i32 = 8;
const FOOT: i32 = 10;
const BUTTON: i32 = 32;

const PORTRAIT_X: i32 = 12;
const NAME_X: i32 = 44;
const LEVEL_X: i32 = 178;
const LEVEL_W: i32 = 26;
const KDA_X: i32 = 208;
const KDA_W: i32 = 84;
const CS_X: i32 = 296;
const CS_W: i32 = 34;
const GOLD_X: i32 = 334;
const GOLD_W: i32 = 58;
const DAMAGE_X: i32 = 398;
const DAMAGE_BAR: i32 = 120;
const DAMAGE_VALUE_X: i32 = 524;
const ITEMS_X: i32 = 574;
const ITEM: i32 = 18;
const ITEM_GAP: i32 = 2;

/// What the player picked on the results panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultAction {
    PlayAgain,
    MainMenu,
}

/// Rows a team block takes, even when empty, so the headers cannot collide.
fn rows(team: &[ScoreRow]) -> i32 {
    team.len().max(1) as i32
}

/// The panel height at scale 1, from the two lineups.
pub fn panel_height(blue: usize, red: usize) -> i32 {
    TITLE
        + COLUMNS
        + TEAM_HEAD
        + blue.max(1) as i32 * ROW
        + GAP
        + TEAM_HEAD
        + red.max(1) as i32 * ROW
        + FOOT
        + BUTTON
        + 10
}

/// The centred panel, cut to the window when the window is small.
pub fn panel_rect(screen: Rect, scale: i32, blue: usize, red: usize) -> Rect {
    let s = scale.max(1);
    let w = (WIDTH * s).min(screen.w);
    let h = (panel_height(blue, red) * s).min(screen.h);
    Rect::new(
        screen.x + (screen.w - w) / 2,
        (screen.y + (screen.h - h) / 2).max(screen.y),
        w,
        h,
    )
}

/// The two buttons at the foot, left to right.
pub fn button_rects(area: Rect, scale: i32) -> [(ResultAction, Rect); 2] {
    let s = scale.max(1);
    let w = 188 * s;
    let h = BUTTON * s;
    let gap = 24 * s;
    let y = area.bottom() - h - 10 * s;
    let left = area.x + (area.w - (w * 2 + gap)) / 2;
    [
        (ResultAction::PlayAgain, Rect::new(left, y, w, h)),
        (ResultAction::MainMenu, Rect::new(left + w + gap, y, w, h)),
    ]
}

/// Which button, if any, the mouse is over.
pub fn action_at(screen: Rect, scale: i32, mouse: (i32, i32)) -> Option<ResultAction> {
    let area = panel_rect(screen, scale, 5, 5);
    button_rects(area, scale)
        .into_iter()
        .find(|(_, rect)| {
            mouse.0 >= rect.x
                && mouse.0 < rect.right()
                && mouse.1 >= rect.y
                && mouse.1 < rect.bottom()
        })
        .map(|(action, _)| action)
}

struct Ink {
    text: Colour,
    quiet: Colour,
    gold: Colour,
    blue: Colour,
    red: Colour,
}

pub fn draw(theme: &Theme, list: &mut DrawList, result: &MatchResultState) {
    let s = list.scale();
    let screen = list.screen();
    let area = panel_rect(screen, s, result.blue.len(), result.red.len());
    let previous = list.set_layer(LAYER);
    // Dim the frozen match first, then the stone panel over it.
    list.rect(screen, [0.0, 0.0, 0.0, 0.58]);
    list.push_clip(area);
    match theme
        .panel("panel.frame")
        .or_else(|| theme.panel("panel.stone"))
        .or_else(|| theme.panel("panel.dark"))
    {
        Some(panel) => list.panel(panel, area),
        None => list.rect(area, [0.04, 0.04, 0.05, 0.97]),
    }

    let ink = Ink {
        text: theme.colour("text"),
        quiet: theme.colour("text.quiet"),
        gold: theme.colour("announcement"),
        blue: theme.colour("text.team.blue"),
        red: theme.colour("text.team.red"),
    };
    let small = theme.font("font.small").or(theme.font("font.body"));
    let bold = theme.font("font.bold").or(small);
    let title = theme.font("font.title").or(bold);
    let mid =
        |font: &crate::font::Font, top: i32, height: i32| top + (height * s + font.ascent * s) / 2;

    // Verdict, score and clock.
    if let Some(font) = title {
        let verdict = if result.won { "VICTORY" } else { "DEFEAT" };
        let colour = if result.won { ink.blue } else { ink.red };
        let width = font.width(verdict) * s;
        list.text(
            font,
            verdict,
            area.x + (area.w - width) / 2,
            area.y + 32 * s,
            colour,
        );
    }
    if let Some(font) = small {
        let score = format!(
            "BLUE {}   {}   RED {}",
            MatchResultState::kills(&result.blue),
            result.clock,
            MatchResultState::kills(&result.red)
        );
        let width = font.width(&score) * s;
        list.text(
            font,
            &score,
            area.x + (area.w - width) / 2,
            area.y + 50 * s,
            ink.quiet,
        );
    }

    let mut y = area.y + TITLE * s;
    if let Some(font) = small {
        let baseline = mid(font, y, COLUMNS);
        list.text(font, "Hero", area.x + NAME_X * s, baseline, ink.quiet);
        for (label, x, w) in [
            ("Lvl", LEVEL_X, LEVEL_W),
            ("K / D / A", KDA_X, KDA_W),
            ("CS", CS_X, CS_W),
            ("Gold", GOLD_X, GOLD_W),
        ] {
            centred(
                list,
                font,
                label,
                area.x + x * s,
                w * s,
                baseline,
                ink.quiet,
            );
        }
        list.text(
            font,
            "Hero damage",
            area.x + DAMAGE_X * s,
            baseline,
            ink.quiet,
        );
        list.text(font, "Items", area.x + ITEMS_X * s, baseline, ink.quiet);
    }
    y += COLUMNS * s;

    let peak = result.damage_peak().max(1);
    for (blue, team, name, colour) in [
        (true, &result.blue, "BLUE TEAM", ink.blue),
        (false, &result.red, "RED TEAM", ink.red),
    ] {
        if !blue {
            y += GAP * s;
        }
        if let Some(font) = bold {
            let baseline = mid(font, y, TEAM_HEAD);
            list.text(font, name, area.x + 10 * s, baseline, colour);
            let total = format!(
                "{} kills   {} gold",
                MatchResultState::kills(team),
                MatchResultState::gold(team)
            );
            right(
                list,
                font,
                &total,
                area.x + (WIDTH - 12) * s,
                baseline,
                ink.quiet,
            );
        }
        list.rect(
            Rect::new(area.x + 6 * s, y + TEAM_HEAD * s - s, area.w - 12 * s, s),
            [colour[0], colour[1], colour[2], 0.45],
        );
        y += TEAM_HEAD * s;
        for (index, row) in team.iter().enumerate() {
            let mvp = result.mvp == Some((blue, index));
            draw_row(theme, list, area, y, row, colour, &ink, small, mvp, peak);
            y += ROW * s;
        }
        y += (rows(team) - team.len() as i32) * ROW * s;
    }

    // The two buttons.
    for (action, rect) in button_rects(area, s) {
        slot(theme, list, rect);
        let label = match action {
            ResultAction::PlayAgain => "PLAY AGAIN",
            ResultAction::MainMenu => "MAIN MENU",
        };
        if let Some(font) = bold {
            let width = font.width(label) * s;
            list.text(
                font,
                label,
                rect.x + (rect.w - width) / 2,
                rect.y + (rect.h + font.ascent * s) / 2,
                ink.gold,
            );
        }
    }
    if let Some(font) = small {
        let hint = "ENTER PLAY AGAIN    ESC MAIN MENU";
        let width = font.width(hint) * s;
        list.text(
            font,
            hint,
            area.x + (area.w - width) / 2,
            area.bottom() - 4 * s,
            ink.quiet,
        );
    }

    list.pop_clip();
    list.set_layer(previous);
}

#[allow(clippy::too_many_arguments)]
fn draw_row(
    theme: &Theme,
    list: &mut DrawList,
    area: Rect,
    y: i32,
    row: &ScoreRow,
    colour: Colour,
    ink: &Ink,
    font: Option<&crate::font::Font>,
    mvp: bool,
    peak: u32,
) {
    let s = list.scale();
    if mvp {
        // The MVP's row is washed gold and its portrait gets a gold pin.
        list.rect(
            Rect::new(area.x + 4 * s, y + s, area.w - 8 * s, (ROW - 2) * s),
            [0.55, 0.45, 0.18, 0.24],
        );
    }

    let portrait = Rect::new(area.x + PORTRAIT_X * s, y + 2 * s, 24 * s, 24 * s);
    slot(theme, list, portrait);
    let inner = Rect::new(
        portrait.x + 2 * s,
        portrait.y + 2 * s,
        portrait.w - 4 * s,
        portrait.h - 4 * s,
    );
    list.rect(inner, [colour[0], colour[1], colour[2], 0.22]);
    if mvp {
        list.rect(inner, [0.95, 0.78, 0.25, 0.55]);
    }
    let Some(font) = font else {
        return;
    };
    let baseline = y + (ROW * s + font.ascent * s) / 2;

    // Name, clipped so a long hero cannot spill into the level column.
    list.push_clip(Rect::new(
        area.x + NAME_X * s,
        y,
        (LEVEL_X - NAME_X - 4) * s,
        ROW * s,
    ));
    let prefix = if mvp { "MVP " } else { "" };
    list.text(
        font,
        &format!("{prefix}{}", row.name),
        area.x + NAME_X * s,
        baseline,
        if mvp { ink.gold } else { ink.text },
    );
    list.pop_clip();

    centred(
        list,
        font,
        &row.level.to_string(),
        area.x + LEVEL_X * s,
        LEVEL_W * s,
        baseline,
        ink.text,
    );
    centred(
        list,
        font,
        &format!("{} / {} / {}", row.kills, row.deaths, row.assists),
        area.x + KDA_X * s,
        KDA_W * s,
        baseline,
        ink.text,
    );
    centred(
        list,
        font,
        &row.creep_score.to_string(),
        area.x + CS_X * s,
        CS_W * s,
        baseline,
        ink.text,
    );
    centred(
        list,
        font,
        &gold_text(row.gold),
        area.x + GOLD_X * s,
        GOLD_W * s,
        baseline,
        ink.gold,
    );

    // Damage bar: the team colour, scaled to the match's highest line.
    let bar = Rect::new(area.x + DAMAGE_X * s, y + 9 * s, DAMAGE_BAR * s, 10 * s);
    list.rect(bar, [0.10, 0.09, 0.08, 0.9]);
    let filled = (row.damage as f32 / peak as f32).clamp(0.0, 1.0);
    if filled > 0.0 {
        list.rect(
            Rect::new(bar.x, bar.y, (bar.w as f32 * filled) as i32, bar.h),
            [colour[0], colour[1], colour[2], 0.85],
        );
    }
    right(
        list,
        font,
        &row.damage.to_string(),
        area.x + (DAMAGE_VALUE_X + 34) * s,
        baseline,
        ink.text,
    );

    // Six item slots, cache icons when the row has them.
    for n in 0..6 {
        let rect = Rect::new(
            area.x + (ITEMS_X + n as i32 * (ITEM + ITEM_GAP)) * s,
            y + 5 * s,
            ITEM * s,
            ITEM * s,
        );
        slot(theme, list, rect);
        if let Some(role) = row.items.get(n)
            && theme.has_sprite(role)
        {
            list.sprite_fit(
                theme.sprite(role),
                Rect::new(rect.x + s, rect.y + s, rect.w - 2 * s, rect.h - 2 * s),
            );
        }
    }
}

fn slot(theme: &Theme, list: &mut DrawList, rect: Rect) {
    match theme.panel("panel.slot") {
        Some(panel) => list.panel(panel, rect),
        None => list.rect(rect, [0.08, 0.07, 0.06, 0.95]),
    }
}

fn gold_text(gold: u32) -> String {
    if gold >= 10_000 {
        let tenths = (gold + 50) / 100;
        format!("{}.{}k", tenths / 10, tenths % 10)
    } else {
        gold.to_string()
    }
}

fn centred(
    list: &mut DrawList,
    font: &crate::font::Font,
    words: &str,
    x: i32,
    width: i32,
    baseline: i32,
    colour: Colour,
) {
    let w = font.width(words) * list.scale();
    list.text(font, words, x + (width - w) / 2, baseline, colour);
}

fn right(
    list: &mut DrawList,
    font: &crate::font::Font,
    words: &str,
    right: i32,
    baseline: i32,
    colour: Colour,
) {
    let w = font.width(words) * list.scale();
    list.text(font, words, right - w, baseline, colour);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_and_its_buttons_stay_inside_a_small_window() {
        for (w, h) in [(1024, 600), (1280, 720), (1920, 1080)] {
            let screen = Rect::new(0, 0, w, h);
            let area = panel_rect(screen, 1, 5, 5);
            assert!(area.x >= 0 && area.y >= 0);
            assert!(area.right() <= w && area.bottom() <= h, "{w}x{h}");
            for (_, rect) in button_rects(area, 1) {
                assert!(rect.x >= area.x && rect.right() <= area.right());
                assert!(rect.y >= area.y && rect.bottom() <= area.bottom());
            }
        }
    }

    #[test]
    fn the_panel_is_a_fixed_row_per_hero() {
        assert_eq!(
            panel_height(5, 5) - panel_height(4, 5),
            ROW,
            "one fewer blue hero means one fewer row"
        );
        assert_eq!(
            panel_height(0, 0),
            panel_height(1, 1),
            "an empty team still reserves its row"
        );
    }

    #[test]
    fn the_buttons_do_not_overlap_and_clicks_land_in_them() {
        let screen = Rect::new(0, 0, 1280, 720);
        let area = panel_rect(screen, 1, 5, 5);
        let [play, menu] = button_rects(area, 1);
        assert!(play.1.right() < menu.1.x);
        let at = |rect: Rect| (rect.x + rect.w / 2, rect.y + rect.h / 2);
        assert_eq!(
            action_at(screen, 1, at(play.1)),
            Some(ResultAction::PlayAgain)
        );
        assert_eq!(
            action_at(screen, 1, at(menu.1)),
            Some(ResultAction::MainMenu)
        );
        assert_eq!(action_at(screen, 1, (0, 0)), None);
    }
}
