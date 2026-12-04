//! Emote and ping wheels: the expression layer's only bespoke UI.
//!
//! They are overlays, not placed pieces, so they never steal space from the
//! score, ability bar or minimap. Four cache-named slots are enough to keep
//! the choice readable at a glance, with the remaining cooldown drawn next
//! to the highlighted slot.

use crate::draw::{DrawList, Rect};
use crate::theme::Theme;

const LAYER: i32 = 50;
const SLOTS: usize = 4;

/// Draw a wheel above the ability bar. Returns the area it occupied so the
/// client can hit-test clicks without duplicating the layout maths.
pub fn draw(theme: &Theme, list: &mut DrawList, state: &super::state::WheelState) -> Rect {
    let s = list.scale().max(1);
    let screen = list.screen();
    let entry_w = 132 * s;
    let entry_h = 22 * s;
    let gap = 4 * s;
    let width = entry_w + 2 * s;
    let height = (SLOTS as i32) * (entry_h + gap) + 26 * s;
    let x = (screen.w - width) / 2;
    let y = (screen.h * 62 / 100 - height / 2).max(s);
    let area = Rect::new(x, y, width, height);

    let previous = list.set_layer(LAYER);
    if let Some(panel) = theme.panel("panel.dark").or_else(|| theme.panel("panel")) {
        list.panel(panel, area);
    } else {
        list.rect(area, theme.colour("shade"));
    }

    let font = theme
        .font("font.bold")
        .or_else(|| theme.font("font.body"))
        .or_else(|| theme.font("font.small"));
    let small = theme.font("font.small").or(font);
    let text = theme.colour("text");
    let dim = theme.colour("text.dim");
    let title = theme.colour("text.title");
    if let Some(font) = font {
        list.text(font, &state.title, x + 8 * s, y + 16 * s, title);
    }
    for (index, entry) in state.entries.iter().take(SLOTS).enumerate() {
        let row_y = y + 26 * s + index as i32 * (entry_h + gap);
        let row = Rect::new(x + s, row_y, entry_w, entry_h);
        if index == state.selected {
            if let Some(panel) = theme.panel("button.osrs") {
                list.panel(panel, row);
            } else {
                list.rect(row, theme.colour("bar.back"));
            }
        }
        let label = format!("{}  {}", index + 1, entry.label);
        if let Some(font) = font {
            list.text(
                font,
                &label,
                x + 6 * s,
                row_y + entry_h - 5 * s,
                if entry.cooldown > 0.0 { dim } else { text },
            );
        }
        if let Some(icon) = entry.icon.as_deref() {
            let sprite = theme.sprite(icon);
            list.sprite(sprite, x + entry_w - 20 * s, row_y + 2 * s);
        }
        if entry.cooldown > 0.0 {
            if let (Some(font), Some(small)) = (font, small) {
                let seconds = format!("{:.1}", entry.cooldown);
                let w = small.width(&seconds) * s;
                list.text(
                    small,
                    &seconds,
                    x + entry_w - 22 * s - w as i32,
                    row_y + entry_h - 5 * s,
                    if entry.cooldown > 0.0 { dim } else { text },
                );
                let _ = font;
            }
        }
    }
    list.set_layer(previous);
    area
}

/// Which slot a window point selects, if any.
pub fn choice_at(area: Rect, s: u32, point: (i32, i32)) -> Option<usize> {
    let s = s.max(1) as i32;
    let entry_h = 22 * s;
    let gap = 4 * s;
    let top = area.y + 26 * s;
    let local_x = point.0 - area.x;
    let local_y = point.1 - top;
    if local_x < s || local_x > area.w - s || local_y < 0 {
        return None;
    }
    let index = local_y / (entry_h + gap);
    if index < 0 || index as usize >= SLOTS {
        return None;
    }
    let within = local_y % (entry_h + gap);
    (within <= entry_h).then_some(index as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choice_at_maps_each_row_to_its_slot() {
        let area = Rect::new(500, 200, 134, 114);
        assert_eq!(choice_at(area, 1, (520, 232)), Some(0));
        assert_eq!(choice_at(area, 1, (520, 258)), Some(1));
        assert_eq!(choice_at(area, 1, (520, 284)), Some(2));
        assert_eq!(choice_at(area, 1, (520, 310)), Some(3));
        assert_eq!(choice_at(area, 1, (520, 340)), None);
        assert_eq!(choice_at(area, 1, (400, 232)), None);
    }
}
