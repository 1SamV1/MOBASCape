use std::collections::HashMap;

use crate::animaya::MayaClip;
use crate::buffer::Buffer;
use crate::error::{Error, Result};
use crate::store::Cache;

#[derive(Debug, Clone, Default)]
pub struct Sequence {
    pub id: u32,
    pub frame_ids: Vec<u32>,
    pub frame_lengths: Vec<u16>,
    pub frame_step: u16,
    pub max_loops: u8,
    pub forced_priority: u8,
    pub priority: i32,
    pub stretches: bool,
    pub anim_maya_id: i32,
    pub maya_start: u16,
    pub maya_end: u16,
    pub vertical_offset: i8,
    pub debug_name: String,
    /// Sounds keyed by frame index (opcode 14).
    pub sounds: Vec<FrameSound>,
}

/// A sound effect a sequence plays when it reaches `frame`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameSound {
    pub frame: u16,
    /// Sound effect id (cache index 4 group).
    pub id: u16,
    pub loops: u8,
    /// Audible distance in tiles.
    pub range: u8,
    pub retain: u8,
    pub weight: u8,
}

impl Sequence {
    pub fn load(id: u32, data: &[u8]) -> Result<Self> {
        let mut def = Self {
            id,
            frame_step: 0,
            max_loops: 99,
            forced_priority: 5,
            priority: -1,
            anim_maya_id: -1,
            ..Default::default()
        };
        let mut b = Buffer::new(data);

        loop {
            let opcode = b.read_u8()?;
            if opcode == 0 {
                break;
            }
            match opcode {
                1 => {
                    let count = b.read_u16()? as usize;
                    def.frame_lengths = Vec::with_capacity(count);
                    for _ in 0..count {
                        def.frame_lengths.push(b.read_u16()?);
                    }
                    def.frame_ids = Vec::with_capacity(count);
                    for _ in 0..count {
                        def.frame_ids.push(b.read_u16()? as u32);
                    }
                    for i in 0..count {
                        def.frame_ids[i] |= (b.read_u16()? as u32) << 16;
                    }
                }
                2 => def.frame_step = b.read_u16()?,
                3 => {
                    let count = b.read_u8()? as usize;
                    for _ in 0..count {
                        b.read_u8()?;
                    }
                }
                4 => def.stretches = true,
                5 => def.forced_priority = b.read_u8()?,
                6 | 7 => {
                    b.read_u16()?;
                }
                8 => def.max_loops = b.read_u8()?,
                9 => {
                    b.read_u8()?;
                }
                10 => def.priority = b.read_u8()? as i32,
                11 => {
                    b.read_u8()?;
                }
                12 => {
                    let count = b.read_u8()? as usize;
                    for _ in 0..count {
                        b.read_u16()?;
                    }
                    for _ in 0..count {
                        b.read_u16()?;
                    }
                }
                13 => def.anim_maya_id = b.read_i32()?,
                14 => {
                    let count = b.read_u16()? as usize;
                    for _ in 0..count {
                        def.sounds.push(FrameSound {
                            frame: b.read_u16()?,
                            id: b.read_u16()?,
                            loops: b.read_u8()?,
                            range: b.read_u8()?,
                            retain: b.read_u8()?,
                            weight: b.read_u8()?,
                        });
                    }
                }
                15 => {
                    def.maya_start = b.read_u16()?;
                    def.maya_end = b.read_u16()?;
                }
                16 => def.vertical_offset = b.read_i8()?,
                17 => {
                    let count = b.read_u8()? as usize;
                    for _ in 0..count {
                        b.read_u8()?;
                    }
                }
                18 => def.debug_name = b.read_string()?,
                19 => {}
                other => {
                    return Err(Error::parse(format!(
                        "sequence {id}: unknown opcode {other} at offset {}",
                        b.pos()
                    )));
                }
            }
        }

        Ok(def)
    }

    /// Start time of frame `index` in milliseconds (one cache tick is
    /// 20 ms, and a zero-length frame still lasts one tick, as in
    /// [`AnimationClip::loop_ms`]).
    pub fn frame_start_ms(&self, index: usize) -> f32 {
        self.frame_lengths
            .iter()
            .take(index)
            .map(|&length| length.max(1) as f32 * 20.0)
            .sum()
    }

    /// The frame sounds whose frame starts in `[from_ms, to_ms)`. With
    /// `looping`, times wrap around one pass of the sequence, so a looping
    /// walk cycle replays its footsteps; a span longer than a pass plays each
    /// sound once. A one-shot sequence only plays sounds inside its length.
    pub fn sounds_between(&self, from_ms: f32, to_ms: f32, looping: bool) -> Vec<FrameSound> {
        if self.sounds.is_empty() || to_ms <= from_ms {
            return Vec::new();
        }
        let pass = self.frame_start_ms(self.frame_lengths.len()).max(1.0);
        let (from, to) = if looping {
            let from = from_ms.rem_euclid(pass);
            (from, from + (to_ms - from_ms).min(pass))
        } else {
            (from_ms, to_ms)
        };
        self.sounds
            .iter()
            .filter(|sound| (sound.frame as usize) < self.frame_lengths.len().max(1))
            .filter(|sound| {
                let start = self.frame_start_ms(sound.frame as usize);
                let hit = |t: f32| t >= from && t < to;
                hit(start) || (looping && hit(start + pass))
            })
            .copied()
            .collect()
    }
}

#[derive(Debug, Clone, Default)]
pub struct AnimationClip {
    pub sequence: Sequence,
    pub frames: Vec<Frame>,
    pub framemaps: Vec<Framemap>,
    /// Skeletal animation data, when the sequence uses Animaya instead of
    /// classic vertex-group frames.
    pub maya: Option<MayaClip>,
}

impl AnimationClip {
    /// Duration of one pass through the clip in milliseconds.
    pub fn loop_ms(&self) -> f32 {
        if let Some(maya) = &self.maya {
            return (maya.frame_count() as f32 * 20.0).max(20.0);
        }
        self.sequence
            .frame_lengths
            .iter()
            .map(|&length| length.max(1) as f32 * 20.0)
            .sum::<f32>()
            .max(1.0)
    }

    /// Damp the sideways component of every rotation key. Rotations around
    /// the cache X axis are left alone so limbs still swing forward and back;
    /// the Y/Z components are the torso twist and side lean that can look
    /// extreme on large models.
    pub fn damp_side_rotation(&mut self, factor: f32) {
        let factor = factor.clamp(0.0, 1.0);
        for frame in &mut self.frames {
            let Some(framemap) = self
                .framemaps
                .iter()
                .find(|framemap| framemap.id == frame.framemap_id as u32)
            else {
                continue;
            };
            for (index, &group) in frame.index_frame_ids.iter().enumerate() {
                if framemap.types.get(group as usize).copied() != Some(2) {
                    continue;
                }
                frame.translator_y[index] = (frame.translator_y[index] as f32 * factor) as i32;
                frame.translator_z[index] = (frame.translator_z[index] as f32 * factor) as i32;
            }
        }
    }

    /// Scale translation and rotation keys whose frame-map targets lie
    /// entirely inside `groups`. Used to freeze a character's arm swing while
    /// leaving the torso, head and legs on the same clip.
    pub fn scale_group_transforms(&mut self, groups: &[u8], factor: f32) {
        let factor = factor.clamp(0.0, 1.0);
        for frame in &mut self.frames {
            let Some(framemap) = self
                .framemaps
                .iter()
                .find(|framemap| framemap.id == frame.framemap_id as u32)
            else {
                continue;
            };
            for (index, &group) in frame.index_frame_ids.iter().enumerate() {
                let Some(mapped) = framemap.frame_maps.get(group as usize) else {
                    continue;
                };
                if mapped.is_empty()
                    || !mapped
                        .iter()
                        .all(|model_group| groups.contains(model_group))
                {
                    continue;
                }
                // Origins (0) are pivots, not animation; keep them intact.
                if !matches!(framemap.types.get(group as usize).copied(), Some(1 | 2)) {
                    continue;
                }
                frame.translator_x[index] = (frame.translator_x[index] as f32 * factor) as i32;
                frame.translator_y[index] = (frame.translator_y[index] as f32 * factor) as i32;
                frame.translator_z[index] = (frame.translator_z[index] as f32 * factor) as i32;
            }
        }
    }

    pub fn load(cache: &Cache, sequence_id: u32) -> Result<Self> {
        let sequence_data = cache.file(2, 12, sequence_id)?;
        let sequence = Sequence::load(sequence_id, &sequence_data)?;

        let mut frames = Vec::with_capacity(sequence.frame_ids.len());
        let mut framemaps = Vec::with_capacity(sequence.frame_ids.len());
        let mut framemap_cache: HashMap<u32, Framemap> = HashMap::new();

        for &frame_id in &sequence.frame_ids {
            let archive_id = frame_id >> 16;
            let file_id = frame_id & 0xffff;
            let frame_data = cache.file(0, archive_id, file_id)?;
            if frame_data.len() < 3 {
                return Err(Error::parse(format!(
                    "sequence {sequence_id}: frame {frame_id} too short"
                )));
            }
            let framemap_id = u16::from_be_bytes([frame_data[0], frame_data[1]]) as u32;
            let framemap = if let Some(framemap) = framemap_cache.get(&framemap_id) {
                framemap.clone()
            } else {
                let group = cache.group(1, framemap_id)?;
                let framemap = Framemap::load(framemap_id, &group.data)?;
                framemap_cache.insert(framemap_id, framemap.clone());
                framemap
            };
            let frame = Frame::load(file_id, &framemap, &frame_data)?;
            frames.push(frame);
            framemaps.push(framemap);
        }

        let maya = if sequence.anim_maya_id >= 0 {
            match MayaClip::load(cache, &sequence) {
                Ok(clip) => Some(clip),
                Err(err) => {
                    tracing::warn!("sequence {sequence_id}: Animaya load failed: {err:#}");
                    None
                }
            }
        } else {
            None
        };

        Ok(Self {
            sequence,
            frames,
            framemaps,
            maya,
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct Framemap {
    pub id: u32,
    pub length: u8,
    pub types: Vec<u8>,
    pub frame_maps: Vec<Vec<u8>>,
}

impl Framemap {
    pub fn load(id: u32, data: &[u8]) -> Result<Self> {
        let mut b = Buffer::new(data);
        let length = b.read_u8()?;
        let mut types = Vec::with_capacity(length as usize);
        for _ in 0..length {
            types.push(b.read_u8()?);
        }
        let mut frame_maps = Vec::with_capacity(length as usize);
        for _ in 0..length {
            let count = b.read_u8()? as usize;
            frame_maps.push(vec![0u8; count]);
        }
        for map in &mut frame_maps {
            for value in map {
                *value = b.read_u8()?;
            }
        }
        Ok(Self {
            id,
            length,
            types,
            frame_maps,
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct Frame {
    pub id: u32,
    pub framemap_id: u16,
    pub index_frame_ids: Vec<u16>,
    pub translator_x: Vec<i32>,
    pub translator_y: Vec<i32>,
    pub translator_z: Vec<i32>,
    pub showing: bool,
}

impl Frame {
    pub fn load(id: u32, framemap: &Framemap, data: &[u8]) -> Result<Self> {
        let mut header = Buffer::new(data);
        let framemap_id = header.read_u16()?;
        let length = header.read_u8()? as usize;

        if framemap_id as u32 != framemap.id {
            return Err(Error::parse(format!(
                "frame {id}: framemap id {framemap_id} does not match {}",
                framemap.id
            )));
        }
        if length > framemap.types.len() {
            return Err(Error::parse(format!(
                "frame {id}: length {length} exceeds framemap {} types {}",
                framemap.id,
                framemap.types.len()
            )));
        }

        let mut flags = Buffer::new(data);
        flags.set_pos(3);
        let mut transforms = Buffer::new(data);
        transforms.set_pos(3 + length);

        let mut index_frame_ids = Vec::with_capacity(length + 1);
        let mut tx = Vec::with_capacity(length + 1);
        let mut ty = Vec::with_capacity(length + 1);
        let mut tz = Vec::with_capacity(length + 1);
        let mut last_i: i32 = -1;
        let mut showing = false;

        for i in 0..length {
            let flags_value = flags.read_u8()?;
            if flags_value == 0 {
                continue;
            }

            if framemap.types[i] != 0 {
                let mut found = false;
                let mut j = i as i32 - 1;
                while j > last_i {
                    if framemap.types[j as usize] == 0 {
                        index_frame_ids.push(j as u16);
                        tx.push(0);
                        ty.push(0);
                        tz.push(0);
                        found = true;
                        break;
                    }
                    j -= 1;
                }
                let _ = found;
            }

            index_frame_ids.push(i as u16);
            let default = if framemap.types[i] == 3 { 128 } else { 0 };
            tx.push(if flags_value & 1 != 0 {
                transforms.read_short_smart()?
            } else {
                default
            });
            ty.push(if flags_value & 2 != 0 {
                transforms.read_short_smart()?
            } else {
                default
            });
            tz.push(if flags_value & 4 != 0 {
                transforms.read_short_smart()?
            } else {
                default
            });

            last_i = i as i32;
            if framemap.types[i] == 5 {
                showing = true;
            }
        }

        if transforms.pos() != data.len() {
            return Err(Error::parse(format!(
                "frame {id}: {} bytes left after transforms",
                data.len().saturating_sub(transforms.pos())
            )));
        }

        Ok(Self {
            id,
            framemap_id,
            index_frame_ids,
            translator_x: tx,
            translator_y: ty,
            translator_z: tz,
            showing,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stomping_sequence() -> Sequence {
        // Four frames of 5 ticks (100 ms each): a 400 ms pass, with
        // footsteps on frames 1 and 3.
        let step = |frame, id| FrameSound {
            frame,
            id,
            ..Default::default()
        };
        Sequence {
            frame_lengths: vec![5, 5, 5, 5],
            sounds: vec![step(1, 10), step(3, 30)],
            ..Default::default()
        }
    }

    fn ids(sounds: Vec<FrameSound>) -> Vec<u16> {
        sounds.into_iter().map(|sound| sound.id).collect()
    }

    #[test]
    fn frame_sounds_fire_once_as_their_frame_starts() {
        let seq = stomping_sequence();
        assert_eq!(seq.frame_start_ms(3), 300.0);
        assert_eq!(ids(seq.sounds_between(0.0, 99.0, false)), Vec::<u16>::new());
        assert_eq!(ids(seq.sounds_between(90.0, 110.0, false)), vec![10]);
        assert_eq!(ids(seq.sounds_between(100.0, 120.0, false)), vec![10]);
        assert_eq!(
            ids(seq.sounds_between(120.0, 140.0, false)),
            Vec::<u16>::new()
        );
        assert_eq!(
            ids(seq.sounds_between(50.0, 50.0, false)),
            Vec::<u16>::new()
        );
    }

    #[test]
    fn looping_frame_sounds_wrap_but_one_shots_do_not() {
        let seq = stomping_sequence();
        // 390..510 wraps past the end of the pass into frame 1 again.
        assert_eq!(ids(seq.sounds_between(390.0, 510.0, true)), vec![10]);
        assert_eq!(ids(seq.sounds_between(2_290.0, 2_310.0, true)), vec![30]);
        assert_eq!(
            ids(seq.sounds_between(390.0, 510.0, false)),
            Vec::<u16>::new()
        );
        // A long hitch plays each footstep once, not a burst.
        assert_eq!(ids(seq.sounds_between(0.0, 5_000.0, true)), vec![10, 30]);
    }

    #[test]
    fn parses_framemap_and_frame() {
        let framemap = Framemap::load(0, &[2, 0, 0, 1, 1, 0, 1]).unwrap();
        assert_eq!(framemap.types, vec![0, 0]);
        assert_eq!(framemap.frame_maps, vec![vec![0], vec![1]]);

        let frame = Frame::load(0, &framemap, &[0, 0, 2, 1, 1, 0x40, 0x40]).unwrap();
        assert_eq!(frame.framemap_id, 0);
        assert_eq!(frame.index_frame_ids, vec![0, 1]);
        assert_eq!(frame.translator_x, vec![0, 0]);
    }

    #[test]
    fn group_transform_scale_can_freeze_arm_maps() {
        let framemap = Framemap {
            id: 0,
            length: 2,
            types: vec![2, 2],
            frame_maps: vec![vec![11, 12], vec![23]],
        };
        let frame = Frame {
            id: 0,
            framemap_id: 0,
            index_frame_ids: vec![0, 1],
            translator_x: vec![20, 20],
            translator_y: vec![10, 10],
            translator_z: vec![5, 5],
            showing: false,
        };
        let mut clip = AnimationClip {
            sequence: Sequence::default(),
            frames: vec![frame],
            framemaps: vec![framemap],
            maya: None,
        };
        clip.scale_group_transforms(&[11, 12], 0.0);
        assert_eq!(clip.frames[0].translator_x, vec![0, 20]);
        assert_eq!(clip.frames[0].translator_y, vec![0, 10]);
        assert_eq!(clip.frames[0].translator_z, vec![0, 5]);
    }

    #[test]
    fn damp_side_rotation_only_scales_y_and_z_rotation_keys() {
        let framemap = Framemap {
            id: 0,
            length: 2,
            types: vec![2, 1],
            frame_maps: vec![vec![0], vec![1]],
        };
        let frame = Frame {
            id: 0,
            framemap_id: 0,
            index_frame_ids: vec![0, 1],
            translator_x: vec![20, 20],
            translator_y: vec![100, 100],
            translator_z: vec![60, 60],
            showing: false,
        };
        let mut clip = AnimationClip {
            sequence: Sequence::default(),
            frames: vec![frame],
            framemaps: vec![framemap],
            maya: None,
        };

        clip.damp_side_rotation(0.25);

        // Entry 0 is a rotation, so its Y/Z angles shrink. Entry 1 is a
        // translation and must keep all three components.
        assert_eq!(clip.frames[0].translator_x, vec![20, 20]);
        assert_eq!(clip.frames[0].translator_y, vec![25, 100]);
        assert_eq!(clip.frames[0].translator_z, vec![15, 60]);
    }
}
