//! Animaya (skeletal) animation decoding.
//!
//! Modern OSRS NPCs use Animaya sequences instead of the classic vertex-group
//! frames in [`crate::sequence`]. The sequence's `anim_maya_id` points at an
//! archive in cache index 22; its first file describes curves for a skeleton
//! stored in the tail of a framemap (index 1). The model carries per-vertex
//! bone weights, so a posed frame is a weighted sum of bone matrices rather
//! than a list of group transforms.
//!
//! The layout and curve targets follow the OpenRS/OSRS client's `Animaya`,
//! `Skeleton` and `Frames` classes; the field names below keep that lineage.
//! Values are evaluated with linear interpolation between keyframes, which is
//! visually indistinguishable at the engine's 30 Hz combat cadence and keeps
//! the decoder free of the client's full cubic-tangent easing machinery.

use crate::buffer::Buffer;
use crate::error::{Error, Result};
use crate::model::Model;
use crate::store::Cache;

/// Cache index holding Animaya archives.
pub const ANIMAYA_INDEX: u32 = 22;
/// Number of channels a bone or matrix can animate: rotate, translate, scale.
const CHANNELS: usize = 9;

/// Column-major 4x4 matrix using the client's element order (translation at
/// 12..14). Multiplication and inversion mirror the reference client so bone
/// hierarchies compose the same way as in OSRS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4 {
    pub v: [f32; 16],
}

impl Default for Mat4 {
    fn default() -> Self {
        Self::identity()
    }
}

impl Mat4 {
    pub fn identity() -> Self {
        let mut v = [0.0; 16];
        v[0] = 1.0;
        v[5] = 1.0;
        v[10] = 1.0;
        v[15] = 1.0;
        Self { v }
    }

    pub fn zero() -> Self {
        Self { v: [0.0; 16] }
    }

    pub fn from_slice(values: &[f32; 16]) -> Self {
        Self { v: *values }
    }

    pub fn set_scale(x: f32, y: f32, z: f32) -> Self {
        let mut out = Self::identity();
        out.v[0] = x;
        out.v[5] = y;
        out.v[10] = z;
        out
    }

    /// Mirror the reference `Matrix.multiply`: `self = self * other`.
    pub fn multiply(&mut self, other: &Self) {
        let a = self.v;
        let b = other.v;
        self.v = [
            a[1] * b[4] + a[0] * b[0] + a[2] * b[8] + a[3] * b[12],
            a[3] * b[13] + a[2] * b[9] + a[1] * b[5] + b[1] * a[0],
            b[10] * a[2] + b[2] * a[0] + b[6] * a[1] + a[3] * b[14],
            b[7] * a[1] + b[3] * a[0] + a[2] * b[11] + b[15] * a[3],
            b[7] * a[12] + b[6] * a[8] + a[4] * b[0] + a[5] * b[4],
            b[7] * a[13] + b[9] * a[6] + a[5] * b[5] + b[1] * a[4],
            b[6] * a[10] + a[5] * b[6] + a[4] * b[2] + b[14] * a[7],
            b[15] * a[7] + a[4] * b[3] + b[7] * a[5] + a[6] * b[11],
            b[12] * a[11] + b[0] * a[8] + a[9] * b[4] + a[10] * b[8],
            b[13] * a[11] + b[9] * a[10] + a[5] * b[9] + b[1] * a[8],
            a[11] * b[14] + b[10] * a[10] + a[8] * b[2] + b[6] * a[9],
            b[11] * a[10] + b[7] * a[9] + a[8] * b[3] + b[15] * a[11],
            a[15] * b[12] + a[13] * b[4] + b[0] * a[12] + a[14] * b[8],
            a[14] * b[9] + a[12] * b[1] + b[5] * a[13] + b[13] * a[15],
            a[14] * b[10] + b[6] * a[13] + a[12] * b[2] + a[15] * b[14],
            b[15] * a[15] + a[14] * b[11] + a[13] * b[7] + a[12] * b[3],
        ];
    }

    /// Multiply by the rotation encoded in a quaternion (the client's
    /// `Matrix.rotate`), writing the upper-left 3x3 block.
    pub fn rotate(&mut self, q: Quaternion) {
        let (x, y, z, w) = (q.x, q.y, q.z, q.w);
        let (w2, wx, yw, zw) = (w * w, w * x, y * w, z * w);
        let (xx, yx, xz, yy, zy, zz) = (x * x, y * x, x * z, y * y, z * y, z * z);
        self.v = [
            xx + w2 - zz - yy,
            yx + yx + zw + zw,
            xz - yw - yw + xz,
            0.0,
            yx + (yx - zw - zw),
            yy + w2 - xx - zz,
            wx + wx + zy + zy,
            0.0,
            xz + xz + yw + yw,
            zy + (zy - wx - wx),
            zz + w2 - yy - xx,
            0.0,
            self.v[12],
            self.v[13],
            self.v[14],
            self.v[15],
        ];
    }

    /// Euler angles recovered from the inverse bind matrix, as in the
    /// client's `Matrix.getRotation`.
    pub fn get_rotation(&self) -> [f32; 3] {
        let m = self.v;
        let x = -m[6].asin();
        let cos = x.cos();
        if cos.abs() > 0.005 {
            [x, m[2].atan2(m[10]), m[4].atan2(m[5])]
        } else if m[6] < 0.0 {
            [x, m[1].atan2(m[0]), 0.0]
        } else {
            [x, -m[1].atan2(m[0]), 0.0]
        }
    }

    pub fn translation(&self) -> [f32; 3] {
        [self.v[12], self.v[13], self.v[14]]
    }

    /// Column lengths of the upper-left 3x3 block.
    pub fn vector_magnitudes(&self) -> [f32; 3] {
        [
            (self.v[0] * self.v[0] + self.v[1] * self.v[1] + self.v[2] * self.v[2]).sqrt(),
            (self.v[4] * self.v[4] + self.v[5] * self.v[5] + self.v[6] * self.v[6]).sqrt(),
            (self.v[8] * self.v[8] + self.v[9] * self.v[9] + self.v[10] * self.v[10]).sqrt(),
        ]
    }

    /// Invert with the same cofactor layout as the reference client.
    pub fn inverse(&self) -> Self {
        let m = self.v;
        let determinant = m[12] * m[3] * m[6] * m[9]
            + (m[10] * m[3] * m[4] * m[13]
                + (m[1] * m[6] * m[8] * m[15] + m[5] * m[0] * m[10] * m[15]
                    - m[5] * m[0] * m[11] * m[14]
                    - m[0] * m[6] * m[9] * m[15]
                    + m[6] * m[0] * m[11] * m[13]
                    + m[14] * m[9] * m[7] * m[0]
                    - m[10] * m[7] * m[0] * m[13]
                    - m[10] * m[1] * m[4] * m[15]
                    + m[14] * m[4] * m[1] * m[11]
                    - m[12] * m[11] * m[6] * m[1]
                    - m[7] * m[1] * m[8] * m[14]
                    + m[12] * m[7] * m[1] * m[10]
                    + m[9] * m[4] * m[2] * m[15]
                    - m[13] * m[4] * m[2] * m[11]
                    - m[15] * m[5] * m[2] * m[8]
                    + m[2] * m[5] * m[11] * m[12]
                    + m[13] * m[8] * m[7] * m[2]
                    - m[9] * m[7] * m[2] * m[12]
                    - m[14] * m[3] * m[4] * m[9]))
            + m[14] * m[8] * m[5] * m[3]
            - m[5] * m[3] * m[10] * m[12]
            - m[3] * m[6] * m[8] * m[13];
        if determinant.abs() < 1e-12 {
            return Self::identity();
        }
        let d = 1.0 / determinant;
        Self {
            v: [
                d * (m[14] * m[9] * m[7]
                    + m[13] * m[6] * m[11]
                    + (m[10] * m[5] * m[15] - m[11] * m[5] * m[14] - m[15] * m[9] * m[6])
                    - m[13] * m[7] * m[10]),
                d * (m[3] * m[10] * m[13]
                    + (m[15] * -m[1] * m[10] + m[14] * m[11] * m[1] + m[15] * m[9] * m[2]
                        - m[13] * m[2] * m[11]
                        - m[3] * m[9] * m[14])),
                d * (m[2] * m[7] * m[13]
                    + (m[15] * m[6] * m[1] - m[1] * m[7] * m[14] - m[5] * m[2] * m[15])
                    + m[3] * m[5] * m[14]
                    - m[13] * m[3] * m[6]),
                d * (-m[6] * m[1] * m[11] + m[10] * m[1] * m[7] + m[11] * m[2] * m[5]
                    - m[2] * m[7] * m[9]
                    - m[10] * m[3] * m[5]
                    + m[9] * m[3] * m[6]),
                d * (m[12] * m[7] * m[10]
                    + (m[14] * m[4] * m[11] + -m[4] * m[10] * m[15] + m[8] * m[6] * m[15]
                        - m[12] * m[11] * m[6]
                        - m[7] * m[8] * m[14])),
                d * (m[12] * m[2] * m[11]
                    + (m[15] * m[0] * m[10] - m[14] * m[11] * m[0] - m[8] * m[2] * m[15])
                    + m[14] * m[3] * m[8]
                    - m[12] * m[10] * m[3]),
                d * (m[4] * m[2] * m[15] + m[15] * m[6] * -m[0] + m[14] * m[0] * m[7]
                    - m[2] * m[7] * m[12]
                    - m[14] * m[4] * m[3]
                    + m[6] * m[3] * m[12]),
                d * (m[11] * m[0] * m[6] - m[10] * m[0] * m[7] - m[11] * m[4] * m[2]
                    + m[7] * m[2] * m[8]
                    + m[3] * m[4] * m[10]
                    - m[8] * m[3] * m[6]),
                d * (m[13] * m[8] * m[7] + m[15] * m[9] * m[4]
                    - m[4] * m[11] * m[13]
                    - m[5] * m[8] * m[15]
                    + m[12] * m[11] * m[5]
                    - m[7] * m[9] * m[12]),
                d * (-m[0] * m[9] * m[15] + m[13] * m[11] * m[0] + m[8] * m[1] * m[15]
                    - m[11] * m[1] * m[12]
                    - m[8] * m[3] * m[13]
                    + m[12] * m[9] * m[3]),
                d * (m[3] * m[4] * m[13]
                    + m[1] * m[7] * m[12]
                    + (m[0] * m[5] * m[15] - m[13] * m[0] * m[7] - m[4] * m[1] * m[15])
                    - m[3] * m[5] * m[12]),
                d * (m[0] * m[7] * m[9] + -m[0] * m[5] * m[11] + m[11] * m[1] * m[4]
                    - m[8] * m[7] * m[1]
                    - m[9] * m[3] * m[4]
                    + m[8] * m[3] * m[5]),
                d * (m[12] * m[9] * m[6]
                    + (m[14] * m[9] * -m[4] + m[4] * m[10] * m[13] + m[14] * m[8] * m[5]
                        - m[5] * m[10] * m[12]
                        - m[6] * m[8] * m[13])),
                d * (m[2] * m[8] * m[13]
                    + m[12] * m[1] * m[10]
                    + (m[14] * m[9] * m[0] - m[10] * m[0] * m[13] - m[1] * m[8] * m[14])
                    - m[2] * m[9] * m[12]),
                d * (m[5] * m[2] * m[12]
                    + (m[4] * m[1] * m[14] + -m[0] * m[5] * m[14] + m[13] * m[6] * m[0]
                        - m[12] * m[1] * m[6]
                        - m[4] * m[2] * m[13])),
                d * (m[9] * m[4] * m[2]
                    + m[8] * m[1] * m[6]
                    + (m[5] * m[0] * m[10] - m[9] * m[0] * m[6] - m[10] * m[1] * m[5])),
            ],
        }
    }

    /// Transform a cache-space vertex (cache Y is negative up) into the same
    /// space the classic frame path returns.
    pub fn transform_cache_vertex(&self, x: i32, y: i32, z: i32) -> [f32; 3] {
        let (x, y, z) = (x as f32, -(y as f32), z as f32);
        let v = self.v;
        [
            v[0] * x + v[4] * y + v[8] * z + v[12],
            -(v[1] * x + v[5] * y + v[9] * z + v[13]),
            -(v[2] * x + v[6] * y + v[10] * z + v[14]),
        ]
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Quaternion {
    x: f32,
    y: f32,
    z: f32,
    w: f32,
}

impl Default for Quaternion {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 1.0,
        }
    }
}

impl Quaternion {
    fn rotation(x: f32, y: f32, z: f32, angle: f32) -> Self {
        let (sin, cos) = (angle * 0.5).sin_cos();
        Self {
            x: x * sin,
            y: y * sin,
            z: z * sin,
            w: cos,
        }
    }

    fn multiply(&mut self, other: Self) {
        *self = Self {
            x: self.z * other.y + self.w * other.x + self.x * other.w - other.z * self.y,
            y: self.w * other.y + (other.w * self.y - self.z * other.x) + self.x * other.z,
            z: self.y * other.x + self.z * other.w - other.y * self.x + other.z * self.w,
            w: self.w * other.w - other.x * self.x - other.y * self.y - other.z * self.z,
        };
    }
}

#[derive(Debug, Clone, Copy)]
struct CurvePoint {
    time: i16,
    value: f32,
}

/// A scalar animation channel. The client stores cubic tangents; linear
/// interpolation is enough at combat cadence and keeps the decoder simple.
#[derive(Debug, Clone, Default)]
struct Curve {
    points: Vec<CurvePoint>,
    cyclic: bool,
    first: f32,
    last: f32,
}

impl Curve {
    fn load(b: &mut Buffer<'_>) -> Result<Self> {
        let count = b.read_u16()? as usize;
        b.read_u8()?;
        let _start_mode = b.read_u8()?;
        let _end_mode = b.read_u8()?;
        let cyclic = b.read_u8()? != 0;
        let mut points = Vec::with_capacity(count);
        for _ in 0..count {
            let time = b.read_i16()?;
            let value = b.read_f32()?;
            // Two in-tangents and two out-tangents; kept for format fidelity.
            b.read_f32()?;
            b.read_f32()?;
            b.read_f32()?;
            b.read_f32()?;
            points.push(CurvePoint { time, value });
        }
        points.sort_by_key(|point| point.time);
        let (first, last) = points
            .first()
            .zip(points.last())
            .map(|(a, z)| (a.value, z.value))
            .unwrap_or_default();
        Ok(Self {
            points,
            cyclic,
            first,
            last,
        })
    }

    fn eval(&self, at: i32) -> f32 {
        let Some(first) = self.points.first() else {
            return 0.0;
        };
        if at <= first.time as i32 {
            return self.first;
        }
        let Some(last) = self.points.last() else {
            return 0.0;
        };
        if at >= last.time as i32 {
            return if self.cyclic { self.first } else { self.last };
        }
        let mut index = 0;
        while index + 1 < self.points.len() && self.points[index + 1].time as i32 <= at {
            index += 1;
        }
        let a = self.points[index];
        let b = self.points[index + 1];
        let span = (b.time - a.time) as f32;
        if span.abs() < f32::EPSILON {
            return b.value;
        }
        let t = ((at - a.time as i32) as f32 / span).clamp(0.0, 1.0);
        a.value + (b.value - a.value) * t
    }

    /// Same evaluation for a fractional frame; used to interpolate poses.
    fn eval_float(&self, at: f32) -> f32 {
        let floor = at.floor();
        let a = self.eval(floor as i32);
        let b = self.eval(floor as i32 + 1);
        a + (b - a) * (at - floor)
    }
}

#[derive(Debug, Clone)]
struct Bone {
    parent: i16,
    bind: Vec<Mat4>,
    magnitudes: Vec<[f32; 3]>,
    rotations: Vec<[f32; 3]>,
    translations: Vec<[f32; 3]>,
}

impl Bone {
    fn load(b: &mut Buffer<'_>, matrices: usize) -> Result<Self> {
        let parent = b.read_i16()?;
        let mut bind = Vec::with_capacity(matrices);
        for _ in 0..matrices {
            let mut m = [0.0; 16];
            for value in &mut m {
                *value = b.read_f32()?;
            }
            bind.push(Mat4::from_slice(&m));
            // Three auxiliary floats per matrix in the cache; the client's
            // base scale comes from the bind matrix itself, not these.
            b.read_f32()?;
            b.read_f32()?;
            b.read_f32()?;
        }
        let magnitudes = bind.iter().map(Mat4::vector_magnitudes).collect();
        let rotations = bind
            .iter()
            .map(|matrix| matrix.inverse().get_rotation())
            .collect();
        let translations = bind.iter().map(|matrix| matrix.translation()).collect();
        Ok(Self {
            parent,
            bind,
            magnitudes,
            rotations,
            translations,
        })
    }

    fn local_pose(
        &self,
        mode: usize,
        curves: Option<&[Option<Curve>; CHANNELS]>,
        frame: f32,
    ) -> Mat4 {
        let channel = |slot: usize, base: f32| {
            curves
                .and_then(|channels| channels[slot].as_ref())
                .map_or(base, |curve| curve.eval_float(frame))
        };
        let rotation = [
            channel(0, self.rotations[mode][0]),
            channel(1, self.rotations[mode][1]),
            channel(2, self.rotations[mode][2]),
        ];
        let translation = [
            channel(3, self.translations[mode][0]),
            channel(4, self.translations[mode][1]),
            channel(5, self.translations[mode][2]),
        ];
        let scale = [
            channel(6, self.magnitudes[mode][0]),
            channel(7, self.magnitudes[mode][1]),
            channel(8, self.magnitudes[mode][2]),
        ];
        let mut q = Quaternion::default();
        q.multiply(Quaternion::rotation(0.0, 0.0, 1.0, rotation[2]));
        q.multiply(Quaternion::rotation(1.0, 0.0, 0.0, rotation[0]));
        q.multiply(Quaternion::rotation(0.0, 1.0, 0.0, rotation[1]));
        let mut matrix = Mat4::default();
        matrix.rotate(q);
        let scaled = Mat4::set_scale(scale[0], scale[1], scale[2]);
        matrix.multiply(&scaled);
        matrix.v[12] = translation[0];
        matrix.v[13] = translation[1];
        matrix.v[14] = translation[2];
        matrix
    }
}

#[derive(Debug, Clone, Default)]
struct Skeleton {
    bones: Vec<Bone>,
}

impl Skeleton {
    fn load(b: &mut Buffer<'_>) -> Result<Self> {
        let count = b.read_u16()? as usize;
        if count == 0 {
            return Ok(Self::default());
        }
        let matrices = b.read_u8()? as usize;
        let mut bones = Vec::with_capacity(count);
        for _ in 0..count {
            bones.push(Bone::load(b, matrices)?);
        }
        Ok(Self { bones })
    }

    fn prepare(&self, mode: usize) -> Vec<Mat4> {
        let mut bind_world = vec![Mat4::default(); self.bones.len()];
        for (index, bone) in self.bones.iter().enumerate() {
            let parent = bone.parent;
            let parent_world = if parent >= 0 && (parent as usize) < index {
                Some(bind_world[parent as usize])
            } else {
                None
            };
            let mut matrix = bone.bind[mode];
            if let Some(parent) = parent_world {
                matrix.multiply(&parent);
            }
            bind_world[index] = matrix;
        }
        bind_world.iter().map(Mat4::inverse).collect()
    }

    fn pose(&self, mode: usize, curves: &BoneCurves, frame: f32) -> Vec<Mat4> {
        let mut world: Vec<Mat4> = self
            .bones
            .iter()
            .enumerate()
            .map(|(index, bone)| bone.local_pose(mode, curves.bones.get(index), frame))
            .collect();
        for index in 0..self.bones.len() {
            let parent = self.bones[index].parent;
            if parent >= 0 && (parent as usize) < index {
                let mut matrix = world[index];
                matrix.multiply(&world[parent as usize]);
                world[index] = matrix;
            }
        }
        world
    }

    fn skin(world: &[Mat4], bind_inverse: &[Mat4]) -> Vec<Mat4> {
        world
            .iter()
            .zip(bind_inverse)
            .map(|(world, bind)| {
                let mut matrix = *bind;
                matrix.multiply(world);
                matrix
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default)]
struct BoneCurves {
    bones: Vec<[Option<Curve>; CHANNELS]>,
}

/// Model-independent part of an Animaya clip. Positions are produced by
/// [`MayaClip::positions`] against a specific model's vertex weights.
#[derive(Debug, Clone)]
pub struct MayaClip {
    skeleton: Skeleton,
    curves: BoneCurves,
    mode: u8,
    frame_count: usize,
}

impl MayaClip {
    /// Number of frames in one pass of the animation.
    pub fn frame_count(&self) -> usize {
        self.frame_count
    }

    /// Load the Animaya archive and its skeleton for a sequence.
    pub fn load(cache: &Cache, sequence: &crate::sequence::Sequence) -> Result<Self> {
        if sequence.anim_maya_id < 0 {
            return Err(Error::parse("sequence has no Animaya archive"));
        }
        let group = (sequence.anim_maya_id >> 16) as u32;
        let data = cache.file(ANIMAYA_INDEX, group, 0)?;
        let mut b = Buffer::new(&data);
        b.read_u8()?;
        let skeleton_id = b.read_u16()? as u32;
        b.read_u16()?;
        b.read_u16()?;
        let mode = b.read_u8()? as usize;
        let track_count = b.read_u16()? as usize;

        let mut curves = BoneCurves::default();
        let mut matrix_curves: Vec<[Option<Curve>; CHANNELS]> = Vec::new();
        for _ in 0..track_count {
            let target = b.read_u8()?;
            let index = b.read_short_smart()? as usize;
            let channel = animaya_channel(b.read_u8()?);
            let curve = Curve::load(&mut b)?;
            if channel == usize::MAX {
                continue;
            }
            if target == 1 {
                while curves.bones.len() <= index {
                    curves.bones.push(std::array::from_fn(|_| None));
                }
                curves.bones[index][channel] = Some(curve);
            } else {
                while matrix_curves.len() <= index {
                    matrix_curves.push(std::array::from_fn(|_| None));
                }
                matrix_curves[index][channel] = Some(curve);
            }
        }
        let _ = matrix_curves;

        let framemap_data = cache.group(1, skeleton_id)?.data;
        let mut framemap = Buffer::new(&framemap_data);
        let length = framemap.read_u8()? as usize;
        framemap.skip(length)?;
        let mut counts = Vec::with_capacity(length);
        for _ in 0..length {
            counts.push(framemap.read_u8()? as usize);
        }
        for count in counts {
            framemap.skip(count)?;
        }
        let skeleton = Skeleton::load(&mut framemap)?;
        let frame_count = if sequence.maya_end > 0 {
            sequence.maya_end as usize
        } else {
            sequence.maya_start as usize
        }
        .max(1);

        Ok(Self {
            skeleton,
            curves,
            mode: mode as u8,
            frame_count,
        })
    }

    /// Cache-space vertex positions at `time_ms` for a model with Animaya
    /// skin weights. Vertices without weights stay at their authored pose.
    pub fn positions(
        &self,
        model: &Model,
        time_ms: f32,
        a: &mut Vec<[f32; 3]>,
        b: &mut Vec<[f32; 3]>,
    ) {
        let pass = (self.frame_count as f32 * 20.0).max(20.0);
        let time = time_ms.rem_euclid(pass);
        let frame = time / 20.0;
        let next = (frame.floor() as usize + 1) % self.frame_count;
        self.pose_into(model, frame.floor(), a);
        self.pose_into(model, next as f32, b);
        let t = frame - frame.floor();
        for (p, q) in a.iter_mut().zip(b.iter()) {
            p[0] += (q[0] - p[0]) * t;
            p[1] += (q[1] - p[1]) * t;
            p[2] += (q[2] - p[2]) * t;
        }
    }

    fn pose_into(&self, model: &Model, frame: f32, out: &mut Vec<[f32; 3]>) {
        let mode = self.mode as usize;
        let bind_inverse = self.skeleton.prepare(mode);
        let world = self.skeleton.pose(mode, &self.curves, frame);
        let bones = Skeleton::skin(&world, &bind_inverse);
        out.clear();
        out.reserve(model.vertex_count);
        for i in 0..model.vertex_count {
            let Some(groups) = model.animaya_groups.as_ref().and_then(|all| all.get(i)) else {
                out.push([
                    model.vertex_x[i] as f32,
                    model.vertex_y[i] as f32,
                    model.vertex_z[i] as f32,
                ]);
                continue;
            };
            let weights = model
                .animaya_scales
                .as_ref()
                .and_then(|all| all.get(i))
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let mut matrix = Mat4::zero();
            for (&bone, &weight) in groups.iter().zip(weights.iter()) {
                if let Some(bone) = bones.get(bone as usize) {
                    let scale = weight as f32 / 255.0;
                    let mut skin = *bone;
                    skin.multiply(&Mat4::set_scale(scale, scale, scale));
                    for (dst, src) in matrix.v.iter_mut().zip(skin.v) {
                        *dst += src;
                    }
                }
            }
            out.push(matrix.transform_cache_vertex(
                model.vertex_x[i],
                model.vertex_y[i],
                model.vertex_z[i],
            ));
        }
    }
}

/// Map the client's channel enum to a 0..8 slot; `usize::MAX` means "unused".
fn animaya_channel(value: u8) -> usize {
    match value {
        1 => 0,
        2 => 1,
        3 => 2,
        4 => 3,
        5 => 4,
        6 => 5,
        7 => 6,
        8 => 7,
        9 => 8,
        10 => 0,
        11 => 1,
        12 => 2,
        13 => 3,
        14 => 4,
        15 => 5,
        16 => 0,
        _ => usize::MAX,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affine_matrix_inverse_round_trips_a_point() {
        let mut matrix = Mat4::set_scale(2.0, 3.0, 4.0);
        matrix.multiply(&Mat4::set_scale(0.5, 0.25, 0.125));
        let inverse = matrix.inverse();
        let mut product = matrix;
        product.multiply(&inverse);
        assert!((product.v[0] - 1.0).abs() < 1e-4);
        assert!((product.v[5] - 1.0).abs() < 1e-4);
        assert!((product.v[10] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn affine_matrix_inverse_round_trips_translation_and_scale() {
        let mut matrix = Mat4::identity();
        matrix.v[12] = 3.0;
        matrix.v[13] = 4.0;
        matrix.v[14] = 5.0;
        matrix.multiply(&Mat4::set_scale(2.0, 3.0, 4.0));
        let mut product = matrix.inverse();
        product.multiply(&matrix);
        for i in 0..16 {
            let identity = if i % 5 == 0 { 1.0 } else { 0.0 };
            assert!(
                (product.v[i] - identity).abs() < 1e-3,
                "{i}: {}",
                product.v[i]
            );
        }
    }

    #[test]
    fn curves_interpolate_between_keyframes_and_clamp_ends() {
        let curve = Curve {
            points: vec![
                CurvePoint {
                    time: 0,
                    value: 0.0,
                },
                CurvePoint {
                    time: 10,
                    value: 2.0,
                },
            ],
            cyclic: false,
            first: 0.0,
            last: 2.0,
        };
        assert_eq!(curve.eval(-5), 0.0);
        assert_eq!(curve.eval(5), 1.0);
        assert_eq!(curve.eval(20), 2.0);
    }

    #[test]
    fn animaya_channel_maps_rotation_translation_and_scale() {
        assert_eq!(animaya_channel(1), 0);
        assert_eq!(animaya_channel(4), 3);
        assert_eq!(animaya_channel(9), 8);
        assert_eq!(animaya_channel(0), usize::MAX);
    }
}
