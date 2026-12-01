//! RuneScape's packed music format (cache index 6, and fanfares in index 11).
//!
//! The cache does not store music as MIDI. Each track is a column-oriented
//! package of opcodes, delta times and per-controller value streams. This
//! module rebuilds a standard MIDI file from it, following OpenRS's
//! `Track.java` (BSD-2-Clause), which is itself a port of the reference
//! client's `MidiDecoder`.
//!
//! The client parses the MIDI and synthesises it (`crates/client/src/music.rs`);
//! `rift-tools music` writes the same bytes to disk for auditioning.
//!
//! No music data is ever committed: tracks are read from the cache at runtime.

use crate::error::{Error, Result};
use crate::store::Cache;

/// Cache index holding the game's music tracks.
pub const MUSIC_INDEX: u32 = 6;
/// Cache index holding short fanfares and jingles.
pub const JINGLE_INDEX: u32 = 11;

const EVENT_END_OF_TRACK: u8 = 7;
const EVENT_SET_TEMPO: u8 = 23;

const NOTE_ON: u8 = 0;
const NOTE_OFF: u8 = 1;
const CONTROL_CHANGE: u8 = 2;
const PITCH_BEND: u8 = 3;
const CHANNEL_PRESSURE: u8 = 4;
const KEY_PRESSURE: u8 = 5;
const PROGRAM_CHANGE: u8 = 6;

const CONTROLLER_BANK_SELECT: i32 = 0;
const CONTROLLER_BANK_SELECT_LSB: i32 = 32;
const CONTROLLER_MODULATION_WHEEL: i32 = 1;
const CONTROLLER_MODULATION_WHEEL_LSB: i32 = 33;
const CONTROLLER_CHANNEL_VOLUME: i32 = 7;
const CONTROLLER_CHANNEL_VOLUME_LSB: i32 = 39;
const CONTROLLER_PAN: i32 = 10;
const CONTROLLER_PAN_LSB: i32 = 42;
const CONTROLLER_NRPN: i32 = 99;
const CONTROLLER_NRPN_LSB: i32 = 98;
const CONTROLLER_RPN: i32 = 101;
const CONTROLLER_RPN_LSB: i32 = 100;

/// One music track, decoded to a standard MIDI file.
#[derive(Debug, Clone)]
pub struct MusicTrack {
    pub id: u32,
    /// Standard MIDI file bytes (`MThd` ...).
    pub midi: Vec<u8>,
}

impl MusicTrack {
    /// Load and decode `id` from `index` (normally [`MUSIC_INDEX`]).
    pub fn load(cache: &Cache, index: u32, id: u32) -> Result<Self> {
        let data = cache.file(index, id, 0)?;
        Ok(Self {
            id,
            midi: decode(&data)?,
        })
    }

    /// Decode a track already read from the cache.
    pub fn decode(id: u32, data: &[u8]) -> Result<Self> {
        Ok(Self {
            id,
            midi: decode(data)?,
        })
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn u8(&mut self) -> Result<u8> {
        let byte = *self.data.get(self.pos).ok_or(Error::Eof(self.pos))?;
        self.pos += 1;
        Ok(byte)
    }

    fn varint(&mut self) -> Result<u32> {
        let mut value = 0u32;
        loop {
            let byte = self.u8()?;
            value = (value << 7) | (byte & 0x7f) as u32;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
    }
}

fn put_varint(out: &mut Vec<u8>, value: u32) {
    let mut started = false;
    for shift in (0..5).rev() {
        let part = ((value >> (shift * 7)) & 0x7f) as u8;
        if part != 0 || started || shift == 0 {
            started = true;
            out.push(if shift == 0 { part } else { part | 0x80 });
        }
    }
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn put_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_be_bytes());
}

/// Rebuild a standard MIDI file from one packed RuneScape music track.
pub fn decode(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() < 4 {
        return Err(Error::parse("music track shorter than its header"));
    }
    // The tail is a tiny header: track count, then ticks per quarter note.
    let tracks = data[data.len() - 3] as usize;
    let division = u16::from_be_bytes([data[data.len() - 2], data[data.len() - 1]]);
    if tracks == 0 || tracks > 32 {
        return Err(Error::parse(format!("music track count {tracks}")));
    }
    if division == 0 {
        return Err(Error::parse("music track division is zero"));
    }

    let mut r = Reader::new(data);

    // Pass one: one opcode per event, grouped by track. Count each kind so
    // the column offsets further in can be found without a directory.
    let mut tempos = 0usize;
    let mut controls = 0usize;
    let mut note_ons = 0usize;
    let mut note_offs = 0usize;
    let mut wheels = 0usize;
    let mut channel_pressures = 0usize;
    let mut key_pressures = 0usize;
    let mut programs = 0usize;

    for _ in 0..tracks {
        loop {
            let opcode = r.u8()?;
            if opcode == EVENT_END_OF_TRACK {
                break;
            }
            if opcode == EVENT_SET_TEMPO {
                tempos += 1;
                continue;
            }
            match opcode & 0x0f {
                NOTE_ON => note_ons += 1,
                NOTE_OFF => note_offs += 1,
                CONTROL_CHANGE => controls += 1,
                PITCH_BEND => wheels += 1,
                CHANNEL_PRESSURE => channel_pressures += 1,
                KEY_PRESSURE => key_pressures += 1,
                PROGRAM_CHANGE => programs += 1,
                other => {
                    return Err(Error::parse(format!("music event type {other}")));
                }
            }
        }
    }

    // Pass two: all delta times, one variable-length integer per event.
    let delta_start = r.pos;
    let events = tracks
        + tempos
        + controls
        + note_ons
        + note_offs
        + wheels
        + channel_pressures
        + key_pressures
        + programs;
    for _ in 0..events {
        r.varint()?;
    }

    // Pass three: controller numbers (delta-coded), which decide which value
    // column each controller event draws from.
    let controller_start = r.pos;
    let mut modulation_wheels = 0usize;
    let mut modulation_wheels_lsb = 0usize;
    let mut channel_volumes = 0usize;
    let mut channel_volumes_lsb = 0usize;
    let mut pans = 0usize;
    let mut pans_lsb = 0usize;
    let mut nrpns = 0usize;
    let mut nrpns_lsb = 0usize;
    let mut rpns = 0usize;
    let mut rpns_lsb = 0usize;
    let mut special_toggles = 0usize;
    let mut other_toggles = 0usize;
    let mut controller = 0i32;

    for _ in 0..controls {
        controller = (controller + r.u8()? as i32) & 127;
        if controller == CONTROLLER_BANK_SELECT || controller == CONTROLLER_BANK_SELECT_LSB {
            // Bank select steals a program-change column.
            programs += 1;
            continue;
        }
        match controller {
            CONTROLLER_MODULATION_WHEEL => modulation_wheels += 1,
            CONTROLLER_MODULATION_WHEEL_LSB => modulation_wheels_lsb += 1,
            CONTROLLER_CHANNEL_VOLUME => channel_volumes += 1,
            CONTROLLER_CHANNEL_VOLUME_LSB => channel_volumes_lsb += 1,
            CONTROLLER_PAN => pans += 1,
            CONTROLLER_PAN_LSB => pans_lsb += 1,
            CONTROLLER_NRPN => nrpns += 1,
            CONTROLLER_NRPN_LSB => nrpns_lsb += 1,
            CONTROLLER_RPN => rpns += 1,
            CONTROLLER_RPN_LSB => rpns_lsb += 1,
            // Damper, portamento and the channel-mode messages have their
            // own column; every other controller has the general one.
            64 | 65 | 120 | 121 | 123 => special_toggles += 1,
            _ => other_toggles += 1,
        }
    }

    // Pass four: cut the value columns out of the flat stream. Every column
    // is a run of signed deltas for one kind of event.
    let mut cursor = r.pos;
    let special_toggle_start = cursor;
    cursor += special_toggles;
    let key_pressure_start = cursor;
    cursor += key_pressures;
    let channel_pressure_start = cursor;
    cursor += channel_pressures;
    let wheel_lsb_start = cursor;
    cursor += wheels;
    let modulation_wheel_start = cursor;
    cursor += modulation_wheels;
    let channel_volume_start = cursor;
    cursor += channel_volumes;
    let pan_start = cursor;
    cursor += pans;
    let key_start = cursor;
    cursor += note_ons + note_offs + key_pressures;
    let on_velocity_start = cursor;
    cursor += note_ons;
    let other_toggle_start = cursor;
    cursor += other_toggles;
    let off_velocity_start = cursor;
    cursor += note_offs;
    let modulation_wheel_lsb_start = cursor;
    cursor += modulation_wheels_lsb;
    let channel_volume_lsb_start = cursor;
    cursor += channel_volumes_lsb;
    let pan_lsb_start = cursor;
    cursor += pans_lsb;
    let program_start = cursor;
    cursor += programs;
    let wheel_msb_start = cursor;
    cursor += wheels;
    let nrpn_start = cursor;
    cursor += nrpns;
    let nrpn_lsb_start = cursor;
    cursor += nrpns_lsb;
    let rpn_start = cursor;
    cursor += rpns;
    let rpn_lsb_start = cursor;
    cursor += rpns_lsb;
    let tempo_start = cursor;
    cursor += tempos * 3;
    if cursor > data.len() {
        return Err(Error::parse(format!(
            "music value columns run past the track: {cursor} > {} (events {events}, tempo {tempos}, ctrl {controls}, notes {note_ons}/{note_offs}, wheel {wheels}, pressure {channel_pressures}/{key_pressures}, program {programs})",
            data.len()
        )));
    }
    let _ = (special_toggle_start, other_toggle_start);

    // Build the MIDI file.
    let mut out = Vec::with_capacity(data.len() * 2);
    out.extend_from_slice(b"MThd");
    put_u32(&mut out, 6);
    put_u16(&mut out, if tracks > 1 { 1 } else { 0 });
    put_u16(&mut out, tracks as u16);
    put_u16(&mut out, division);

    // The delta-time stream is replayed from its own start.
    let mut deltas = Reader {
        data,
        pos: delta_start,
    };
    let mut opcode_pos = 0usize;
    let mut controller_pos = controller_start;
    let mut key_pos = key_start;
    let mut on_velocity_pos = on_velocity_start;
    let mut off_velocity_pos = off_velocity_start;
    let mut key_pressure_pos = key_pressure_start;
    let mut channel_pressure_pos = channel_pressure_start;
    let mut wheel_lsb_pos = wheel_lsb_start;
    let mut wheel_msb_pos = wheel_msb_start;
    let mut modulation_wheel_pos = modulation_wheel_start;
    let mut modulation_wheel_lsb_pos = modulation_wheel_lsb_start;
    let mut channel_volume_pos = channel_volume_start;
    let mut channel_volume_lsb_pos = channel_volume_lsb_start;
    let mut pan_pos = pan_start;
    let mut pan_lsb_pos = pan_lsb_start;
    let mut special_toggle_pos = special_toggle_start;
    let mut other_toggle_pos = other_toggle_start;
    let mut program_pos = program_start;
    let mut nrpn_pos = nrpn_start;
    let mut nrpn_lsb_pos = nrpn_lsb_start;
    let mut rpn_pos = rpn_start;
    let mut rpn_lsb_pos = rpn_lsb_start;
    let mut tempo_pos = tempo_start;
    let mut controller_values = [0i32; 128];
    let mut controller_number = 0i32;
    let mut channel = 0u8;
    let mut key = 0i32;
    let mut on_velocity = 0i32;
    let mut off_velocity = 0i32;
    let mut key_pressure = 0i32;
    let mut channel_pressure = 0i32;
    let mut pitch = 0i32;

    let byte_at = |pos: usize| -> Result<u8> { data.get(pos).copied().ok_or(Error::Eof(pos)) };

    for _track in 0..tracks {
        out.extend_from_slice(b"MTrk");
        let length_at = out.len();
        put_u32(&mut out, 0);
        let track_start = out.len();

        loop {
            let delta = deltas.varint()?;
            put_varint(&mut out, delta);

            let opcode = byte_at(opcode_pos)?;
            opcode_pos += 1;

            if opcode == EVENT_END_OF_TRACK {
                out.extend_from_slice(&[0xff, 0x2f, 0x00]);
                break;
            }
            if opcode == EVENT_SET_TEMPO {
                out.extend_from_slice(&[0xff, 0x51, 0x03]);
                out.push(byte_at(tempo_pos)?);
                out.push(byte_at(tempo_pos + 1)?);
                out.push(byte_at(tempo_pos + 2)?);
                tempo_pos += 3;
                continue;
            }

            channel ^= opcode >> 4;
            match opcode & 0x0f {
                NOTE_ON => {
                    out.push(0x90 | (channel & 0x0f));
                    key += byte_at(key_pos)? as i8 as i32;
                    key_pos += 1;
                    on_velocity += byte_at(on_velocity_pos)? as i8 as i32;
                    on_velocity_pos += 1;
                    out.push((key & 0x7f) as u8);
                    out.push((on_velocity & 0x7f) as u8);
                }
                NOTE_OFF => {
                    out.push(0x80 | (channel & 0x0f));
                    key += byte_at(key_pos)? as i8 as i32;
                    key_pos += 1;
                    off_velocity += byte_at(off_velocity_pos)? as i8 as i32;
                    off_velocity_pos += 1;
                    out.push((key & 0x7f) as u8);
                    out.push((off_velocity & 0x7f) as u8);
                }
                CONTROL_CHANGE => {
                    out.push(0xb0 | (channel & 0x0f));
                    controller_number =
                        (controller_number + byte_at(controller_pos)? as i8 as i32) & 127;
                    controller_pos += 1;
                    out.push(controller_number as u8);

                    let column_pos: &mut usize = match controller_number {
                        CONTROLLER_MODULATION_WHEEL => &mut modulation_wheel_pos,
                        CONTROLLER_MODULATION_WHEEL_LSB => &mut modulation_wheel_lsb_pos,
                        CONTROLLER_CHANNEL_VOLUME => &mut channel_volume_pos,
                        CONTROLLER_CHANNEL_VOLUME_LSB => &mut channel_volume_lsb_pos,
                        CONTROLLER_PAN => &mut pan_pos,
                        CONTROLLER_PAN_LSB => &mut pan_lsb_pos,
                        CONTROLLER_NRPN => &mut nrpn_pos,
                        CONTROLLER_NRPN_LSB => &mut nrpn_lsb_pos,
                        CONTROLLER_RPN => &mut rpn_pos,
                        CONTROLLER_RPN_LSB => &mut rpn_lsb_pos,
                        CONTROLLER_BANK_SELECT | CONTROLLER_BANK_SELECT_LSB => &mut program_pos,
                        64 | 65 | 120 | 121 | 123 => &mut special_toggle_pos,
                        _ => &mut other_toggle_pos,
                    };
                    let delta = byte_at(*column_pos)? as i8 as i32;
                    *column_pos += 1;
                    let value = (delta + controller_values[controller_number as usize]) & 127;
                    controller_values[controller_number as usize] = value;
                    out.push(value as u8);
                }
                PITCH_BEND => {
                    out.push(0xe0 | (channel & 0x0f));
                    pitch += byte_at(wheel_msb_pos)? as i8 as i32;
                    wheel_msb_pos += 1;
                    pitch += (byte_at(wheel_lsb_pos)? as i8 as i32) << 7;
                    wheel_lsb_pos += 1;
                    out.push((pitch & 0x7f) as u8);
                    out.push(((pitch >> 7) & 0x7f) as u8);
                }
                CHANNEL_PRESSURE => {
                    out.push(0xd0 | (channel & 0x0f));
                    channel_pressure += byte_at(channel_pressure_pos)? as i8 as i32;
                    channel_pressure_pos += 1;
                    out.push((channel_pressure & 0x7f) as u8);
                }
                KEY_PRESSURE => {
                    out.push(0xa0 | (channel & 0x0f));
                    key += byte_at(key_pos)? as i8 as i32;
                    key_pos += 1;
                    key_pressure += byte_at(key_pressure_pos)? as i8 as i32;
                    key_pressure_pos += 1;
                    out.push((key & 0x7f) as u8);
                    out.push((key_pressure & 0x7f) as u8);
                }
                PROGRAM_CHANGE => {
                    out.push(0xc0 | (channel & 0x0f));
                    out.push(byte_at(program_pos)?);
                    program_pos += 1;
                }
                other => {
                    return Err(Error::parse(format!("music event type {other}")));
                }
            }
        }

        let length = out.len() - track_start;
        out[length_at..length_at + 4].copy_from_slice(&(length as u32).to_be_bytes());
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-track, five-event song: tempo, note on, note off, end. The
    /// packed layout is column-oriented, so it is written out by hand here.
    fn tiny_track() -> Vec<u8> {
        let mut data = Vec::new();
        // Opcodes: tempo, note on, note off, end of track.
        data.extend_from_slice(&[EVENT_SET_TEMPO, 0x00, 0x01, EVENT_END_OF_TRACK]);
        // Delta times: 0, 0, 96, 96 (variable length).
        data.extend_from_slice(&[0, 0, 0x60, 0x60]);
        // No controller numbers.
        // Value columns: key (note on, off), on velocity, off velocity.
        data.extend_from_slice(&[60, 60]); // key deltas
        data.push(100); // on velocity
        data.push(64); // off velocity
        // No mod/volume/pan columns.
        // Tempo: 500000 us per quarter.
        data.extend_from_slice(&[0x07, 0xa1, 0x20]);
        // Tail: one track, 96 ticks per quarter.
        data.extend_from_slice(&[1, 0, 96]);
        data
    }

    #[test]
    fn a_tiny_track_becomes_a_midi_file() {
        let midi = decode(&tiny_track()).unwrap();
        assert_eq!(&midi[0..4], b"MThd");
        assert_eq!(&midi[14..18], b"MTrk");
        // Track length is big-endian at 18..22 and must fit the chunk.
        let length = u32::from_be_bytes(midi[18..22].try_into().unwrap()) as usize;
        assert_eq!(22 + length, midi.len());
        // Tempo meta event and the two notes are present.
        assert!(midi.windows(3).any(|w| w == [0xff, 0x51, 0x03]));
        assert!(midi.contains(&0x90));
        assert!(midi.contains(&0x80));
    }

    #[test]
    fn a_truncated_track_is_an_error() {
        assert!(decode(&[]).is_err());
        assert!(decode(&[0, 0, 1]).is_err());
    }

    #[test]
    fn varints_round_trip() {
        for value in [0, 1, 0x7f, 0x80, 0x3fff, 0x4000, 0x1f_ffff, 0x0fff_ffff] {
            let mut out = Vec::new();
            put_varint(&mut out, value);
            let mut r = Reader::new(&out);
            assert_eq!(r.varint().unwrap(), value);
        }
    }
}
