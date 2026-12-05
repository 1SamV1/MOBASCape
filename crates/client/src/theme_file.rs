//! Reads a theme file and makes a theme of it from the game cache.
//!
//! This is the only place that knows both sides: the file names roles and
//! says which cache sprite or font each one is; the drawing layer is handed
//! plain images under those roles and never sees an id. A theme made of
//! other art needs another loader like this one and nothing else changed.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use rift_cache::font::{FONT_INDEX, char_of};
use rift_cache::sprite::SPRITE_INDEX;
use rift_cache::{Cache, Font, SpriteSheet};
use rift_ui::Theme;
use rift_ui::atlas::Image;
use rift_ui::theme::{GlyphSource, ThemeBuilder};
use serde::Deserialize;

#[derive(Deserialize)]
struct ThemeFile {
    #[serde(default)]
    sprites: BTreeMap<String, SpriteRef>,
    #[serde(default)]
    panels: BTreeMap<String, PanelRef>,
    #[serde(default)]
    fonts: BTreeMap<String, FontRef>,
    /// "#rrggbb" or "#rrggbbaa".
    #[serde(default)]
    colours: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct SpriteRef {
    sprite: u32,
    #[serde(default)]
    frame: usize,
}

/// A panel is either cut from one cache sprite or a flat colour. Flat
/// panels are for pieces the reference draws as plain see-through
/// rectangles, which have no sprite to cut.
#[derive(Deserialize)]
#[serde(untagged)]
enum PanelRef {
    Sprite {
        sprite: u32,
        #[serde(default)]
        frame: usize,
        /// How much of the left, top, right and bottom is kept as it is.
        insets: [u32; 4],
    },
    Solid {
        /// "#rrggbb" or "#rrggbbaa".
        solid: String,
    },
    /// A window joined from the cache's background tile, edge and corner
    /// sprites (see `stone.rs`), repeated with 32px insets.
    Frame { frame: FrameRef },
}

#[derive(Deserialize)]
struct FrameRef {
    tile: u32,
    #[serde(default = "full_shade")]
    shade: f32,
    /// Top, left, bottom, right.
    edges: [u32; 4],
    /// Top-left, top-right, bottom-left, bottom-right.
    corners: [u32; 4],
}

fn full_shade() -> f32 {
    1.0
}

#[derive(Deserialize)]
struct FontRef {
    font: u32,
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn load(cache: &Cache, path: &Path) -> Result<Theme> {
    load_with_items(cache, path, &[])
}

/// Load the theme and bake the OSRS inventory icon for every item in `items`.
/// The role is `icon.item.<key>`; a failed bake leaves the role out, and the
/// component falls back to its colour swatch instead of a missing image.
pub fn load_with_items(cache: &Cache, path: &Path, items: &[(String, u32)]) -> Result<Theme> {
    load_with_items_and_minimap(cache, path, items, None)
}

/// The same, plus the cache-derived terrain minimap used by the live HUD.
pub fn load_with_items_and_minimap(
    cache: &Cache,
    path: &Path,
    items: &[(String, u32)],
    minimap: Option<&image::RgbaImage>,
) -> Result<Theme> {
    load_with_items_minimap_and_portrait(cache, path, items, minimap, None, &[])
}

/// The same, plus the cache-baked champion portrait for the live team frames.
pub fn load_with_items_minimap_and_portrait(
    cache: &Cache,
    path: &Path,
    items: &[(String, u32)],
    minimap: Option<&image::RgbaImage>,
    portrait: Option<&image::RgbaImage>,
    extra_sprites: &[(String, u32)],
) -> Result<Theme> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading theme {}", path.display()))?;
    let file: ThemeFile =
        serde_json::from_str(&text).with_context(|| format!("parsing theme {}", path.display()))?;

    let mut builder = ThemeBuilder::new();
    for (role, sprite) in &file.sprites {
        let image = frame_image(cache, sprite.sprite, sprite.frame)
            .with_context(|| format!("sprite role {role}"))?;
        builder.sprite(role, image);
    }
    for (role, panel) in &file.panels {
        match panel {
            PanelRef::Sprite {
                sprite,
                frame,
                insets,
            } => {
                let image = frame_image(cache, *sprite, *frame)
                    .with_context(|| format!("panel role {role}"))?;
                builder
                    .panel(role, image, *insets)
                    .map_err(|why| anyhow!(why))?;
            }
            PanelRef::Solid { solid } => {
                let colour = parse_colour(solid).with_context(|| format!("panel role {role}"))?;
                builder.solid_panel(role, colour);
            }
            PanelRef::Frame { frame } => {
                let spec = crate::stone::FrameSpec {
                    tile: frame.tile,
                    shade: frame.shade,
                    edges: frame.edges,
                    corners: frame.corners,
                };
                let joined = crate::stone::compose(cache, &spec)
                    .with_context(|| format!("panel role {role}"))?;
                let (w, h) = joined.dimensions();
                let pixels = joined.pixels().map(|p| p.0).collect();
                let inset = crate::stone::CORNER;
                builder
                    .panel(role, Image::new(w as usize, h as usize, pixels), [inset; 4])
                    .map_err(|why| anyhow!(why))?;
            }
        }
    }
    for (role, font) in &file.fonts {
        add_font(cache, &mut builder, role, font.font)
            .with_context(|| format!("font role {role}"))?;
    }
    for (role, colour) in &file.colours {
        builder.colour(
            role,
            parse_colour(colour).with_context(|| format!("colour role {role}"))?,
        );
    }
    for (key, item_id) in items {
        match crate::item_icons::load_or_bake(cache, *item_id) {
            Ok(image) => builder.sprite(&format!("icon.item.{key}"), image),
            Err(err) => tracing::warn!("item icon {key} ({item_id}): {err:#}"),
        }
    }
    if let Some(minimap) = minimap {
        builder.sprite("minimap.terrain", minimap_sprite_image(minimap));
    }
    if let Some(portrait) = portrait {
        builder.sprite("portrait.self", portrait_sprite_image(portrait));
        builder.sprite("portrait.map", map_portrait_image(portrait));
    }
    // Code-supplied cache sprites, such as champion ability icons. A missing
    // sprite leaves the role out and the component keeps its fallback.
    for (role, sprite) in extra_sprites {
        match frame_image(cache, *sprite, 0) {
            Ok(image) => builder.sprite(role, image),
            Err(err) => tracing::warn!("sprite role {role} ({sprite}): {err:#}"),
        }
    }
    Ok(builder.build())
}

/// Fit a baked 256px champion portrait to the team frame's 36px slot. The
/// component scales it again with the interface, so 64px keeps the atlas
/// small without losing the face at scale 4.
fn portrait_sprite_image(portrait: &image::RgbaImage) -> Image {
    let resized = image::imageops::resize(portrait, 64, 64, image::imageops::FilterType::Lanczos3);
    Image::new(
        64,
        64,
        resized
            .pixels()
            .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]])
            .collect(),
    )
}

/// Edge of the minimap's hero portrait, a disc inside the hero's ring.
const MAP_PORTRAIT: u32 = 16;

/// The portrait as a small disc for the minimap ring: the upper middle of
/// the baked image (the head and shoulders), with the corners cut clear.
fn map_portrait_image(portrait: &image::RgbaImage) -> Image {
    let (w, h) = portrait.dimensions();
    let side = (w.min(h) as f32 * 0.62) as u32;
    let face = image::imageops::crop_imm(portrait, (w - side) / 2, h / 12, side, side).to_image();
    let small = image::imageops::resize(
        &face,
        MAP_PORTRAIT,
        MAP_PORTRAIT,
        image::imageops::FilterType::Lanczos3,
    );
    let r = MAP_PORTRAIT as f32 / 2.0;
    Image::new(
        MAP_PORTRAIT as usize,
        MAP_PORTRAIT as usize,
        small
            .enumerate_pixels()
            .map(|(x, y, pixel)| {
                let dx = x as f32 + 0.5 - r;
                let dy = y as f32 + 0.5 - r;
                if dx * dx + dy * dy <= r * r {
                    // Opaque, over a dark backing, so a transparent part
                    // of the bake still reads as part of the disc.
                    let a = pixel[3] as f32 / 255.0;
                    let mix = |c: u8| (c as f32 * a + 14.0 * (1.0 - a)).round() as u8;
                    [mix(pixel[0]), mix(pixel[1]), mix(pixel[2]), 255]
                } else {
                    [0, 0, 0, 0]
                }
            })
            .collect(),
    )
}

/// Fit the baked terrain map to the live minimap's 254 by 252 picture.
fn minimap_sprite_image(minimap: &image::RgbaImage) -> Image {
    let resized = image::imageops::resize(minimap, 254, 254, image::imageops::FilterType::Nearest);
    Image::new(
        254,
        254,
        resized
            .pixels()
            .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]])
            .collect(),
    )
}

fn sheet(cache: &Cache, id: u32) -> Result<SpriteSheet> {
    let group = cache
        .group(SPRITE_INDEX, id)
        .with_context(|| format!("reading sprite {id}"))?;
    Ok(SpriteSheet::decode(id, &group.data)?)
}

/// One frame of a sprite as a plain image, in its place within the sheet's
/// full size, which is how the game lines a sprite up.
fn frame_image(cache: &Cache, id: u32, frame: usize) -> Result<Image> {
    let sheet = sheet(cache, id)?;
    let Some(found) = sheet.frames.get(frame) else {
        bail!(
            "sprite {id} has {} frames, not a frame {frame}",
            sheet.frames.len()
        );
    };
    if found.width == 0 || found.height == 0 {
        bail!("sprite {id} frame {frame} is empty");
    }
    let pixels = found.rgba(&sheet.palette);
    let fits = found.offset_x + found.width <= sheet.width
        && found.offset_y + found.height <= sheet.height;
    if !fits {
        return Ok(Image::new(found.width, found.height, pixels));
    }
    let mut whole = vec![[0u8; 4]; sheet.width * sheet.height];
    for y in 0..found.height {
        for x in 0..found.width {
            whole[(found.offset_y + y) * sheet.width + found.offset_x + x] =
                pixels[y * found.width + x];
        }
    }
    Ok(Image::new(sheet.width, sheet.height, whole))
}

fn add_font(cache: &Cache, builder: &mut ThemeBuilder, role: &str, id: u32) -> Result<()> {
    let measurements = cache
        .group(FONT_INDEX, id)
        .with_context(|| format!("reading font {id}"))?
        .data;
    let letters = sheet(cache, id)?;
    let font = Font::decode(id, &measurements, &letters)?;
    if let Some(note) = &font.note {
        tracing::warn!("font {id} ({role}): {note}");
    }
    let glyphs = (0..=255u8)
        .map(|code| {
            let glyph = font.glyphs[code as usize];
            let image = letters
                .frames
                .get(code as usize)
                .filter(|frame| frame.width != 0 && frame.height != 0)
                .map(|frame| Image::new(frame.width, frame.height, frame.rgba(&letters.palette)));
            GlyphSource {
                character: char_of(code),
                image,
                left: glyph.left,
                top: glyph.top,
                advance: glyph.advance,
            }
        })
        .collect();
    let line_height = font.max_ascent.max(font.ascent) + font.max_descent.max(0) + 1;
    builder.font(role, glyphs, font.ascent, line_height);
    Ok(())
}

fn parse_colour(text: &str) -> Result<rift_ui::Colour> {
    let hex = text
        .strip_prefix('#')
        .ok_or_else(|| anyhow!("colour {text:?} does not start with #"))?;
    if hex.len() != 6 && hex.len() != 8 {
        bail!("colour {text:?} is not #rrggbb or #rrggbbaa");
    }
    let part = |at: usize| -> Result<f32> {
        let byte = u8::from_str_radix(&hex[at..at + 2], 16)
            .with_context(|| format!("colour {text:?} is not hexadecimal"))?;
        Ok(byte as f32 / 255.0)
    };
    Ok([
        part(0)?,
        part(2)?,
        part(4)?,
        if hex.len() == 8 { part(6)? } else { 1.0 },
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_minimap_picture_is_fitted_to_the_live_picture() {
        let minimap = image::RgbaImage::from_pixel(256, 256, image::Rgba([4, 8, 12, 255]));
        let image = minimap_sprite_image(&minimap);
        assert_eq!((image.width, image.height), (254, 254));
        assert_eq!(image.pixels[0], [4, 8, 12, 255]);
    }

    #[test]
    fn the_live_portrait_is_fitted_to_the_team_slot() {
        let portrait = image::RgbaImage::from_pixel(256, 256, image::Rgba([40, 80, 120, 255]));
        let image = portrait_sprite_image(&portrait);
        assert_eq!((image.width, image.height), (64, 64));
        assert_eq!(image.pixels[0], [40, 80, 120, 255]);
    }

    #[test]
    fn the_map_portrait_is_a_small_disc() {
        let portrait = image::RgbaImage::from_pixel(256, 256, image::Rgba([40, 80, 120, 255]));
        let image = map_portrait_image(&portrait);
        assert_eq!((image.width, image.height), (16, 16));
        assert_eq!(image.pixels[0][3], 0, "corner is cut clear");
        assert_eq!(image.pixels[8 * 16 + 8], [40, 80, 120, 255]);
    }

    #[test]
    fn flat_panel_colours_parse() {
        let colour = parse_colour("#10203080").unwrap();
        let byte = |value: f32| (value * 255.0).round() as u8;
        assert_eq!(
            [
                byte(colour[0]),
                byte(colour[1]),
                byte(colour[2]),
                byte(colour[3])
            ],
            [16, 32, 48, 128]
        );
        assert!(parse_colour("#12345").is_err());
        assert!(parse_colour("102030").is_err());
        assert!(parse_colour("#zzzzzz").is_err());
    }

    /// The real theme, when the pinned cache has been unpacked; `None` in a
    /// checkout that has no cache, so the test still runs without one.
    fn pinned_theme() -> Option<(std::path::PathBuf, Theme)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let cache = root.join(".cache/osrs-235/cache");
        if !cache.join("main_file_cache.dat2").exists() {
            return None;
        }
        let cache = Cache::open(&cache).expect("the pinned cache opens");
        let theme = load(&cache, &root.join("data/ui/theme.json")).expect("the theme loads");
        Some((root, theme))
    }

    #[test]
    fn the_stage_three_roles_load_from_the_pinned_cache_when_it_is_present() {
        let Some((_, theme)) = pinned_theme() else {
            return;
        };
        for role in [
            "font.small",
            "font.body",
            "font.bold",
            "font.title",
            "panel.stone",
            "panel.dark",
            "panel.parchment",
            "panel.slot",
            "button.stone",
            "button.stone.red",
            "icon.kills",
            "icon.team.blue",
            "icon.team.red",
            "icon.gold",
            "orb.ring",
            "icon.skull",
            "icon.hitmark.damage",
            "icon.hitmark.poison",
            "icon.hitmark.disease",
            "icon.hitmark.venom",
            "icon.hitmark.heal",
            "icon.hitmark.miss",
            "icon.hitmark.max",
        ] {
            let found =
                theme.font(role).is_some() || theme.panel(role).is_some() || theme.has_sprite(role);
            assert!(found, "role {role} is missing");
        }
        for role in [
            "text",
            "text.quiet",
            "text.dim",
            "text.title",
            "text.overhead.tag",
            "text.level",
            "text.camp.might",
            "text.camp.swift",
            "announcement",
            "bar.health",
            "shade",
            "dim",
        ] {
            assert!(theme.has_colour(role), "colour {role} is missing");
        }
        let sheet = rift_ui::theme_sheet::build(&theme, (1920, 1080), None);
        assert!(
            sheet.len() > 200,
            "the theme sheet has {} quads",
            sheet.len()
        );
    }

    #[test]
    fn every_item_with_a_cache_id_gets_a_cache_baked_icon() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let cache_path = root.join(".cache/osrs-235/cache");
        if !cache_path.join("main_file_cache.dat2").exists() {
            return;
        }
        let cache = Cache::open(&cache_path).expect("the pinned cache opens");
        let text = std::fs::read_to_string(root.join("data/items/items.json")).expect("items");
        let items: Vec<crate::items::ItemConfig> = serde_json::from_str(&text).expect("item data");
        let icon_items: Vec<(String, u32)> = items
            .iter()
            .filter_map(|item| item.obj.map(|obj| (item.id.clone(), obj)))
            .collect();
        let theme = load_with_items(&cache, &root.join("data/ui/theme.json"), &icon_items)
            .expect("theme with item icons");
        for item in &items {
            if item.obj.is_some() {
                let role = format!("icon.item.{}", item.id);
                assert!(theme.has_sprite(&role), "missing {role}");
            }
        }
    }

    /// Write the theme sheet to `target/theme-sheet.ppm` for the eye, under
    /// the same conditions as the in-game sheet (step A). Ignored by
    /// default: it is evidence, not a unit test, and writes a picture.
    #[test]
    #[ignore = "writes a picture of the theme sheet for the eye"]
    fn the_theme_sheet_can_be_written_for_the_eye() {
        let Some((root, theme)) = pinned_theme() else {
            eprintln!("no pinned cache; nothing to draw");
            return;
        };
        let sheet = rift_ui::theme_sheet::build(&theme, (1920, 1080), None);
        let (vertices, indices) = sheet.finish();
        let (w, h) = (1920usize, 1080usize);
        let mut pixels = vec![[24u8, 24, 30, 255]; w * h];
        rift_ui::raster::render(&vertices, &indices, &theme.atlas, w, h, &mut pixels);
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for pixel in pixels {
            ppm.extend_from_slice(&pixel[..3]);
        }
        let path = root.join("target/theme-sheet.ppm");
        std::fs::write(&path, ppm).expect("write the theme sheet picture");
        eprintln!("theme sheet written to {}", path.display());
    }

    /// The step B labelled rectangles over a plain ground, for the eye. It
    /// is ignored by default: it writes a picture, and the game's own
    /// `--ui-layout` draws the same rectangles over a live match.
    #[test]
    #[ignore = "writes a picture of the labelled layout for the eye"]
    fn the_layout_sketch_can_be_written_for_the_eye() {
        let Some((root, theme)) = pinned_theme() else {
            eprintln!("no pinned cache; nothing to draw");
            return;
        };
        let state = rift_ui::hud::sample::state();
        let placed = rift_ui::hud::place(&state, (1920, 1080), None);
        let list = rift_ui::hud::stage3::build(&theme, &placed, &state);
        let (vertices, indices) = list.finish();
        let (w, h) = (1920usize, 1080usize);
        let mut pixels = vec![[24u8, 24, 30, 255]; w * h];
        rift_ui::raster::render(&vertices, &indices, &theme.atlas, w, h, &mut pixels);
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for pixel in pixels {
            ppm.extend_from_slice(&pixel[..3]);
        }
        let path = root.join("target/layout-1920.ppm");
        std::fs::write(&path, ppm).expect("write the layout picture");
        eprintln!(
            "layout written to {}: scale {}, usual {:.1}%, steps {:?}",
            path.display(),
            placed.scale,
            placed.usual_coverage * 100.0,
            placed.steps
        );
    }

    /// The assembled interface in the states step 15 compares: the strained
    /// whole at 1920 by 1080 and 1366 by 768, the death screen and the shop.
    /// Ignored by default because it writes pictures.
    #[test]
    #[ignore = "writes pictures of the assembled interface for the eye"]
    fn the_whole_stage_three_can_be_written_for_the_eye() {
        let Some((root, theme)) = pinned_theme() else {
            eprintln!("no pinned cache; nothing to draw");
            return;
        };
        let write = |name: &str, w: usize, h: usize, list: rift_ui::DrawList| {
            let (vertices, indices) = list.finish();
            let mut pixels = vec![[24u8, 24, 30, 255]; w * h];
            rift_ui::raster::render(&vertices, &indices, &theme.atlas, w, h, &mut pixels);
            let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
            for pixel in pixels {
                ppm.extend_from_slice(&pixel[..3]);
            }
            let path = root.join(format!("target/{name}.ppm"));
            std::fs::write(&path, ppm).expect("write the interface picture");
            path
        };

        for (name, window) in [
            ("stage3-whole-1920", (1920u32, 1080u32)),
            ("stage3-whole-1366", (1366, 768)),
        ] {
            let state = rift_ui::hud::sample::whole_for(window);
            let placed = rift_ui::hud::place(&state, window, None);
            let list = rift_ui::hud::stage3::build(&theme, &placed, &state);
            let path = write(name, window.0 as usize, window.1 as usize, list);
            eprintln!(
                "{}: scale {}, usual {:.1}%, steps {:?}",
                path.display(),
                placed.scale,
                placed.usual_coverage * 100.0,
                placed.steps
            );
        }

        let state = rift_ui::hud::sample::state();
        let placed = rift_ui::hud::place(&state, (1920, 1080), None);
        let list = rift_ui::hud::stage3::build(&theme, &placed, &state);
        let path = write("stage3-death-1920", 1920, 1080, list);
        eprintln!("{}: death state", path.display());

        let mut state = rift_ui::hud::sample::whole_for((1920, 1080));
        state.shop.open = true;
        state.tooltip = None;
        let placed = rift_ui::hud::place(&state, (1920, 1080), None);
        let list = rift_ui::hud::stage3::build(&theme, &placed, &state);
        let path = write("stage3-shop-1920", 1920, 1080, list);
        eprintln!("{}: shop state", path.display());
    }
}
