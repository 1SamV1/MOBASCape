use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context, Result};
use glam::{Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;
use winit::window::Window;

use crate::animated::SceneLight;
use crate::gpu_timing::{self, GpuTimer};
use crate::grass_textures::GrassTextures;
use crate::hud::UiVertex;
use crate::model_textures::ModelTextures;
use crate::scene::{Atmosphere, HeightGrid, MeshData, SceneData, SceneVertex, srgb_to_linear};
use crate::terrain_textures::TerrainTextures;
use crate::ui_assets::UiAtlas;
use crate::ui_pass::UiPass;

/// The bloom chain's fixed working size. The glow is deliberately soft, so
/// 320x180 (16.7% of 1920x1008, 25% of 1280x720) cuts the three full-screen
/// bloom passes by ~75% without a visible change at the default bloom weight.
/// The post pass's grade parameters (post.wgsl `PostParams`).
#[repr(C)]
#[derive(Copy, Clone, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct PostUniform {
    /// x: death grade 0..1 (grey, flat, darker edges); y: low-health danger
    /// 0..1, already pulsed; zw unused.
    grade: [f32; 4],
}

/// Seconds for the world to drain to grey after the player dies, and to
/// come back on respawn (quicker, so the fight is readable at once).
const DEATH_FADE_IN: f32 = 0.6;
const DEATH_FADE_OUT: f32 = 0.25;
/// Health fraction where the danger vignette starts, and how strongly it
/// brightens as health falls to zero.
const DANGER_AT: f32 = 0.25;
const DANGER_PULSE: f32 = 6.5;
const DANGER_FADE: f32 = 4.0;

/// Step the death grade towards 1 while dead and 0 while alive.
pub fn ease_death_grade(current: f32, dead: bool, dt: f32) -> f32 {
    if dead {
        (current + dt / DEATH_FADE_IN).min(1.0)
    } else {
        (current - dt / DEATH_FADE_OUT).max(0.0)
    }
}

/// Danger 0..1 from the player's health fraction: nothing above
/// [`DANGER_AT`], rising to 1 at death's door.
pub fn danger_from_health(health_fraction: f32) -> f32 {
    ((DANGER_AT - health_fraction) / DANGER_AT).clamp(0.0, 1.0)
}

/// Ease the danger level towards `target` over roughly a quarter second, so
/// a sudden low-health hit is felt without flickering on chip damage.
pub fn ease_danger(current: f32, target: f32, dt: f32) -> f32 {
    current + (target - current).clamp(-dt * DANGER_FADE, dt * DANGER_FADE)
}

/// Bright-pass target size; the mip chain (crate::bloom_chain) halves it
/// five times below this.
const BLOOM_SIZE: (u32, u32) = (640, 360);

#[repr(C)]
#[derive(Copy, Clone, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuLight {
    position: [f32; 4],
    color: [f32; 4],
    params: [f32; 4],
}

/// Edge of the team vision texture in tiles (maps are far smaller).
const VISION_TEXTURE: u32 = 512;

/// Pack a row-major `width` x `height` seen grid into a `size` x `size` R8
/// texture (255 = seen). Tiles past the texture edge are dropped.
fn vision_texels(width: usize, height: usize, seen: &[bool], size: usize) -> Vec<u8> {
    let mut texels = vec![0u8; size * size];
    for y in 0..height.min(size) {
        for x in 0..width.min(size) {
            if seen.get(y * width + x).copied().unwrap_or(false) {
                texels[y * size + x] = 255;
            }
        }
    }
    texels
}

#[cfg(test)]
mod vision_tests {
    use super::vision_texels;

    #[test]
    fn the_seen_grid_lands_row_by_row_in_the_texture() {
        // 3 x 2 grid: seen at (2, 0) and (0, 1).
        let seen = [false, false, true, true, false, false];
        let texels = vision_texels(3, 2, &seen, 4);
        assert_eq!(texels.len(), 16);
        assert_eq!(texels[2], 255);
        assert_eq!(texels[4], 255, "row 1 starts at the texture's row stride");
        assert_eq!(texels.iter().filter(|&&t| t == 255).count(), 2);
    }

    #[test]
    fn grids_larger_than_the_texture_are_clipped() {
        let texels = vision_texels(5, 5, &[true; 25], 2);
        assert_eq!(texels, vec![255; 4]);
    }
}

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct SceneGlobals {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    ambient_sky: [f32; 4],
    ambient_ground: [f32; 4],
    fog_color: [f32; 4],
    fog_params: [f32; 4],
    sky_top: [f32; 4],
    sky_horizon: [f32; 4],
    sun_screen: [f32; 4],
    light_view_proj: [[f32; 4]; 4],
    shadow_params: [f32; 4],
    tuning: [f32; 4],
    /// xyz = hero position, w = vision radius in world units.
    vision: [f32; 4],
    /// Team vision texture mapping: x, z of the grid's world origin, 1 /
    /// texture width in world units, and w = 1 when the grid is in use.
    vision_grid: [f32; 4],
    /// `data/lighting.json`: terrain ambient, unit ambient, sun, shadow floor.
    light_params: [f32; 4],
    /// Unseen ground: tint rgb, kept saturation.
    fog_hidden: [f32; 4],
    /// Grass: saturation, brightness, mottle.
    grass_params: [f32; 4],
    lights: [GpuLight; 16],
    light_count: [u32; 4],
}

impl SceneGlobals {
    fn from_atmosphere(atmosphere: &Atmosphere) -> Self {
        let color = |v: [f32; 3]| {
            [
                srgb_to_linear(v[0]),
                srgb_to_linear(v[1]),
                srgb_to_linear(v[2]),
                1.0,
            ]
        };
        let sun = Vec3::from_array(atmosphere.sun_dir).normalize_or_zero();
        Self {
            view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            camera_pos: [0.0; 4],
            sun_dir: [sun.x, sun.y, sun.z, 0.0],
            sun_color: color(atmosphere.sun_color),
            ambient_sky: color(atmosphere.ambient_sky),
            ambient_ground: color(atmosphere.ambient_ground),
            fog_color: color(atmosphere.fog_color),
            fog_params: [
                atmosphere.fog_density,
                1.0 / atmosphere.fog_height.max(1.0),
                atmosphere.fog_height,
                atmosphere.ground_fog,
            ],
            sky_top: color(atmosphere.sky_top),
            sky_horizon: color(atmosphere.sky_horizon),
            sun_screen: [0.0; 4],
            light_view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            shadow_params: [1.0 / SHADOW_MAP_SIZE as f32, 0.0032, 0.0, 0.0],
            tuning: [1.0, 4.0, 0.0, 0.0],
            vision: [0.0, 0.0, 0.0, 1500.0],
            vision_grid: [0.0; 4],
            light_params: crate::lighting::Lighting::default().uniforms()[0],
            fog_hidden: crate::lighting::Lighting::default().uniforms()[1],
            grass_params: crate::lighting::Lighting::default().uniforms()[2],
            lights: [GpuLight::default(); 16],
            light_count: [0; 4],
        }
    }
}

/// Sun shadow map edge in texels. It spans 120 tiles round the camera, so
/// 2048 gives about seven world units a texel; the soft disk filter
/// (`shadow_softness`) then blurs the edge without losing the shapes.
const SHADOW_MAP_SIZE: u32 = 2048;

pub struct Camera {
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    /// Cosmetic hit-shake offset, added to the focus point for view/picking.
    pub shake: Vec3,
}

impl Camera {
    pub fn new(target: Vec3) -> Self {
        Self {
            target,
            // Straight north-up view: the minimap treats small z as north, so
            // the camera must look down -Z with no yaw for the screen and the
            // minimap viewport to agree on what "forward" means.
            yaw: 0.0,
            // Close to the reference clip: roughly 54 degrees above the
            // horizon, with the hero about two tiles tall on screen.
            pitch: 0.95,
            distance: 3200.0,
            shake: Vec3::ZERO,
        }
    }

    /// Camera focus including the cosmetic hit shake.
    pub fn focus(&self) -> Vec3 {
        self.target + self.shake
    }

    pub fn eye(&self) -> Vec3 {
        self.focus()
            + Vec3::new(
                self.distance * self.pitch.cos() * self.yaw.sin(),
                self.distance * self.pitch.sin(),
                self.distance * self.pitch.cos() * self.yaw.cos(),
            )
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let view = Mat4::look_at_rh(self.eye(), self.focus(), Vec3::Y);
        Self::projection(aspect) * view
    }

    /// The perspective projection alone (screen-space passes rebuild view
    /// positions from depth with its inverse).
    pub fn projection(aspect: f32) -> Mat4 {
        Mat4::perspective_rh(50f32.to_radians(), aspect, 8.0, 60_000.0)
    }
}

fn directional_shadow_matrix(center: Vec3, sun_dir: Vec3, extent: f32) -> Mat4 {
    let up = if sun_dir.dot(Vec3::Y).abs() > 0.99 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let view = Mat4::look_at_rh(center + sun_dir * 20_000.0, center, up);
    let proj = Mat4::orthographic_rh(-extent, extent, -extent, extent, 1.0, 40_000.0);
    proj * view
}

struct GpuMesh {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
}

impl GpuMesh {
    fn upload(device: &wgpu::Device, mesh: &MeshData, label: &str) -> Self {
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label} vertices")),
            contents: bytemuck::cast_slice(&mesh.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label} indices")),
            contents: bytemuck::cast_slice(&mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            vertex_buffer,
            index_buffer,
            index_count: mesh.indices.len() as u32,
        }
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.index_count == 0 {
            return;
        }
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..1);
    }
}

/// A world-space AABB chunk of a static mesh. Large triangles that span
/// multiple chunks (the distant backdrop) live in an always-visible bucket.
struct MeshChunk {
    mesh: GpuMesh,
    min: Vec3,
    max: Vec3,
    always: bool,
}

struct ChunkedMesh {
    chunks: Vec<MeshChunk>,
}

impl ChunkedMesh {
    fn upload(device: &wgpu::Device, mesh: &MeshData, chunk_size: f32, label: &str) -> Self {
        let mut buckets: HashMap<(i32, i32), MeshData> = HashMap::new();
        let mut always = MeshData::new();

        for triangle in mesh.indices.chunks_exact(3) {
            let a = mesh.vertices[triangle[0] as usize];
            let b = mesh.vertices[triangle[1] as usize];
            let c = mesh.vertices[triangle[2] as usize];
            let pa = Vec3::from_array(a.position);
            let pb = Vec3::from_array(b.position);
            let pc = Vec3::from_array(c.position);
            let centroid = (pa + pb + pc) / 3.0;
            let min = pa.min(pb).min(pc);
            let max = pa.max(pb).max(pc);
            let extent = max - min;
            if extent.x > chunk_size * 2.0
                || extent.z > chunk_size * 2.0
                || extent.y > chunk_size * 8.0
            {
                always.push_triangle(a, b, c);
                continue;
            }
            let key = (
                (centroid.x / chunk_size).floor() as i32,
                (centroid.z / chunk_size).floor() as i32,
            );
            buckets.entry(key).or_default().push_triangle(a, b, c);
        }

        let mut chunks = Vec::with_capacity(buckets.len() + 1);
        for (key, bucket) in buckets {
            let (min, max) = mesh_bounds(&bucket);
            chunks.push(MeshChunk {
                mesh: GpuMesh::upload(device, &bucket, &format!("{label} chunk {key:?}")),
                min,
                max,
                always: false,
            });
        }
        if !always.indices.is_empty() {
            let (min, max) = mesh_bounds(&always);
            chunks.push(MeshChunk {
                mesh: GpuMesh::upload(device, &always, &format!("{label} overlay")),
                min,
                max,
                always: true,
            });
        }
        tracing::info!(
            "{label}: {} chunks, {} triangles",
            chunks.len(),
            mesh.indices.len() / 3
        );
        Self { chunks }
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, frustum: &Frustum) {
        for chunk in &self.chunks {
            if chunk.always || frustum.intersects_aabb(chunk.min, chunk.max) {
                chunk.mesh.draw(pass);
            }
        }
    }

    fn draw_within(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        frustum: &Frustum,
        eye: Vec3,
        max_distance: f32,
    ) {
        for chunk in &self.chunks {
            if chunk.always
                || (frustum.intersects_aabb(chunk.min, chunk.max)
                    && chunk_within(chunk.min, chunk.max, eye, max_distance))
            {
                chunk.mesh.draw(pass);
            }
        }
    }
}

fn chunk_within(min: Vec3, max: Vec3, eye: Vec3, max_distance: f32) -> bool {
    let center = (min + max) * 0.5;
    let radius = (max - min).length() * 0.5;
    center.distance(eye) - radius <= max_distance
}

fn mesh_bounds(mesh: &MeshData) -> (Vec3, Vec3) {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for vertex in &mesh.vertices {
        let p = Vec3::from_array(vertex.position);
        min = min.min(p);
        max = max.max(p);
    }
    (min, max)
}

/// Six view-frustum planes extracted from a WebGPU (0..1 depth) view-projection.
struct Frustum {
    planes: [Vec4; 6],
}

impl Frustum {
    fn from_view_proj(view_proj: Mat4) -> Self {
        let r0 = view_proj.row(0);
        let r1 = view_proj.row(1);
        let r2 = view_proj.row(2);
        let r3 = view_proj.row(3);
        Self {
            planes: [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2].map(normalize_plane),
        }
    }

    fn intersects_aabb(&self, min: Vec3, max: Vec3) -> bool {
        for plane in &self.planes {
            let p = Vec3::new(
                if plane.x >= 0.0 { max.x } else { min.x },
                if plane.y >= 0.0 { max.y } else { min.y },
                if plane.z >= 0.0 { max.z } else { min.z },
            );
            if plane.x * p.x + plane.y * p.y + plane.z * p.z + plane.w < 0.0 {
                return false;
            }
        }
        true
    }
}

fn normalize_plane(plane: Vec4) -> Vec4 {
    let normal = Vec3::new(plane.x, plane.y, plane.z);
    let length = normal.length();
    if length <= 1e-6 {
        plane
    } else {
        plane / length
    }
}

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    scene_pipeline: wgpu::RenderPipeline,
    water_pipeline: wgpu::RenderPipeline,
    /// Additive combat effects (`fx.rs`): depth tested, no depth writes.
    fx_pipeline: wgpu::RenderPipeline,
    /// Kept so `reload_scene_shader` can rebuild the scene pipelines.
    scene_pipeline_layout: wgpu::PipelineLayout,
    scene_format: wgpu::TextureFormat,
    /// Dev hot reload: when set, `poll_shader_reload` watches this file.
    shader_watch: Option<(std::path::PathBuf, Option<std::time::SystemTime>)>,
    /// Number of dev screenshots written so far.
    screenshots_written: u32,
    hud_pipeline: wgpu::RenderPipeline,
    hud_bind_group: wgpu::BindGroup,
    ui_texture: wgpu::Texture,
    /// Team line-of-sight grid sampled by the world shader.
    vision_texture: wgpu::Texture,
    _ui_sampler: wgpu::Sampler,
    _terrain_texture: wgpu::Texture,
    _terrain_sampler: wgpu::Sampler,
    _model_texture: wgpu::Texture,
    _model_sampler: wgpu::Sampler,
    post_pipeline: wgpu::RenderPipeline,
    post_no_fxaa_pipeline: wgpu::RenderPipeline,
    post_bind_group: wgpu::BindGroup,
    post_uniform: wgpu::Buffer,
    /// How far the world is graded to grey for the dead player, 0..1.
    death_grade: f32,
    /// Smoothed low-health danger, 0..1, before the heartbeat pulse.
    danger: f32,
    /// Seconds spent in danger, driving the heartbeat pulse.
    danger_clock: f32,
    post_bind_group_layout: wgpu::BindGroupLayout,
    _post_sampler: wgpu::Sampler,
    ssao: crate::ssao::Ssao,
    scene_color_view: wgpu::TextureView,
    _scene_color_texture: wgpu::Texture,
    scene_msaa_view: wgpu::TextureView,
    _scene_msaa_texture: wgpu::Texture,
    msaa_samples: u32,
    bloom_bright_pipeline: wgpu::RenderPipeline,
    bloom_bright_bind_group_layout: wgpu::BindGroupLayout,
    bloom_bright_bind_group: wgpu::BindGroup,
    _bloom_sampler: wgpu::Sampler,
    _bloom_half_texture: wgpu::Texture,
    bloom_half_view: wgpu::TextureView,
    _bloom_final_texture: wgpu::Texture,
    bloom_final_view: wgpu::TextureView,
    bloom_chain: crate::bloom_chain::BloomChain,
    sky_pipeline: wgpu::RenderPipeline,
    blob_pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    shadow_bind_group: wgpu::BindGroup,
    scene_buffer: wgpu::Buffer,
    scene_globals: SceneGlobals,
    /// The map's authored late-afternoon atmosphere, the day-cycle anchor.
    base_atmosphere: Atmosphere,
    /// Post-pass rain overlay: intensity 0..1 and a scrolling clock.
    rain_intensity: f32,
    rain_time: f32,
    _shadow_texture: wgpu::Texture,
    shadow_view: wgpu::TextureView,
    shadow_mode: u32,
    shadow_tick: u32,
    /// Dev-only screenshot request: path plus the number of frames still to
    /// draw before the surface is copied back to the CPU.
    screenshot: Option<(std::path::PathBuf, u32)>,
    depth_view: wgpu::TextureView,
    terrain: ChunkedMesh,
    models: ChunkedMesh,
    water: ChunkedMesh,
    static_shadows: ChunkedMesh,
    static_casters: ChunkedMesh,
    caster_vertex_buffer: wgpu::Buffer,
    caster_index_buffer: wgpu::Buffer,
    caster_vertex_capacity: usize,
    caster_index_capacity: usize,
    caster_index_count: u32,
    dynamic_vertex_buffer: wgpu::Buffer,
    dynamic_index_buffer: wgpu::Buffer,
    dynamic_vertex_capacity: usize,
    dynamic_index_capacity: usize,
    dynamic_index_count: u32,
    fx_vertex_buffer: wgpu::Buffer,
    fx_index_buffer: wgpu::Buffer,
    fx_vertex_capacity: usize,
    fx_index_capacity: usize,
    fx_index_count: u32,
    shadow_vertex_buffer: wgpu::Buffer,
    shadow_index_buffer: wgpu::Buffer,
    shadow_vertex_capacity: usize,
    shadow_index_capacity: usize,
    shadow_index_count: u32,
    hud_vertex_buffer: wgpu::Buffer,
    hud_index_buffer: wgpu::Buffer,
    hud_vertex_capacity: usize,
    hud_index_capacity: usize,
    hud_index_count: u32,
    /// The interface's own pass, drawn after the HUD; none until it is
    /// given an atlas.
    ui: Option<UiPass>,
    /// Per-pass GPU timings, when the adapter and the caller allow them.
    gpu_timer: Option<GpuTimer>,
    pub camera: Camera,
    pub size: (u32, u32),
    /// The scene is rendered at this fraction of the window; post and HUD stay
    /// native. Values below 1 trade a little softness for fill-rate headroom.
    pub render_scale: f32,
    pub render_scale_auto: bool,
    pub render_size: (u32, u32),
    pub draw_distance: f32,
}

impl Renderer {
    #[allow(clippy::too_many_arguments)]
    pub async fn new(
        window: Arc<Window>,
        scene: &SceneData,
        initial_camera: Camera,
        present_mode: wgpu::PresentMode,
        msaa_samples: u32,
        chunk_tiles: u32,
        render_scale: f32,
        render_scale_auto: bool,
        draw_distance: f32,
        model_textures: ModelTextures,
        terrain_textures: TerrainTextures,
        grass_textures: GrassTextures,
        ui_atlas: Arc<UiAtlas>,
        gpu_timing: bool,
    ) -> Result<Self> {
        let msaa_samples = if msaa_samples >= 4 { 4 } else { 1 };
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);
        // The window's inner size (not the requested size, which can include
        // decorations) decides the auto scale.
        let render_scale = if render_scale_auto {
            auto_render_scale(width, height)
        } else {
            render_scale.clamp(0.5, 1.0)
        };
        let render_size = scaled_extent(width, height, render_scale);

        let instance = wgpu::Instance::default();
        let surface = instance
            .create_surface(window.clone())
            .context("creating wgpu surface")?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .context("requesting adapter")?;

        let timestamp_query =
            gpu_timing && adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let mut required_features = wgpu::Features::empty();
        if timestamp_query {
            required_features |= wgpu::Features::TIMESTAMP_QUERY;
        }
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("rift device"),
                required_features,
                required_limits: wgpu::Limits::default(),
                experimental_features: wgpu::ExperimentalFeatures::default(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
            })
            .await
            .context("requesting device")?;

        let gpu_timer = if timestamp_query {
            tracing::info!(
                "gpu timing: timestamp queries on, sampling every {} frames",
                gpu_timing::SAMPLE_FRAMES
            );
            Some(GpuTimer::new(&device, &queue))
        } else {
            if gpu_timing {
                tracing::warn!("gpu timing: this adapter has no TIMESTAMP_QUERY support");
            }
            None
        };

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let present_mode = if caps.present_modes.contains(&present_mode) {
            present_mode
        } else {
            wgpu::PresentMode::Fifo
        };

        let scene_format = wgpu::TextureFormat::Rgba16Float;

        let config = wgpu::SurfaceConfiguration {
            // COPY_SRC is only used by the dev screenshot path, but the usage
            // must be declared when the surface is configured.
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width,
            height,
            present_mode,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let scene_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rift scene shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("scene.wgsl").into()),
        });
        let ui_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rift ui shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("ui.wgsl").into()),
        });
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rift post shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("post.wgsl").into()),
        });
        let bloom_bright_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rift bloom bright shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("bloom_bright.wgsl").into()),
        });
        let sky_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rift sky shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("sky.wgsl").into()),
        });
        let blob_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rift blob shadow shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("blob.wgsl").into()),
        });
        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rift sun shadow shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shadow.wgsl").into()),
        });

        let terrain_texture = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("terrain texture array"),
                size: wgpu::Extent3d {
                    width: terrain_textures.width,
                    height: terrain_textures.height,
                    depth_or_array_layers: terrain_textures.layers,
                },
                mip_level_count: terrain_textures.mip_levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &terrain_textures.pixels,
        );
        let terrain_view = terrain_texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let terrain_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("terrain sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            // Scraped OSRS ground sprites are pixel art; nearest sampling
            // keeps the blades crisp instead of smearing them into a wash.
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        let grass_texture = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("grass texture array"),
                size: wgpu::Extent3d {
                    width: grass_textures.width,
                    height: grass_textures.height,
                    depth_or_array_layers: grass_textures.layers,
                },
                mip_level_count: grass_textures.mip_levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &grass_textures.pixels,
        );
        let grass_view = grass_texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });

        let model_texture = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("model texture array"),
                size: wgpu::Extent3d {
                    width: model_textures.width,
                    height: model_textures.height,
                    depth_or_array_layers: model_textures.layers,
                },
                mip_level_count: model_textures.mip_levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &model_textures.pixels,
        );
        let model_view = model_texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let model_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("model sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let base_atmosphere = scene.atmosphere.clone();
        let scene_globals = SceneGlobals::from_atmosphere(&scene.atmosphere);
        let scene_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene globals uniform"),
            size: std::mem::size_of::<SceneGlobals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&scene_buffer, 0, bytemuck::bytes_of(&scene_globals));

        let shadow_size = SHADOW_MAP_SIZE;
        let shadow_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sun shadow map"),
            size: wgpu::Extent3d {
                width: shadow_size,
                height: shadow_size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sun shadow sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene globals layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 8,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 9,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        // The team's line of sight, one texel per tile, starting fully seen.
        let vision_texture = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("team vision grid"),
                size: wgpu::Extent3d {
                    width: VISION_TEXTURE,
                    height: VISION_TEXTURE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &vec![255u8; (VISION_TEXTURE * VISION_TEXTURE) as usize],
        );
        let vision_view = vision_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let vision_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("team vision sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene globals bind group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: scene_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&terrain_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&terrain_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&model_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(&model_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(&grass_view),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::TextureView(&vision_view),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: wgpu::BindingResource::Sampler(&vision_sampler),
                },
            ],
        });

        let ui_texture = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("ui atlas"),
                size: wgpu::Extent3d {
                    width: ui_atlas.width,
                    height: ui_atlas.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                // COPY_DST lets the hero spotlight stream frames into its
                // reserved atlas slot.
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &ui_atlas.pixels,
        );
        let ui_view = ui_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let ui_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ui sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let hud_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ui texture layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
        let hud_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ui texture bind group"),
            layout: &hud_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&ui_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&ui_sampler),
                },
            ],
        });

        let scene_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("scene pipeline layout"),
                bind_group_layouts: &[Some(&bind_group_layout)],
                immediate_size: 0,
            });
        let shadow_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("shadow globals layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow globals bind group"),
            layout: &shadow_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: scene_buffer.as_entire_binding(),
            }],
        });
        let shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("shadow pipeline layout"),
                bind_group_layouts: &[Some(&shadow_bind_group_layout)],
                immediate_size: 0,
            });
        let hud_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ui pipeline layout"),
            bind_group_layouts: &[Some(&hud_bind_group_layout)],
            immediate_size: 0,
        });

        const SCENE_ATTRS: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
            0 => Float32x3,
            1 => Float32x3,
            2 => Float32x4,
            3 => Float32x2,
            4 => Float32,
            5 => Uint32,
            6 => Uint32
        ];
        const HUD_ATTRS: [wgpu::VertexAttribute; 3] =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4];

        let (scene_pipeline, water_pipeline, fx_pipeline) = build_scene_pipelines(
            &device,
            &scene_pipeline_layout,
            &scene_shader,
            scene_format,
            msaa_samples,
        );

        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sun shadow pipeline"),
            layout: Some(&shadow_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shadow_shader,
                entry_point: Some("vs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<SceneVertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &SCENE_ATTRS,
                })],
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 2.0,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let hud_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hud pipeline"),
            layout: Some(&hud_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &ui_shader,
                entry_point: Some("vs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<UiVertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &HUD_ATTRS,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &ui_shader,
                entry_point: Some("fs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sky pipeline"),
            layout: Some(&scene_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &sky_shader,
                entry_point: Some("vs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &sky_shader,
                entry_point: Some("fs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: scene_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: msaa_samples,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });

        let blob_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blob shadow pipeline"),
            layout: Some(&scene_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &blob_shader,
                entry_point: Some("vs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<SceneVertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &SCENE_ATTRS,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &blob_shader,
                entry_point: Some("fs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: scene_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState {
                    constant: -2,
                    slope_scale: -1.0,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState {
                count: msaa_samples,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });

        let post_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("post scene layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    // Ambient occlusion multiplier (crate::ssao).
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    // Grade parameters (PostUniform): the death grade.
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });
        let post_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post pipeline layout"),
            bind_group_layouts: &[Some(&post_bind_group_layout)],
            immediate_size: 0,
        });
        let post_pipeline = create_fullscreen_pipeline(
            &device,
            &post_shader,
            &post_pipeline_layout,
            format,
            "post pipeline",
            "fs",
        );
        let post_no_fxaa_pipeline = create_fullscreen_pipeline(
            &device,
            &post_shader,
            &post_pipeline_layout,
            format,
            "post no-fxaa pipeline",
            "fs_no_fxaa",
        );

        let bloom_bright_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("bloom bright layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
        let bloom_bright_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("bloom bright pipeline layout"),
                bind_group_layouts: &[Some(&bloom_bright_bind_group_layout)],
                immediate_size: 0,
            });
        let bloom_bright_pipeline = create_fullscreen_pipeline(
            &device,
            &bloom_bright_shader,
            &bloom_bright_pipeline_layout,
            wgpu::TextureFormat::Rgba16Float,
            "bloom bright pipeline",
            "fs",
        );

        let post_sampler = create_post_sampler(&device);
        let bloom_sampler = create_post_sampler(&device);
        let (scene_color_texture, scene_color_view) =
            create_hdr_target(&device, render_size.0, render_size.1, "hdr scene");
        let (scene_msaa_texture, scene_msaa_view) = create_msaa_target(
            &device,
            render_size.0,
            render_size.1,
            msaa_samples,
            "hdr scene msaa",
        );
        let (bloom_half_texture, bloom_half_view) =
            create_hdr_target(&device, BLOOM_SIZE.0, BLOOM_SIZE.1, "bloom half");
        let (bloom_final_texture, bloom_final_view) =
            create_hdr_target(&device, BLOOM_SIZE.0, BLOOM_SIZE.1, "bloom final");

        let bloom_bright_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bloom bright bind group"),
            layout: &bloom_bright_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&scene_color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&bloom_sampler),
                },
            ],
        });
        let bloom_chain = crate::bloom_chain::BloomChain::new(
            &device,
            &bloom_half_view,
            BLOOM_SIZE,
            &bloom_sampler,
        );
        let depth_view = create_depth_view(&device, render_size.0, render_size.1, msaa_samples);
        let ssao = crate::ssao::Ssao::new(
            &device,
            &depth_view,
            msaa_samples > 1,
            render_size,
            crate::lighting::Lighting::default().ssao(),
        );
        let post_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("post uniform"),
            contents: bytemuck::bytes_of(&PostUniform::default()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let post_bind_group = create_post_bind_group(
            &device,
            &post_bind_group_layout,
            &scene_color_view,
            &bloom_final_view,
            ssao.output_view(),
            &post_sampler,
            &post_uniform,
        );

        let chunk_size = chunk_tiles.max(4) as f32 * 128.0;
        let terrain = ChunkedMesh::upload(&device, &scene.terrain, chunk_size, "terrain");
        let models = ChunkedMesh::upload(&device, &scene.models, chunk_size, "models");
        let water = ChunkedMesh::upload(&device, &scene.water, chunk_size, "water");
        let static_shadows =
            ChunkedMesh::upload(&device, &scene.shadows, chunk_size, "static shadows");
        let static_casters =
            ChunkedMesh::upload(&device, &scene.shadow_casters, chunk_size, "static casters");

        let dynamic_vertex_capacity = 1024;
        let dynamic_index_capacity = 3072;
        let dynamic_vertex_buffer = create_dynamic_buffer(
            &device,
            "dynamic vertices",
            dynamic_vertex_capacity * std::mem::size_of::<SceneVertex>(),
            wgpu::BufferUsages::VERTEX,
        );
        let dynamic_index_buffer = create_dynamic_buffer(
            &device,
            "dynamic indices",
            dynamic_index_capacity * std::mem::size_of::<u32>(),
            wgpu::BufferUsages::INDEX,
        );

        let fx_vertex_capacity = 4096;
        let fx_index_capacity = 8192;
        let fx_vertex_buffer = create_dynamic_buffer(
            &device,
            "fx vertices",
            fx_vertex_capacity * std::mem::size_of::<SceneVertex>(),
            wgpu::BufferUsages::VERTEX,
        );
        let fx_index_buffer = create_dynamic_buffer(
            &device,
            "fx indices",
            fx_index_capacity * std::mem::size_of::<u32>(),
            wgpu::BufferUsages::INDEX,
        );

        let caster_vertex_capacity = 1024;
        let caster_index_capacity = 3072;
        let caster_vertex_buffer = create_dynamic_buffer(
            &device,
            "caster vertices",
            caster_vertex_capacity * std::mem::size_of::<SceneVertex>(),
            wgpu::BufferUsages::VERTEX,
        );
        let caster_index_buffer = create_dynamic_buffer(
            &device,
            "caster indices",
            caster_index_capacity * std::mem::size_of::<u32>(),
            wgpu::BufferUsages::INDEX,
        );

        let shadow_vertex_capacity = 1024;
        let shadow_index_capacity = 1536;
        let shadow_vertex_buffer = create_dynamic_buffer(
            &device,
            "shadow vertices",
            shadow_vertex_capacity * std::mem::size_of::<SceneVertex>(),
            wgpu::BufferUsages::VERTEX,
        );
        let shadow_index_buffer = create_dynamic_buffer(
            &device,
            "shadow indices",
            shadow_index_capacity * std::mem::size_of::<u32>(),
            wgpu::BufferUsages::INDEX,
        );

        let hud_vertex_capacity = 1024;
        let hud_index_capacity = 3072;
        let hud_vertex_buffer = create_dynamic_buffer(
            &device,
            "hud vertices",
            hud_vertex_capacity * std::mem::size_of::<UiVertex>(),
            wgpu::BufferUsages::VERTEX,
        );
        let hud_index_buffer = create_dynamic_buffer(
            &device,
            "hud indices",
            hud_index_capacity * std::mem::size_of::<u32>(),
            wgpu::BufferUsages::INDEX,
        );

        let mut renderer = Self {
            surface,
            device,
            queue,
            config,
            scene_pipeline,
            water_pipeline,
            fx_pipeline,
            scene_pipeline_layout,
            scene_format,
            shader_watch: None,
            screenshots_written: 0,
            hud_pipeline,
            hud_bind_group,
            ui_texture,
            vision_texture,
            _ui_sampler: ui_sampler,
            _terrain_texture: terrain_texture,
            _terrain_sampler: terrain_sampler,
            _model_texture: model_texture,
            _model_sampler: model_sampler,
            post_pipeline,
            post_no_fxaa_pipeline,
            post_bind_group,
            post_uniform,
            death_grade: 0.0,
            danger: 0.0,
            danger_clock: 0.0,
            post_bind_group_layout,
            _post_sampler: post_sampler,
            ssao,
            scene_color_view,
            _scene_color_texture: scene_color_texture,
            scene_msaa_view,
            _scene_msaa_texture: scene_msaa_texture,
            msaa_samples,
            bloom_bright_pipeline,
            bloom_bright_bind_group_layout,
            bloom_bright_bind_group,
            _bloom_sampler: bloom_sampler,
            _bloom_half_texture: bloom_half_texture,
            bloom_half_view,
            _bloom_final_texture: bloom_final_texture,
            bloom_final_view,
            bloom_chain,
            sky_pipeline,
            blob_pipeline,
            shadow_pipeline,
            bind_group,
            shadow_bind_group,
            scene_buffer,
            scene_globals,
            base_atmosphere,
            rain_intensity: 0.0,
            rain_time: 0.0,
            _shadow_texture: shadow_texture,
            shadow_view,
            shadow_mode: 2,
            shadow_tick: 0,
            screenshot: None,
            depth_view,
            terrain,
            models,
            water,
            static_shadows,
            static_casters,
            caster_vertex_buffer,
            caster_index_buffer,
            caster_vertex_capacity,
            caster_index_capacity,
            caster_index_count: 0,
            dynamic_vertex_buffer,
            dynamic_index_buffer,
            dynamic_vertex_capacity,
            dynamic_index_capacity,
            dynamic_index_count: 0,
            fx_vertex_buffer,
            fx_index_buffer,
            fx_vertex_capacity,
            fx_index_capacity,
            fx_index_count: 0,
            shadow_vertex_buffer,
            shadow_index_buffer,
            shadow_vertex_capacity,
            shadow_index_capacity,
            shadow_index_count: 0,
            hud_vertex_buffer,
            hud_index_buffer,
            hud_vertex_capacity,
            hud_index_capacity,
            hud_index_count: 0,
            ui: None,
            gpu_timer,
            camera: initial_camera,
            size: (width, height),
            render_scale,
            render_scale_auto,
            render_size,
            draw_distance: draw_distance.max(4_000.0),
        };
        renderer.update_camera();

        Ok(renderer)
    }

    /// Ask the renderer to write the next presented frame to `path` after a
    /// warm-up of `delay_frames` frames. Used by the visual-parity workflow;
    /// it has no effect on normal gameplay.
    pub fn request_screenshot(&mut self, path: std::path::PathBuf, delay_frames: u32) {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            if let Err(err) = std::fs::create_dir_all(parent) {
                tracing::warn!("screenshot: cannot create {}: {err}", parent.display());
            }
        }
        self.screenshot = Some((path, delay_frames));
    }

    /// Whether a requested screenshot has not been captured yet.
    pub fn screenshot_pending(&self) -> bool {
        self.screenshot.is_some()
    }

    /// How many dev screenshots this renderer has written.
    pub fn screenshots_written(&self) -> u32 {
        self.screenshots_written
    }

    /// Recompile `scene.wgsl` from the source tree and swap the scene and
    /// water pipelines. Invalid WGSL is reported and the old pipelines stay.
    pub fn reload_scene_shader(&mut self) -> Result<()> {
        let path = self
            .shader_watch
            .as_ref()
            .map(|(path, _)| path.clone())
            .unwrap_or_else(|| std::path::PathBuf::from(SCENE_SHADER_PATH));
        let source = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        validate_wgsl(&source).with_context(|| format!("validating {}", path.display()))?;
        let started = std::time::Instant::now();
        let module = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("rift scene shader (reloaded)"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
        let (scene, water, fx) = build_scene_pipelines(
            &self.device,
            &self.scene_pipeline_layout,
            &module,
            self.scene_format,
            self.msaa_samples,
        );
        self.scene_pipeline = scene;
        self.water_pipeline = water;
        self.fx_pipeline = fx;
        tracing::info!(
            "reloaded {} in {:.0} ms",
            path.display(),
            started.elapsed().as_secs_f32() * 1000.0
        );
        Ok(())
    }

    /// Watch `scene.wgsl` and reload it whenever it changes on disk.
    pub fn enable_shader_hot_reload(&mut self) {
        let path = std::path::PathBuf::from(SCENE_SHADER_PATH);
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        tracing::info!("shader hot reload: watching {}", path.display());
        self.shader_watch = Some((path, modified));
    }

    /// Cheap mtime check; call it every frame or two while hot reload is on.
    pub fn poll_shader_reload(&mut self) {
        let Some((path, last)) = self.shader_watch.as_mut() else {
            return;
        };
        let modified = std::fs::metadata(&*path).and_then(|m| m.modified()).ok();
        if modified.is_none() || modified == *last {
            return;
        }
        *last = modified;
        if let Err(err) = self.reload_scene_shader() {
            tracing::error!("shader reload failed, keeping the old shader:\n{err:#}");
        }
    }

    /// Current debug view index (see `devtools::DEBUG_VIEWS`).
    pub fn debug_view(&self) -> u32 {
        self.scene_globals.tuning[3] as u32 & 15
    }

    /// Rolling per-pass GPU milliseconds, once a timestamp readback has
    /// arrived. `None` when timing is off or the adapter has no support.
    pub fn gpu_pass_ms(&self) -> Option<Vec<(&'static str, f64)>> {
        let averages = self.gpu_timer.as_ref()?.averages();
        (!averages.is_empty()).then_some(averages)
    }

    /// Sum of the measured pass averages for one frame.
    pub fn gpu_frame_ms(&self) -> Option<f64> {
        self.gpu_timer.as_ref()?.average_frame_ms()
    }

    /// Forget GPU samples, e.g. when a benchmark starts after warm-up.
    pub fn reset_gpu_timing(&mut self) {
        if let Some(timer) = self.gpu_timer.as_mut() {
            timer.reset();
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.size = (width, height);
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        if self.render_scale_auto {
            self.render_scale = auto_render_scale(width, height);
        }
        self.render_size = scaled_extent(width, height, self.render_scale);
        let (render_width, render_height) = self.render_size;
        self.depth_view =
            create_depth_view(&self.device, render_width, render_height, self.msaa_samples);
        self.ssao
            .resize(&self.device, &self.depth_view, self.render_size);
        let (texture, view) =
            create_hdr_target(&self.device, render_width, render_height, "hdr scene");
        self._scene_color_texture = texture;
        self.scene_color_view = view;
        let (msaa_texture, msaa_view) = create_msaa_target(
            &self.device,
            render_width,
            render_height,
            self.msaa_samples,
            "hdr scene msaa",
        );
        self._scene_msaa_texture = msaa_texture;
        self.scene_msaa_view = msaa_view;
        self.bloom_bright_bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bloom bright bind group"),
            layout: &self.bloom_bright_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&self.scene_color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self._bloom_sampler),
                },
            ],
        });
        self.post_bind_group = create_post_bind_group(
            &self.device,
            &self.post_bind_group_layout,
            &self.scene_color_view,
            &self.bloom_final_view,
            self.ssao.output_view(),
            &self._post_sampler,
            &self.post_uniform,
        );
    }

    pub fn update_camera(&mut self) {
        let aspect = self.config.width as f32 / self.config.height as f32;
        let view_proj = self.camera.view_proj(aspect);
        let eye = self.camera.eye();
        self.scene_globals.view_proj = view_proj.to_cols_array_2d();
        self.scene_globals.camera_pos = [eye.x, eye.y, eye.z, 1.0];

        let sun_dir = Vec3::new(
            self.scene_globals.sun_dir[0],
            self.scene_globals.sun_dir[1],
            self.scene_globals.sun_dir[2],
        )
        .normalize_or_zero();
        let sun_world = eye + sun_dir * 10_000.0;
        let clip = view_proj * Vec4::new(sun_world.x, sun_world.y, sun_world.z, 1.0);
        if clip.w > 0.0 {
            let ndc = Vec3::new(clip.x, clip.y, clip.z) / clip.w;
            self.scene_globals.sun_screen = [ndc.x, ndc.y, 1.0, 0.0];
        } else {
            self.scene_globals.sun_screen = [0.0, 0.0, 0.0, 0.0];
        }

        let extent = 60.0 * 128.0;
        self.scene_globals.light_view_proj =
            directional_shadow_matrix(self.camera.target, sun_dir, extent).to_cols_array_2d();
        self.scene_globals.shadow_params[0] = 1.0 / SHADOW_MAP_SIZE as f32;
        self.scene_globals.shadow_params[1] = 0.0020;
        self.upload_globals();
        self.ssao.update(&self.queue, Camera::projection(aspect));
    }

    /// Blend the map's authored atmosphere through a four-point day cycle:
    /// dawn (0.0), day (0.25), dusk (0.5) and night (0.75). Values are mild
    /// enough that team colours and danger telegraphs stay readable.
    pub fn set_day_phase(&mut self, phase: f32) {
        type Key = (
            [f32; 3],
            [f32; 3],
            [f32; 3],
            [f32; 3],
            [f32; 3],
            [f32; 3],
            [f32; 3],
            f32,
        );
        // sun dir, sun colour, ambient sky, ambient ground, fog, sky top,
        // sky horizon, fog-density multiplier.
        let keys: [Key; 4] = [
            (
                [-0.38, 0.30, 0.30],
                [1.15, 0.78, 0.58],
                [0.62, 0.52, 0.55],
                [0.38, 0.33, 0.30],
                [0.62, 0.55, 0.62],
                [0.30, 0.38, 0.62],
                [1.00, 0.66, 0.44],
                1.05,
            ),
            (
                [-0.42, 0.62, 0.38],
                [1.00, 0.96, 0.88],
                [0.58, 0.66, 0.82],
                [0.40, 0.38, 0.34],
                [0.58, 0.64, 0.70],
                [0.34, 0.56, 0.86],
                [0.82, 0.86, 0.88],
                1.0,
            ),
            (
                [-0.52, 0.22, 0.18],
                [1.35, 0.66, 0.38],
                [0.58, 0.48, 0.52],
                [0.36, 0.30, 0.28],
                [0.56, 0.46, 0.48],
                [0.32, 0.30, 0.52],
                [1.00, 0.48, 0.30],
                1.08,
            ),
            (
                [-0.20, 0.26, 0.30],
                [0.48, 0.56, 0.86],
                [0.30, 0.36, 0.52],
                [0.22, 0.25, 0.32],
                [0.16, 0.20, 0.30],
                [0.04, 0.07, 0.16],
                [0.12, 0.18, 0.30],
                1.35,
            ),
        ];
        let p = phase.rem_euclid(1.0) * 4.0;
        let index = (p as usize) % 4;
        let t = p.fract();
        let a = keys[index];
        let b = keys[(index + 1) % 4];
        let mix = |x: [f32; 3], y: [f32; 3]| {
            [
                x[0] + (y[0] - x[0]) * t,
                x[1] + (y[1] - x[1]) * t,
                x[2] + (y[2] - x[2]) * t,
            ]
        };
        let sun = mix(a.0, b.0);
        let sun = Vec3::from_array(sun).normalize_or_zero();
        self.scene_globals.sun_dir = [sun.x, sun.y, sun.z, 0.0];
        let color = |v: [f32; 3]| {
            [
                srgb_to_linear(v[0]),
                srgb_to_linear(v[1]),
                srgb_to_linear(v[2]),
                1.0,
            ]
        };
        self.scene_globals.sun_color = color(mix(a.1, b.1));
        self.scene_globals.ambient_sky = color(mix(a.2, b.2));
        self.scene_globals.ambient_ground = color(mix(a.3, b.3));
        self.scene_globals.fog_color = color(mix(a.4, b.4));
        self.scene_globals.sky_top = color(mix(a.5, b.5));
        self.scene_globals.sky_horizon = color(mix(a.6, b.6));
        self.scene_globals.fog_params[0] =
            self.base_atmosphere.fog_density * (a.7 + (b.7 - a.7) * t);
    }

    /// Set the post-pass rain overlay. `intensity` 0..1 and `time` scrolls.
    pub fn set_weather(&mut self, intensity: f32, time: f32) {
        self.rain_intensity = intensity.clamp(0.0, 1.0);
        self.rain_time = time;
        self.write_post_uniform();
    }

    fn upload_globals(&mut self) {
        self.queue.write_buffer(
            &self.scene_buffer,
            0,
            bytemuck::bytes_of(&self.scene_globals),
        );
    }

    pub fn set_graphics_mode(&mut self, enhanced: bool) {
        let debug = self.scene_globals.tuning[3] as u32 & 15;
        self.scene_globals.tuning[3] = if enhanced {
            debug as f32
        } else {
            (debug | 256) as f32
        };
        if !enhanced {
            self.scene_globals.light_count = [0; 4];
        }
        self.set_shadow_mode(if enhanced { 2 } else { 1 });
    }

    pub fn set_debug_view(&mut self, view: u32) {
        let classic = self.scene_globals.tuning[3] as u32 & 256;
        self.scene_globals.tuning[3] = (classic | (view & 15)) as f32;
        self.upload_globals();
    }

    pub fn set_time(&mut self, time: f32) {
        self.scene_globals.tuning[2] = time;
        self.upload_globals();
    }

    pub fn set_lights(&mut self, lights: &[SceneLight]) {
        self.scene_globals.lights = [GpuLight::default(); 16];
        let count = lights.len().min(16);
        for (index, light) in lights.iter().take(count).enumerate() {
            self.scene_globals.lights[index] = GpuLight {
                position: [light.pos.x, light.pos.y, light.pos.z, 1.0],
                color: [
                    light.color[0],
                    light.color[1],
                    light.color[2],
                    light.intensity,
                ],
                params: [light.radius, 0.0, 0.0, 0.0],
            };
        }
        self.scene_globals.light_count = [count as u32, 0, 0, 0];
        self.upload_globals();
    }

    /// Set the hero-centric vision circle used for the fog of war.
    /// Upload the team's line-of-sight grid (`width` x `height` tiles from
    /// tile `origin`), so the world shader dims what no ally sees.
    pub fn set_vision_grid(
        &mut self,
        origin: (i32, i32),
        width: usize,
        height: usize,
        seen: &[bool],
    ) {
        let texels = vision_texels(width, height, seen, VISION_TEXTURE as usize);
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.vision_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &texels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(VISION_TEXTURE),
                rows_per_image: Some(VISION_TEXTURE),
            },
            wgpu::Extent3d {
                width: VISION_TEXTURE,
                height: VISION_TEXTURE,
                depth_or_array_layers: 1,
            },
        );
        self.scene_globals.vision_grid = [
            origin.0 as f32 * 128.0,
            origin.1 as f32 * 128.0,
            1.0 / (VISION_TEXTURE as f32 * 128.0),
            1.0,
        ];
        self.upload_globals();
    }

    /// Apply light and fog-of-war tuning (`data/lighting.json`).
    /// Grade the world grey while the player is dead (crate's death
    /// screen, roadmap 7.1). Call every frame; it eases in and out.
    pub fn update_death_grade(&mut self, dead: bool, dt: f32) {
        let next = ease_death_grade(self.death_grade, dead, dt);
        if next != self.death_grade {
            self.death_grade = next;
            self.write_post_uniform();
        }
    }

    /// A pulsing red vignette while the player is below a quarter health
    /// (roadmap next step 5). `health_fraction` is `None` while dead or
    /// spectating; the danger eases out quickly on healing.
    pub fn update_danger(&mut self, health_fraction: Option<f32>, dt: f32) {
        let target = health_fraction.map_or(0.0, danger_from_health);
        let next = ease_danger(self.danger, target, dt);
        let clock = if next > 0.0 {
            self.danger_clock + dt
        } else {
            0.0
        };
        if next != self.danger || clock != self.danger_clock {
            self.danger = next;
            self.danger_clock = clock;
            self.write_post_uniform();
        }
    }

    /// Upload both post grades together, so one does not overwrite the
    /// other's channel.
    fn write_post_uniform(&mut self) {
        let pulse = 0.72 + 0.28 * (self.danger_clock * DANGER_PULSE).sin();
        let uniform = PostUniform {
            grade: [
                self.death_grade,
                self.danger * pulse,
                self.rain_intensity,
                self.rain_time,
            ],
        };
        self.queue
            .write_buffer(&self.post_uniform, 0, bytemuck::bytes_of(&uniform));
    }

    pub fn set_lighting(&mut self, lighting: &crate::lighting::Lighting) {
        let [light, hidden, grass] = lighting.uniforms();
        self.scene_globals.light_params = light;
        self.scene_globals.fog_hidden = hidden;
        self.scene_globals.grass_params = grass;
        self.scene_globals.shadow_params[2] = lighting.shadow_softness;
        self.upload_globals();
        self.ssao.set_settings(lighting.ssao());
    }

    /// Back to the circle fog (menus, demos without a team grid).
    pub fn clear_vision_grid(&mut self) {
        if self.scene_globals.vision_grid[3] != 0.0 {
            self.scene_globals.vision_grid[3] = 0.0;
            self.upload_globals();
        }
    }

    pub fn set_vision(&mut self, center: Vec3, radius: f32) {
        self.scene_globals.vision = [center.x, center.y, center.z, radius.max(1.0)];
        self.upload_globals();
    }

    pub fn set_shadow_mode(&mut self, mode: u32) {
        self.shadow_mode = mode;
        self.scene_globals.shadow_params[3] = if mode == 2 { 1.0 } else { 0.0 };
        self.upload_globals();
    }

    pub fn set_caster_mesh(&mut self, vertices: &[SceneVertex], indices: &[u32]) {
        if vertices.len() > self.caster_vertex_capacity {
            let capacity = vertices.len().next_power_of_two();
            self.caster_vertex_buffer = create_dynamic_buffer(
                &self.device,
                "caster vertices",
                capacity * std::mem::size_of::<SceneVertex>(),
                wgpu::BufferUsages::VERTEX,
            );
            self.caster_vertex_capacity = capacity;
        }
        if indices.len() > self.caster_index_capacity {
            let capacity = indices.len().next_power_of_two();
            self.caster_index_buffer = create_dynamic_buffer(
                &self.device,
                "caster indices",
                capacity * std::mem::size_of::<u32>(),
                wgpu::BufferUsages::INDEX,
            );
            self.caster_index_capacity = capacity;
        }
        if !vertices.is_empty() {
            self.queue.write_buffer(
                &self.caster_vertex_buffer,
                0,
                bytemuck::cast_slice(vertices),
            );
        }
        if !indices.is_empty() {
            self.queue
                .write_buffer(&self.caster_index_buffer, 0, bytemuck::cast_slice(indices));
        }
        self.caster_index_count = indices.len() as u32;
    }

    pub fn set_dynamic_mesh(&mut self, vertices: &[SceneVertex], indices: &[u32]) {
        if vertices.len() > self.dynamic_vertex_capacity {
            let capacity = vertices.len().next_power_of_two();
            self.dynamic_vertex_buffer = create_dynamic_buffer(
                &self.device,
                "dynamic vertices",
                capacity * std::mem::size_of::<SceneVertex>(),
                wgpu::BufferUsages::VERTEX,
            );
            self.dynamic_vertex_capacity = capacity;
        }
        if indices.len() > self.dynamic_index_capacity {
            let capacity = indices.len().next_power_of_two();
            self.dynamic_index_buffer = create_dynamic_buffer(
                &self.device,
                "dynamic indices",
                capacity * std::mem::size_of::<u32>(),
                wgpu::BufferUsages::INDEX,
            );
            self.dynamic_index_capacity = capacity;
        }
        if !vertices.is_empty() {
            self.queue.write_buffer(
                &self.dynamic_vertex_buffer,
                0,
                bytemuck::cast_slice(vertices),
            );
        }
        if !indices.is_empty() {
            self.queue
                .write_buffer(&self.dynamic_index_buffer, 0, bytemuck::cast_slice(indices));
        }
        self.dynamic_index_count = indices.len() as u32;
    }

    /// Upload this frame's additive effects (`fx::FxMesh`).
    pub fn set_fx_mesh(&mut self, vertices: &[SceneVertex], indices: &[u32]) {
        if vertices.len() > self.fx_vertex_capacity {
            let capacity = vertices.len().next_power_of_two();
            self.fx_vertex_buffer = create_dynamic_buffer(
                &self.device,
                "fx vertices",
                capacity * std::mem::size_of::<SceneVertex>(),
                wgpu::BufferUsages::VERTEX,
            );
            self.fx_vertex_capacity = capacity;
        }
        if indices.len() > self.fx_index_capacity {
            let capacity = indices.len().next_power_of_two();
            self.fx_index_buffer = create_dynamic_buffer(
                &self.device,
                "fx indices",
                capacity * std::mem::size_of::<u32>(),
                wgpu::BufferUsages::INDEX,
            );
            self.fx_index_capacity = capacity;
        }
        if !vertices.is_empty() {
            self.queue
                .write_buffer(&self.fx_vertex_buffer, 0, bytemuck::cast_slice(vertices));
        }
        if !indices.is_empty() {
            self.queue
                .write_buffer(&self.fx_index_buffer, 0, bytemuck::cast_slice(indices));
        }
        self.fx_index_count = indices.len() as u32;
    }

    pub fn set_shadow_mesh(&mut self, vertices: &[SceneVertex], indices: &[u32]) {
        if vertices.len() > self.shadow_vertex_capacity {
            let capacity = vertices.len().next_power_of_two();
            self.shadow_vertex_buffer = create_dynamic_buffer(
                &self.device,
                "shadow vertices",
                capacity * std::mem::size_of::<SceneVertex>(),
                wgpu::BufferUsages::VERTEX,
            );
            self.shadow_vertex_capacity = capacity;
        }
        if indices.len() > self.shadow_index_capacity {
            let capacity = indices.len().next_power_of_two();
            self.shadow_index_buffer = create_dynamic_buffer(
                &self.device,
                "shadow indices",
                capacity * std::mem::size_of::<u32>(),
                wgpu::BufferUsages::INDEX,
            );
            self.shadow_index_capacity = capacity;
        }
        if !vertices.is_empty() {
            self.queue.write_buffer(
                &self.shadow_vertex_buffer,
                0,
                bytemuck::cast_slice(vertices),
            );
        }
        if !indices.is_empty() {
            self.queue
                .write_buffer(&self.shadow_index_buffer, 0, bytemuck::cast_slice(indices));
        }
        self.shadow_index_count = indices.len() as u32;
    }

    pub fn screen_ray(&self, cursor_x: f64, cursor_y: f64) -> Option<(Vec3, Vec3)> {
        let aspect = self.config.width as f32 / self.config.height as f32;
        let inv = self.camera.view_proj(aspect).inverse();
        let ndc_x = 2.0 * cursor_x as f32 / self.config.width as f32 - 1.0;
        let ndc_y = 1.0 - 2.0 * cursor_y as f32 / self.config.height as f32;
        let near = inv * Vec4::new(ndc_x, ndc_y, 0.0, 1.0);
        let far = inv * Vec4::new(ndc_x, ndc_y, 1.0, 1.0);
        if near.w.abs() < 1e-6 || far.w.abs() < 1e-6 {
            return None;
        }
        let origin = Vec3::new(near.x / near.w, near.y / near.w, near.z / near.w);
        let far = Vec3::new(far.x / far.w, far.y / far.w, far.z / far.w);
        let dir = (far - origin).normalize_or_zero();
        if dir.length_squared() < 1e-6 {
            return None;
        }
        Some((origin, dir))
    }

    /// Overwrite a rectangle of the HUD atlas (RGBA8, `w * h * 4` bytes):
    /// used for the animated hero spotlight. Out-of-bounds writes are ignored.
    pub fn write_hud_atlas(&self, x: u32, y: u32, w: u32, h: u32, rgba: &[u8]) {
        let size = self.ui_texture.size();
        if w == 0 || h == 0 || x + w > size.width || y + h > size.height {
            return;
        }
        if rgba.len() < (w * h * 4) as usize {
            return;
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.ui_texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Give the interface pass its atlas. Called once, when the theme is
    /// loaded; the game's own HUD pipeline is separate.
    pub fn set_ui_atlas(&mut self, atlas: &rift_ui::Atlas) {
        self.ui = Some(UiPass::new(
            &self.device,
            &self.queue,
            self.config.format,
            atlas,
        ));
    }

    /// This frame's interface quads, in window pixels.
    pub fn set_ui_mesh(&mut self, vertices: &[rift_ui::Vertex], indices: &[u32]) {
        if let Some(ui) = self.ui.as_mut() {
            ui.set_mesh(&self.device, &self.queue, self.size, vertices, indices);
        }
    }

    pub fn set_hud_mesh(&mut self, vertices: &[UiVertex], indices: &[u32]) {
        if vertices.len() > self.hud_vertex_capacity {
            let capacity = vertices.len().next_power_of_two();
            self.hud_vertex_buffer = create_dynamic_buffer(
                &self.device,
                "hud vertices",
                capacity * std::mem::size_of::<UiVertex>(),
                wgpu::BufferUsages::VERTEX,
            );
            self.hud_vertex_capacity = capacity;
        }
        if indices.len() > self.hud_index_capacity {
            let capacity = indices.len().next_power_of_two();
            self.hud_index_buffer = create_dynamic_buffer(
                &self.device,
                "hud indices",
                capacity * std::mem::size_of::<u32>(),
                wgpu::BufferUsages::INDEX,
            );
            self.hud_index_capacity = capacity;
        }
        if !vertices.is_empty() {
            self.queue
                .write_buffer(&self.hud_vertex_buffer, 0, bytemuck::cast_slice(vertices));
        }
        if !indices.is_empty() {
            self.queue
                .write_buffer(&self.hud_index_buffer, 0, bytemuck::cast_slice(indices));
        }
        self.hud_index_count = indices.len() as u32;
    }

    pub fn pick_ground(&self, cursor_x: f64, cursor_y: f64, height: &HeightGrid) -> Option<Vec3> {
        let (origin, dir) = self.screen_ray(cursor_x, cursor_y)?;

        let mut t = 0.0f32;
        let step = 24.0f32;
        let mut last = origin;
        while t < 80_000.0 {
            let p = origin + dir * t;
            if height.contains(p.x, p.z) && p.y <= height.height_at(p.x, p.z) {
                let mut lo = (t - step).max(0.0);
                let mut hi = t;
                for _ in 0..24 {
                    let mid = (lo + hi) * 0.5;
                    let q = origin + dir * mid;
                    if q.y <= height.height_at(q.x, q.z) {
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                let q = origin + dir * hi;
                return Some(Vec3::new(q.x, height.height_at(q.x, q.z), q.z));
            }
            last = p;
            t += step;
        }
        let _ = last;
        None
    }

    pub fn render(&mut self) -> Result<()> {
        let output = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture) => texture,
            wgpu::CurrentSurfaceTexture::Suboptimal(texture) => {
                // The surface texture must be released before the surface can
                // be reconfigured, otherwise wgpu rejects the call.
                drop(texture);
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => return Ok(()),
        };

        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("rift frame"),
            });

        let update_shadow = self.shadow_mode == 2 && self.shadow_tick % 2 == 0;
        self.shadow_tick = self.shadow_tick.wrapping_add(1);
        if let Some(timer) = self.gpu_timer.as_mut() {
            // Collect the previous readback before starting this frame's
            // timestamps.
            timer.poll(&self.device);
            timer.begin_frame(update_shadow);
        }
        if update_shadow {
            let mut shadow_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sun shadow pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: self.gpu_timer.as_ref().and_then(|timer| timer.writes(0)),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            shadow_pass.set_pipeline(&self.shadow_pipeline);
            shadow_pass.set_bind_group(0, &self.shadow_bind_group, &[]);
            // Large static props (trees, ruins, pocket buildings) cast into
            // the same camera-relative map as units. Decorations stay on blob
            // shadows because their contribution is invisible at this scale.
            let shadow_frustum = Frustum::from_view_proj(Mat4::from_cols_array_2d(
                &self.scene_globals.light_view_proj,
            ));
            self.static_casters.draw_within(
                &mut shadow_pass,
                &shadow_frustum,
                self.camera.eye(),
                9_000.0,
            );
            if self.caster_index_count > 0 {
                shadow_pass.set_vertex_buffer(0, self.caster_vertex_buffer.slice(..));
                shadow_pass.set_index_buffer(
                    self.caster_index_buffer.slice(..),
                    wgpu::IndexFormat::Uint32,
                );
                shadow_pass.draw_indexed(0..self.caster_index_count, 0, 0..1);
            }
        }

        {
            let use_msaa = self.msaa_samples > 1;
            let color_view = if use_msaa {
                &self.scene_msaa_view
            } else {
                &self.scene_color_view
            };
            let resolve_target = if use_msaa {
                Some(&self.scene_color_view)
            } else {
                None
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.58,
                            g: 0.72,
                            b: 0.82,
                            a: 1.0,
                        }),
                        store: if use_msaa {
                            wgpu::StoreOp::Discard
                        } else {
                            wgpu::StoreOp::Store
                        },
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: self.gpu_timer.as_ref().and_then(|timer| timer.writes(1)),
                occlusion_query_set: None,
                multiview_mask: None,
            });

            pass.set_pipeline(&self.sky_pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.draw(0..3, 0..1);

            pass.set_pipeline(&self.scene_pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            let scene_frustum =
                Frustum::from_view_proj(Mat4::from_cols_array_2d(&self.scene_globals.view_proj));
            let eye = self.camera.eye();
            self.terrain.draw(&mut pass, &scene_frustum);
            self.models
                .draw_within(&mut pass, &scene_frustum, eye, self.draw_distance);
            pass.set_pipeline(&self.water_pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            self.water
                .draw_within(&mut pass, &scene_frustum, eye, self.draw_distance);
            pass.set_pipeline(&self.scene_pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            if self.dynamic_index_count > 0 {
                pass.set_vertex_buffer(0, self.dynamic_vertex_buffer.slice(..));
                pass.set_index_buffer(
                    self.dynamic_index_buffer.slice(..),
                    wgpu::IndexFormat::Uint32,
                );
                pass.draw_indexed(0..self.dynamic_index_count, 0, 0..1);
            }
            if !self.static_shadows.chunks.is_empty() || self.shadow_index_count > 0 {
                pass.set_pipeline(&self.blob_pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
            }
            self.static_shadows.draw_within(
                &mut pass,
                &scene_frustum,
                eye,
                (self.draw_distance * 0.45).min(14_000.0),
            );
            if self.shadow_index_count > 0 {
                pass.set_vertex_buffer(0, self.shadow_vertex_buffer.slice(..));
                pass.set_index_buffer(
                    self.shadow_index_buffer.slice(..),
                    wgpu::IndexFormat::Uint32,
                );
                pass.draw_indexed(0..self.shadow_index_count, 0, 0..1);
            }
            // Additive effects last, so they glow over everything opaque and
            // feed the bloom pass.
            if self.fx_index_count > 0 {
                pass.set_pipeline(&self.fx_pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, self.fx_vertex_buffer.slice(..));
                pass.set_index_buffer(self.fx_index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.fx_index_count, 0, 0..1);
            }
        }

        {
            let mut bright_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bloom bright pass"),
                timestamp_writes: self.gpu_timer.as_ref().and_then(|timer| timer.writes(2)),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.bloom_half_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            bright_pass.set_pipeline(&self.bloom_bright_pipeline);
            bright_pass.set_bind_group(0, &self.bloom_bright_bind_group, &[]);
            bright_pass.draw(0..3, 0..1);
        }

        self.bloom_chain.encode(
            &mut encoder,
            &self.bloom_final_view,
            self.gpu_timer.as_ref().and_then(|timer| timer.writes(3)),
            self.gpu_timer.as_ref().and_then(|timer| timer.writes(4)),
        );

        self.ssao.encode(
            &mut encoder,
            self.gpu_timer.as_ref().and_then(|timer| timer.writes(5)),
        );

        {
            let mut post_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("post pass"),
                timestamp_writes: self.gpu_timer.as_ref().and_then(|timer| timer.writes(6)),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            // 4x MSAA already resolves the scene edges; FXAA on top is mostly
            // extra full-screen taps. Keep it only for the 1x path.
            let post_pipeline = if self.msaa_samples > 1 {
                &self.post_no_fxaa_pipeline
            } else {
                &self.post_pipeline
            };
            post_pass.set_pipeline(post_pipeline);
            post_pass.set_bind_group(0, &self.post_bind_group, &[]);
            post_pass.draw(0..3, 0..1);
        }

        {
            let mut hud_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("hud pass"),
                timestamp_writes: self.gpu_timer.as_ref().and_then(|timer| timer.writes(7)),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if self.hud_index_count > 0 {
                hud_pass.set_pipeline(&self.hud_pipeline);
                hud_pass.set_bind_group(0, &self.hud_bind_group, &[]);
                hud_pass.set_vertex_buffer(0, self.hud_vertex_buffer.slice(..));
                hud_pass
                    .set_index_buffer(self.hud_index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                hud_pass.draw_indexed(0..self.hud_index_count, 0, 0..1);
            }
        }

        // the interface, over the HUD and the finished scene
        if let Some(ui) = self.ui.as_ref() {
            let drew = ui.draw(
                &mut encoder,
                &view,
                self.gpu_timer.as_ref().and_then(|timer| timer.writes(8)),
            );
            if drew && let Some(timer) = self.gpu_timer.as_mut() {
                timer.mark(7);
            }
        }

        // Dev screenshot: copy the composited surface (scene + HUD) before it
        // is presented. Reads back synchronously; only used by tooling.
        let mut capture = None;
        if let Some((path, remaining)) = self.screenshot.as_mut() {
            if *remaining == 0 {
                let width = self.config.width;
                let height = self.config.height;
                let bytes_per_pixel = 4u32;
                let unpadded = width * bytes_per_pixel;
                let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
                let padded = unpadded.div_ceil(align) * align;
                let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("screenshot readback"),
                    size: (padded as u64) * (height as u64),
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                encoder.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo {
                        texture: &output.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyBufferInfo {
                        buffer: &buffer,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(padded),
                            rows_per_image: Some(height),
                        },
                    },
                    wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );
                capture = Some((
                    path.clone(),
                    buffer,
                    padded,
                    unpadded,
                    width,
                    height,
                    self.config.format,
                ));
                self.screenshot = None;
            } else {
                *remaining -= 1;
            }
        }

        if let Some(timer) = self.gpu_timer.as_mut() {
            timer.finish_frame(&mut encoder);
        }

        self.queue.submit(std::iter::once(encoder.finish()));
        if let Some(timer) = self.gpu_timer.as_mut() {
            timer.after_submit();
        }
        self.queue.present(output);

        if let Some((path, buffer, padded, unpadded, width, height, format)) = capture {
            if let Err(err) = write_screenshot(
                &self.device,
                &buffer,
                padded,
                unpadded,
                width,
                height,
                format,
                &path,
            ) {
                tracing::error!("screenshot: {err:#}");
            } else {
                tracing::info!("screenshot written to {}", path.display());
                self.screenshots_written += 1;
            }
        }
        Ok(())
    }
}

/// The two pipelines built from `scene.wgsl`: the opaque scene and the
/// blended water sheet. Factored out so a dev shader reload can rebuild them
/// without recreating the renderer.
fn build_scene_pipelines(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    scene_shader: &wgpu::ShaderModule,
    scene_format: wgpu::TextureFormat,
    msaa_samples: u32,
) -> (
    wgpu::RenderPipeline,
    wgpu::RenderPipeline,
    wgpu::RenderPipeline,
) {
    const SCENE_ATTRS: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
        0 => Float32x3,
        1 => Float32x3,
        2 => Float32x4,
        3 => Float32x2,
        4 => Float32,
        5 => Uint32,
        6 => Uint32
    ];
    let scene_pipeline_layout = layout;
    let scene = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("scene pipeline"),
        layout: Some(scene_pipeline_layout),
        vertex: wgpu::VertexState {
            module: scene_shader,
            entry_point: Some("vs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<SceneVertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &SCENE_ATTRS,
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: scene_shader,
            entry_point: Some("fs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: scene_format,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: msaa_samples,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    });
    let water = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("water pipeline"),
        layout: Some(scene_pipeline_layout),
        vertex: wgpu::VertexState {
            module: scene_shader,
            entry_point: Some("vs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<SceneVertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &SCENE_ATTRS,
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: scene_shader,
            entry_point: Some("fs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: scene_format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            // Bias the water toward the camera so a shallow riverbed and
            // the sheet do not alternate depth winner as the view moves.
            bias: wgpu::DepthBiasState {
                constant: -1,
                slope_scale: -1.0,
                clamp: 0.0,
            },
        }),
        multisample: wgpu::MultisampleState {
            count: msaa_samples,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    });
    let fx = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("fx pipeline"),
        layout: Some(scene_pipeline_layout),
        vertex: wgpu::VertexState {
            module: scene_shader,
            entry_point: Some("vs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<SceneVertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &SCENE_ATTRS,
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: scene_shader,
            entry_point: Some("fs_fx"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: scene_format,
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::Zero,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            // Ground indicators sit a few units over the terrain; a small
            // bias keeps them from flickering into slopes.
            bias: wgpu::DepthBiasState {
                constant: -2,
                slope_scale: -1.0,
                clamp: 0.0,
            },
        }),
        multisample: wgpu::MultisampleState {
            count: msaa_samples,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    });
    (scene, water, fx)
}

/// Where the dev shader reload reads `scene.wgsl` from: the source tree this
/// binary was built from.
pub const SCENE_SHADER_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/scene.wgsl");

/// Parse and validate WGSL with naga before handing it to wgpu, so a typo
/// in a hot-reloaded shader is a log line instead of a device panic.
pub fn validate_wgsl(source: &str) -> Result<()> {
    use wgpu::naga;
    let module = naga::front::wgsl::parse_str(source)
        .map_err(|err| anyhow::anyhow!("{}", err.emit_to_string(source)))?;
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .map_err(|err| anyhow::anyhow!("{}", err.emit_to_string(source)))?;
    Ok(())
}

/// Map the readback buffer, strip row padding, swap BGRA to RGBA when the
/// surface is BGRA, and write a PNG.
#[allow(clippy::too_many_arguments)]
fn write_screenshot(
    device: &wgpu::Device,
    buffer: &wgpu::Buffer,
    padded_row: u32,
    row_bytes: u32,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    path: &std::path::Path,
) -> Result<()> {
    let slice = buffer.slice(..);
    let (sender, receiver) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    device.poll(wgpu::PollType::wait_indefinitely())?;
    receiver
        .recv()
        .map_err(|err| anyhow::anyhow!("screenshot map channel closed: {err}"))?
        .map_err(|err| anyhow::anyhow!("screenshot map failed: {err:?}"))?;

    let mapped = slice.get_mapped_range()?;
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for row in 0..height {
        let start = (row * padded_row) as usize;
        let end = start + row_bytes as usize;
        pixels.extend_from_slice(&mapped[start..end]);
    }
    let swap = matches!(
        format,
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    );
    if swap {
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
    }
    drop(mapped);
    buffer.unmap();

    let image = image::RgbaImage::from_raw(width, height, pixels)
        .ok_or_else(|| anyhow::anyhow!("screenshot buffer size mismatch"))?;
    image
        .save(path)
        .map_err(|err| anyhow::anyhow!("writing {}: {err}", path.display()))?;
    Ok(())
}

pub(crate) fn create_dynamic_buffer(
    device: &wgpu::Device,
    label: &str,
    size: usize,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(4) as u64,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn auto_render_scale(width: u32, height: u32) -> f32 {
    let pixels = (width as f32 * height as f32).max(1.0);
    // 1.6M scene pixels keeps a comfortable 60 fps margin on the 680M now
    // that the point-light gate removed the scene's biggest wasted cost.
    (1_600_000.0 / pixels).sqrt().clamp(0.62, 1.0)
}

fn scaled_extent(width: u32, height: u32, scale: f32) -> (u32, u32) {
    let scale = scale.clamp(0.5, 1.0);
    (
        ((width as f32 * scale).round() as u32).max(1),
        ((height as f32 * scale).round() as u32).max(1),
    )
}

fn create_hdr_target(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    label: &str,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn create_msaa_target(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    sample_count: u32,
    label: &str,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn create_fullscreen_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    label: &str,
    fragment_entry: &str,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn create_post_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("post sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    })
}

fn create_post_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    scene_view: &wgpu::TextureView,
    bloom_view: &wgpu::TextureView,
    ao_view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    uniform: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("post scene bind group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(scene_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(bloom_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(ao_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: uniform.as_entire_binding(),
            },
        ],
    })
}

fn create_depth_view(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    sample_count: u32,
) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("depth"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        // Sampled by the SSAO pass after the scene.
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_death_grade_drains_in_and_snaps_back_quicker() {
        let mut grade = 0.0;
        let mut frames_in = 0;
        while grade < 1.0 {
            grade = ease_death_grade(grade, true, 1.0 / 60.0);
            frames_in += 1;
        }
        let mut frames_out = 0;
        while grade > 0.0 {
            grade = ease_death_grade(grade, false, 1.0 / 60.0);
            frames_out += 1;
        }
        assert!((35..=37).contains(&frames_in), "{frames_in}");
        assert!((14..=16).contains(&frames_out), "{frames_out}");
        assert_eq!(ease_death_grade(1.0, true, 5.0), 1.0);
        assert_eq!(ease_death_grade(0.0, false, 5.0), 0.0);
    }

    #[test]
    fn the_danger_vignette_waits_for_a_quarter_health_and_then_pulses() {
        assert_eq!(danger_from_health(1.0), 0.0);
        assert_eq!(danger_from_health(0.25), 0.0);
        assert!((danger_from_health(0.0) - 1.0).abs() < 1e-6);
        assert!(danger_from_health(0.125) >= 0.5);
        // Easing is bounded by the fade rate; it cannot jump.
        assert!((ease_danger(0.0, 1.0, 0.1) - 0.4).abs() < 1e-6);
        assert!((ease_danger(1.0, 0.0, 0.1) - 0.6).abs() < 1e-6);
    }

    #[test]
    fn shadow_matrix_centers_the_frustum() {
        let matrix = directional_shadow_matrix(
            Vec3::ZERO,
            Vec3::new(-0.45, 0.78, 0.35).normalize(),
            60.0 * 128.0,
        );
        let clip = matrix * Vec4::new(0.0, 0.0, 0.0, 1.0);
        let ndc = clip.truncate() / clip.w;
        assert!(ndc.x.abs() < 1e-4);
        assert!(ndc.y.abs() < 1e-4);
        assert!((0.0..=1.0).contains(&ndc.z));
    }

    #[test]
    fn chunk_distance_uses_the_near_boundary() {
        let min = Vec3::new(1000.0, 0.0, 0.0);
        let max = Vec3::new(1001.0, 1.0, 1.0);
        assert!(chunk_within(min, max, Vec3::ZERO, 1000.0));
        assert!(!chunk_within(min, max, Vec3::ZERO, 998.0));
        assert!(chunk_within(min, max, Vec3::new(1000.0, 0.0, 0.0), 1.0));
    }

    #[test]
    fn auto_scale_aims_at_the_new_scene_pixel_budget() {
        let (width, height) = (1920, 1008);
        let scale = auto_render_scale(width, height);
        let (scene_width, scene_height) = scaled_extent(width, height, scale);
        let pixels = scene_width as f32 * scene_height as f32;
        assert!(
            (pixels - 1_600_000.0).abs() < 20_000.0,
            "{scene_width}x{scene_height} = {pixels}"
        );
        assert_eq!(auto_render_scale(1280, 720), 1.0);
    }

    #[test]
    fn shadow_defaults_are_disabled_until_requested() {
        let globals = SceneGlobals::from_atmosphere(&Atmosphere::default());
        assert!((globals.shadow_params[0] - 1.0 / SHADOW_MAP_SIZE as f32).abs() < 1e-9);
        assert!(globals.shadow_params[1] > 0.0);
        assert_eq!(globals.shadow_params[3], 0.0);
    }
}
