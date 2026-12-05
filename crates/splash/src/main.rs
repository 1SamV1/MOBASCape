//! A tiny, GPU-free startup splash.
//!
//! The AppImage launcher starts this before it touches git, cargo or the
//! client. It shows one original 3D key-art frame plus a short "RIFT is
//! starting" status, then exits when the client writes the done marker (or
//! after a timeout). Softbuffer keeps startup independent of Vulkan/wgpu.

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::Parser;
use font8x8::{BASIC_FONTS, UnicodeFonts};
use image::RgbaImage;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId, WindowLevel};

#[derive(Parser, Debug)]
#[command(name = "rift-splash", about = "MobaScape startup splash")]
struct Cli {
    /// Key art to display. Missing art still shows the title over a gradient.
    #[arg(long, default_value = "tools/appimage/splash.png")]
    image: PathBuf,
    /// The client writes this file after its first frame; the splash then exits.
    #[arg(long)]
    done_file: Option<PathBuf>,
    /// Safety valve if the client crashes before its first frame.
    #[arg(long, default_value_t = 120.0)]
    timeout: f32,
    /// Windowed mode for development and screenshots.
    #[arg(long)]
    windowed: bool,
    /// Window size in windowed mode, `WIDTHxHEIGHT`.
    #[arg(long, default_value = "1280x720")]
    size: String,
}

struct Splash {
    image: Option<RgbaImage>,
    done_file: Option<PathBuf>,
    deadline: Instant,
    timeout: f32,
    started: Instant,
    windowed: bool,
    window_size: (u32, u32),
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<winit::event_loop::OwnedDisplayHandle, Rc<Window>>>,
    last_poll: Instant,
    last_draw: Instant,
}

impl ApplicationHandler for Splash {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let mut attributes = Window::default_attributes()
            .with_title("Rift is starting")
            .with_decorations(self.windowed)
            .with_active(true)
            .with_resizable(false);
        attributes = if self.windowed {
            attributes.with_inner_size(LogicalSize::new(
                self.window_size.0 as f64,
                self.window_size.1 as f64,
            ))
        } else {
            attributes.with_fullscreen(Some(Fullscreen::Borderless(None)))
        };
        let window = match event_loop.create_window(attributes) {
            Ok(window) => Rc::new(window),
            Err(err) => {
                eprintln!("splash: cannot create window: {err}");
                event_loop.exit();
                return;
            }
        };
        window.set_cursor_visible(false);
        window.set_window_level(WindowLevel::AlwaysOnTop);
        window.focus_window();
        eprintln!(
            "splash: window created {}x{}",
            window.inner_size().width,
            window.inner_size().height
        );
        let context = match softbuffer::Context::new(event_loop.owned_display_handle()) {
            Ok(context) => context,
            Err(err) => {
                eprintln!("splash: cannot create softbuffer context: {err}");
                event_loop.exit();
                return;
            }
        };
        let surface = match softbuffer::Surface::new(&context, window.clone()) {
            Ok(surface) => surface,
            Err(err) => {
                eprintln!("splash: cannot create surface: {err}");
                event_loop.exit();
                return;
            }
        };
        window.request_redraw();
        self.window = Some(window);
        self.surface = Some(surface);
        self.started = Instant::now();
        self.deadline = self.started + Duration::from_secs_f32(self.timeout.max(1.0));
        event_loop.set_control_flow(ControlFlow::WaitUntil(
            Instant::now() + Duration::from_millis(50),
        ));
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && matches!(event.physical_key, PhysicalKey::Code(KeyCode::Escape)) =>
            {
                event_loop.exit()
            }
            WindowEvent::Resized(_) => self.draw_now(),
            WindowEvent::RedrawRequested => self.draw(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        if now >= self.deadline {
            event_loop.exit();
            return;
        }
        if self.done_file.as_ref().is_some_and(|path| path.is_file()) {
            event_loop.exit();
            return;
        }
        // Poll four times a second; redraw at the same beat for the dots.
        if now.duration_since(self.last_poll) >= Duration::from_millis(200) {
            self.last_poll = now;
            self.draw();
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(now + Duration::from_millis(50)));
    }
}

impl Splash {
    fn draw(&mut self) {
        // Some compositors answer every present with another redraw request.
        // A 10 Hz splash is plenty and keeps a stalled compositor lightweight.
        if self.last_draw.elapsed() < Duration::from_millis(80) {
            return;
        }
        self.draw_now();
    }

    fn draw_now(&mut self) {
        let (Some(window), Some(surface)) = (self.window.as_ref(), self.surface.as_mut()) else {
            return;
        };
        let size = window.inner_size();
        let (Some(width), Some(height)) = (
            NonZeroU32::new(size.width.max(1)),
            NonZeroU32::new(size.height.max(1)),
        ) else {
            return;
        };
        if surface.resize(width, height).is_err() {
            return;
        }
        let Ok(mut buffer) = surface.buffer_mut() else {
            return;
        };
        let width = width.get() as usize;
        let height = height.get() as usize;
        draw_art(&mut buffer, width, height, self.image.as_ref());
        overlay(
            &mut buffer,
            width,
            height,
            self.started.elapsed().as_secs_f32(),
        );
        let _ = buffer.present();
        self.last_draw = Instant::now();
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let image = match image::open(&cli.image) {
        Ok(image) => Some(image.to_rgba8()),
        Err(err) => {
            eprintln!(
                "splash: {}: {err}; using fallback gradient",
                cli.image.display()
            );
            None
        }
    };
    let window_size = parse_size(&cli.size).unwrap_or((1280, 720));
    let event_loop = EventLoop::new().context("creating splash event loop")?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let done_file = cli.done_file.clone();
    let timeout = cli.timeout.max(1.0);
    // A watchdog is deliberately outside the event loop: softbuffer's
    // present path can block on a compositor that never gives a frame
    // callback, and a splash must never keep the game from opening.
    std::thread::spawn(move || {
        let started = Instant::now();
        loop {
            if done_file.as_ref().is_some_and(|path| path.is_file())
                || started.elapsed() >= Duration::from_secs_f32(timeout)
            {
                std::process::exit(0);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    let mut app = Splash {
        image,
        done_file: cli.done_file,
        deadline: Instant::now() + Duration::from_secs_f32(cli.timeout.max(1.0)),
        timeout: cli.timeout,
        started: Instant::now(),
        windowed: cli.windowed,
        window_size,
        window: None,
        surface: None,
        last_poll: Instant::now(),
        last_draw: Instant::now() - Duration::from_secs(1),
    };
    event_loop
        .run_app(&mut app)
        .context("running splash window")?;
    Ok(())
}

fn parse_size(text: &str) -> Option<(u32, u32)> {
    let (width, height) = text.split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}

/// Fill the window with a cover-cropped key-art frame. Nearest-neighbour is
/// deliberate: it is instant, and the source is already at display resolution.
fn draw_art(buffer: &mut [u32], width: usize, height: usize, image: Option<&RgbaImage>) {
    if let Some(image) = image {
        let (iw, ih) = image.dimensions();
        if iw > 0 && ih > 0 {
            let scale = (width as f32 / iw as f32).max(height as f32 / ih as f32);
            let sw = (width as f32 / scale) as u32;
            let sh = (height as f32 / scale) as u32;
            let sx = (iw - sw.min(iw)) / 2;
            let sy = (ih - sh.min(ih)) / 2;
            for y in 0..height {
                let src_y = sy + (y as f32 / height as f32 * sh as f32) as u32;
                let src_y = src_y.min(ih - 1);
                for x in 0..width {
                    let src_x = sx + (x as f32 / width as f32 * sw as f32) as u32;
                    let src_x = src_x.min(iw - 1);
                    let p = image.get_pixel(src_x, src_y);
                    buffer[y * width + x] = rgb(p[0], p[1], p[2]);
                }
            }
            return;
        }
    }
    // Fallback: a quiet OSRS-ish dusk gradient.
    for y in 0..height {
        let t = y as f32 / height.max(1) as f32;
        let r = (8.0 + 10.0 * (1.0 - t)) as u8;
        let g = (26.0 + 48.0 * (1.0 - t)) as u8;
        let b = (30.0 + 45.0 * (1.0 - t)) as u8;
        for x in 0..width {
            buffer[y * width + x] = rgb(r, g, b);
        }
    }
}

fn overlay(buffer: &mut [u32], width: usize, height: usize, elapsed: f32) {
    // Darken the top and bottom so the title stays readable over any frame.
    for y in 0..height {
        let t = y as f32 / height.max(1) as f32;
        let shade = if t < 0.34 {
            (0.62 - t * 1.6).max(0.0)
        } else if t > 0.74 {
            ((t - 0.74) * 2.4).min(0.72)
        } else {
            0.0
        };
        if shade <= 0.0 {
            continue;
        }
        let alpha = shade * 0.72;
        for x in 0..width {
            let p = buffer[y * width + x];
            let r = (((p >> 16) & 0xff) as f32 * (1.0 - alpha)) as u32;
            let g = (((p >> 8) & 0xff) as f32 * (1.0 - alpha)) as u32;
            let b = ((p & 0xff) as f32 * (1.0 - alpha)) as u32;
            buffer[y * width + x] = rgb(r as u8, g as u8, b as u8);
        }
    }

    let title_scale = (height as f32 / 105.0).round().clamp(4.0, 18.0) as usize;
    let title = "RIFT";
    let title_w = title.len() * 8 * title_scale;
    draw_text(
        buffer,
        width,
        height,
        title,
        (width.saturating_sub(title_w)) / 2,
        height / 18,
        title_scale,
        (236, 205, 118),
        true,
    );

    let subtitle_scale = (height as f32 / 260.0).round().clamp(2.0, 6.0) as usize;
    let subtitle = "MOBASCAPE";
    let subtitle_w = subtitle.len() * 8 * subtitle_scale;
    draw_text(
        buffer,
        width,
        height,
        subtitle,
        (width.saturating_sub(subtitle_w)) / 2,
        height / 18 + 8 * title_scale + 8,
        subtitle_scale,
        (198, 225, 208),
        true,
    );

    // A thin gold rule.
    let rule_y = height / 18 + 8 * title_scale + 20 + 8 * subtitle_scale;
    let rule_w = (width as f32 * 0.22) as usize;
    let rule_x = (width.saturating_sub(rule_w)) / 2;
    for x in rule_x..rule_x + rule_w {
        for y in rule_y..rule_y + 2 {
            if x < width && y < height {
                buffer[y * width + x] = rgb(188, 157, 82);
            }
        }
    }

    let dots = match (elapsed as u32) % 4 {
        0 => "",
        1 => ".",
        2 => "..",
        _ => "...",
    };
    let status = format!("STARTING{dots}");
    let status_scale = (height as f32 / 240.0).round().clamp(2.0, 6.0) as usize;
    let status_w = status.len() * 8 * status_scale;
    let status_y = height - height / 5;
    draw_text(
        buffer,
        width,
        height,
        &status,
        (width.saturating_sub(status_w)) / 2,
        status_y,
        status_scale,
        (218, 231, 220),
        true,
    );

    // A quiet progress bar that fills over the first twenty seconds, then
    // holds. It is motion, not a real progress claim.
    let bar_w = (width as f32 * 0.42) as usize;
    let bar_x = (width.saturating_sub(bar_w)) / 2;
    let bar_y = (status_y + 8 * status_scale + 18).min(height.saturating_sub(4));
    for x in bar_x..bar_x + bar_w {
        if x < width {
            buffer[bar_y * width + x] = rgb(30, 48, 42);
        }
    }
    let fill = ((elapsed / 20.0).clamp(0.0, 1.0) * bar_w as f32) as usize;
    for x in bar_x..bar_x + fill {
        if x < width {
            for y in bar_y..(bar_y + 2).min(height) {
                buffer[y * width + x] = rgb(113, 226, 147);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    buffer: &mut [u32],
    width: usize,
    height: usize,
    text: &str,
    x: usize,
    y: usize,
    scale: usize,
    color: (u8, u8, u8),
    shadow: bool,
) {
    let mut cursor = x;
    for ch in text.chars() {
        if ch == ' ' {
            cursor += 8 * scale;
            continue;
        }
        if let Some(glyph) = BASIC_FONTS.get(ch) {
            for (row, bits) in glyph.iter().enumerate() {
                for col in 0..8 {
                    if bits & (1 << col) == 0 {
                        continue;
                    }
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let px = cursor + col * scale + sx;
                            let py = y + row * scale + sy;
                            if px >= width || py >= height {
                                continue;
                            }
                            if shadow && px + scale < width && py + scale < height {
                                buffer[(py + scale) * width + px + scale] = rgb(0, 0, 0);
                            }
                            buffer[py * width + px] = rgb(color.0, color.1, color.2);
                        }
                    }
                }
            }
        }
        cursor += 8 * scale;
    }
}

fn rgb(r: u8, g: u8, b: u8) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splash_size_parser_accepts_the_cli_form() {
        assert_eq!(parse_size("1280x720"), Some((1280, 720)));
        assert_eq!(parse_size("bad"), None);
    }

    #[test]
    fn fallback_gradient_fills_the_buffer() {
        let mut pixels = vec![0u32; 16 * 8];
        draw_art(&mut pixels, 16, 8, None);
        assert!(pixels.iter().all(|pixel| *pixel != 0));
    }

    #[test]
    fn title_draws_inside_the_frame() {
        let mut pixels = vec![0u32; 320 * 180];
        overlay(&mut pixels, 320, 180, 0.0);
        assert!(pixels.iter().any(|pixel| *pixel != 0));
    }
}
