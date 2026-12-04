//! The stage 3 screen: the labelled rectangles from step B, with each
//! component drawn in its place as it is built. Until a component is built
//! its label is never mistaken for a working piece.

use crate::draw::DrawList;
use crate::hud::layout::{Layout, Piece};
use crate::hud::{
    ability_bar, ability_tooltip, announcements, chat, death, hitmarks, inventory, kill_feed,
    minimap, objectives, overhead, result, score_strip, scoreboard, shop, sketch, state::HudState,
    target_panel, team_frames, tooltip, unit_plates, wheel,
};
use crate::theme::Theme;

pub fn build(theme: &Theme, layout: &Layout, state: &HudState) -> DrawList {
    let mut list = sketch::pieces_without(
        theme,
        layout,
        &[
            Piece::Score,
            Piece::Ability,
            Piece::Minimap,
            Piece::Objectives,
            Piece::Team,
            Piece::Target,
            Piece::Inventory,
            Piece::Chat,
            Piece::Feed,
        ],
    );
    if state.death.is_none() {
        unit_plates::draw(theme, &mut list, &state.plates);
        hitmarks::draw(theme, &mut list, &state.hitmarks);
        overhead::draw(theme, &mut list, &state.overhead);
    }
    if let Some(area) = layout.get(Piece::Score) {
        score_strip::draw(theme, &mut list, area, &state.score);
    }
    if let Some(area) = layout.get(Piece::Ability) {
        ability_bar::draw(theme, &mut list, area, &state.ability);
    }
    if let Some(area) = layout.get(Piece::Minimap) {
        minimap::draw(theme, &mut list, area, &state.minimap);
    }
    if let Some(area) = layout.get(Piece::Objectives) {
        objectives::draw(theme, &mut list, area, &state.objectives);
    }
    if let Some(area) = layout.get(Piece::Team) {
        team_frames::draw(theme, &mut list, area, &state.allies);
    }
    if let (Some(area), Some(target)) = (layout.get(Piece::Target), state.target.as_ref()) {
        target_panel::draw(theme, &mut list, area, target);
    }
    if let Some(area) = layout.get(Piece::Inventory) {
        inventory::draw(theme, &mut list, area, &state.inventory, state.gold);
    }
    if let Some(area) = layout.get(Piece::Chat) {
        chat::draw(theme, &mut list, area, &state.chat);
    }
    if let Some(area) = layout.get(Piece::Feed) {
        kill_feed::draw(theme, &mut list, area, &state.feed);
    }
    if let Some(text) = state.announcement.as_deref() {
        announcements::draw(theme, &mut list, text);
    }
    if let Some(death) = state.death.as_ref() {
        death::draw(theme, &mut list, death);
    } else {
        if let Some(wheel) = state.wheel.as_ref() {
            wheel::draw(theme, &mut list, wheel);
        }
        if state.shop.open {
            shop::draw(theme, &mut list, &state.shop, state.gold);
        }
        if let Some(tooltip) = state.tooltip.as_ref() {
            tooltip::draw(theme, &mut list, tooltip);
        }
        if let Some(tip) = state.ability_tooltip.as_ref() {
            ability_tooltip::draw(theme, &mut list, tip);
        }
    }
    // Tab works while dead too: the board draws over the death panel.
    if let Some(board) = state.scoreboard.as_ref() {
        scoreboard::draw(theme, &mut list, board);
    }
    // The match's final screen covers the HUD, board and overlays.
    if let Some(result) = state.result.as_ref() {
        result::draw(theme, &mut list, result);
    }
    list
}
