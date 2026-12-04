//! DSMI Advanced Module Format (`.amf`) import.
//!
//! The format DMP and the Digital Sound and Music Interface used, in versions
//! 8 through 14 — each of which moved fields around, so most of the parsing is
//! version-conditional. Like MTM it stores patterns as shared *tracks*, but
//! events are sparse: each one names the row it lands on, so an empty channel
//! costs nothing at all.
//!
//! Not to be confused with Asylum Music Format, which also uses `.amf` but
//! begins with its own text signature.

use super::reader::{ReadError, Reader, Result};
use super::song::{effect, volume, Cell, LoopType, Pattern, Sample, Song};

/// Semitones between DSMI's note numbering and XM's.
///
/// Reference implementations treat the event byte as an Impulse Tracker note
/// directly, and that numbering puts a sample's own rate on C-5 where XM uses
/// C-4. See `note_reference.rs`, which measures the relationship.
const NOTE_OFFSET: i32 = -11;

/// True if `data` looks like a DSMI AMF.
pub fn detect(data: &[u8]) -> bool {
    data.len() > 4 && &data[..3] == b"AMF" && (8..=14).contains(&data[3])
}

/// Parse a DSMI AMF module.
pub fn parse(data: &[u8]) -> Result<Song> {
    if !detect(data) {
        return Err(ReadError::NotThisFormat);
    }
    let mut r = Reader::new(data);
    r.skip(3)?;
    let version = r.u8()?;
    let name = r.name(32)?;

    let sample_count = r.u8()? as usize;
    let order_count = r.u8()? as usize;
    let track_count = r.u16le()? as usize;
    let channels = if version >= 9 { r.u8()? as usize } else { 4 };
    if channels == 0 || channels > 32 || sample_count == 0 || order_count == 0 {
        return Err(ReadError::Invalid("header values out of range"));
    }

    // Channel setup: version 11 brought real panning, before that a fixed
    // Amiga-style layout and a remap table we do not need.
    let mut channel_pan = vec![128u8; channels];
    if version >= 11 {
        let stored = if version >= 12 { 32 } else { 16 };
        for chn in 0..stored {
            let pan = r.i8()?;
            if let Some(slot) = channel_pan.get_mut(chn) {
                // 100 is DSMI's surround marker; treat it as centre.
                *slot = if pan == 100 {
                    128
                } else {
                    ((pan as i32 + 64) * 2).clamp(0, 255) as u8
                };
            }
        }
    } else if version >= 9 {
        r.skip(16)?;
        for (chn, pan) in channel_pan.iter_mut().enumerate() {
            *pan = if chn % 2 == 0 { 64 } else { 192 };
        }
    } else {
        for (chn, pan) in channel_pan.iter_mut().enumerate() {
            *pan = if chn % 2 == 0 { 64 } else { 192 };
        }
    }

    let (default_bpm, default_speed) = if version >= 13 {
        let bpm = r.u8()?;
        let speed = r.u8()?;
        (if bpm < 32 { 125 } else { bpm as u16 }, speed.max(1))
    } else {
        (125, 6)
    };

    // Each order slot names one track per channel, and from version 14 also
    // carries its own row count.
    let mut pattern_rows = Vec::with_capacity(order_count);
    let mut pattern_tracks: Vec<Vec<u16>> = Vec::with_capacity(order_count);
    for _ in 0..order_count {
        let rows = if version >= 14 {
            r.u16le()? as usize
        } else {
            64
        };
        pattern_rows.push(rows.clamp(1, 256));
        let mut tracks = Vec::with_capacity(channels);
        for _ in 0..channels {
            tracks.push(r.u16le()?);
        }
        pattern_tracks.push(tracks);
    }

    let mut samples = Vec::with_capacity(sample_count);
    for _ in 0..sample_count {
        samples.push(read_sample_header(&mut r, version)?);
    }

    // A track number in a pattern indexes this map, which in turn names the
    // block of events that follows.
    let mut track_map = Vec::with_capacity(track_count);
    for _ in 0..track_count {
        track_map.push(r.u16le()?);
    }
    let real_tracks = track_map.iter().copied().max().unwrap_or(0) as usize;

    // Each block is a count followed by that many three-byte events.
    let mut track_events: Vec<Vec<[u8; 3]>> = Vec::with_capacity(real_tracks);
    for _ in 0..real_tracks {
        let count = r.u16le()? as usize;
        r.skip(1)?;
        let mut events = Vec::with_capacity(count);
        for _ in 0..count {
            if r.remaining() < 3 {
                break;
            }
            let bytes = r.take(3)?;
            events.push([bytes[0], bytes[1], bytes[2]]);
        }
        track_events.push(events);
    }

    // Sample data is stored once per distinct index, and several headers can
    // point at the same block.
    read_sample_data(&mut r, &mut samples);

    let mut patterns = Vec::with_capacity(order_count);
    for (index, tracks) in pattern_tracks.iter().enumerate() {
        let rows = pattern_rows[index];
        let mut pattern = Pattern::new(rows, channels);
        for (channel, track) in tracks.iter().enumerate() {
            let track = *track as usize;
            if track == 0 || track > track_map.len() {
                continue;
            }
            let real = track_map[track - 1] as usize;
            if real == 0 || real > track_events.len() {
                continue;
            }
            apply_track(&mut pattern, channel, &track_events[real - 1]);
        }
        patterns.push(pattern);
    }

    let mut song = Song {
        name,
        channels,
        default_speed,
        default_bpm,
        restart_position: 0,
        // Every order plays its own pattern, in order.
        orders: (0..patterns.len() as u16).map(|i| i as u8).collect(),
        patterns,
        samples: samples.into_iter().map(|s| s.sample).collect(),
        channel_pan,
    };
    song.clamp_to_xm();
    Ok(song)
}

struct AmfSample {
    sample: Sample,
    /// Index into the sample-data blocks that follow; several headers can
    /// share one.
    index: u32,
    byte_len: usize,
}

fn read_sample_header(r: &mut Reader, version: u8) -> Result<AmfSample> {
    let _kind = r.u8()?;
    let name = r.name(32)?;
    r.skip(13)?; // DOS file name
    let index = r.u32le()?;
    // Version 10 widened the length and loop fields.
    let (length, loop_start, loop_end, rate, volume) = if version >= 10 {
        let length = r.u32le()?;
        let rate = r.u16le()?;
        let volume = r.u8()?;
        let loop_start = r.u32le()?;
        let loop_end = r.u32le()?;
        (length, loop_start, loop_end, rate, volume)
    } else {
        let length = r.u16le()? as u32;
        let rate = r.u16le()?;
        let volume = r.u8()?;
        let loop_start = r.u16le()? as u32;
        let loop_end = r.u16le()? as u32;
        // The narrow form uses 0xFFFF to mean "no loop".
        let loop_end = if loop_end == 0xFFFF { 0 } else { loop_end };
        (length, loop_start, loop_end, rate, volume)
    };

    let mut sample = Sample {
        name,
        volume: volume.min(64),
        panning: 128,
        ..Default::default()
    };
    sample.set_c5_speed(rate as u32);
    if loop_end > loop_start && loop_end > 2 {
        sample.loop_start = loop_start;
        sample.loop_len = loop_end - loop_start;
        sample.loop_type = LoopType::Forward;
    }

    Ok(AmfSample {
        sample,
        index,
        byte_len: length as usize,
    })
}

/// Read the sample data blocks, which are stored in index order.
fn read_sample_data(r: &mut Reader, samples: &mut [AmfSample]) {
    for block in 1..=samples.len() as u32 {
        if r.is_at_end() {
            break;
        }
        let start = r.position();
        let mut consumed = 0usize;
        for sample in samples.iter_mut() {
            if sample.index != block {
                continue;
            }
            // Several headers can name the same block; each one reads it from
            // the same place.
            let _ = r.seek(start);
            let raw = r.take_available(sample.byte_len);
            consumed = consumed.max(raw.len());
            // DSMI stores unsigned 8-bit PCM.
            sample.sample.data = raw
                .iter()
                .map(|b| ((*b as i32 - 128) * 256) as i16)
                .collect();
        }
        let _ = r.seek((start + consumed).min(r.len()));
    }
}

/// Lay a track's sparse events onto a pattern column.
fn apply_track(pattern: &mut Pattern, channel: usize, events: &[[u8; 3]]) {
    for [row, command, value] in events.iter().copied() {
        let row = row as usize;
        if row >= pattern.rows {
            // Events past the end of the pattern are simply not played.
            continue;
        }
        let Some(cell) = pattern.cell_mut(row, channel) else {
            continue;
        };
        match command {
            // A note, with an optional volume in the same event.
            c if c < 0x7F => {
                if c == 0 && value == 0 {
                    // Note cut, which XM spells as a key off.
                    cell.note = 97;
                } else {
                    cell.note = (c as i32 + NOTE_OFFSET).clamp(1, 96) as u8;
                    if value != 0xFF {
                        cell.volume = volume::set(value.min(64));
                    }
                }
            }
            0x7F => {}
            // Instrument selection.
            0x80 => cell.instrument = value.saturating_add(1),
            _ => {
                if let Some((command, param)) = translate(command & 0x7F, value, cell) {
                    cell.effect = command;
                    cell.param = param;
                }
            }
        }
    }
}

/// Map a DSMI command onto XM's effect set.
///
/// Several of these carry a signed parameter where the sign picks the
/// direction, which XM instead encodes as two separate commands.
fn translate(command: u8, value: u8, cell: &mut Cell) -> Option<(u8, u8)> {
    let signed = value as i8;
    match command {
        0x01 => Some((effect::SET_SPEED, value)),
        // Volume slide: the sign chooses the direction.
        0x02 | 0x0A | 0x0B => {
            let param = if value & 0x80 != 0 {
                (-signed) as u8 & 0x0F
            } else {
                (value & 0x0F) << 4
            };
            let command = match command {
                0x0A => effect::TONE_PORTA_VOL,
                0x0B => effect::VIBRATO_VOL,
                _ => effect::VOLUME_SLIDE,
            };
            Some((command, param))
        }
        // Set volume, which fits the volume column when it is free.
        0x03 => {
            let param = value.min(64);
            if cell.volume == volume::NONE {
                cell.volume = volume::set(param);
                None
            } else {
                Some((effect::SET_VOLUME, param))
            }
        }
        // Portamento: the sign chooses up or down.
        0x04 => {
            if value & 0x80 != 0 {
                Some((effect::PORTA_UP, (-signed) as u8 & 0x7F))
            } else {
                Some((effect::PORTA_DOWN, value))
            }
        }
        0x06 => Some((effect::TONE_PORTA, value)),
        0x07 => Some((effect::TREMOR, value)),
        0x08 => Some((effect::ARPEGGIO, value)),
        0x09 => Some((effect::VIBRATO, value)),
        0x0C => Some((effect::PATTERN_BREAK, value)),
        0x0D => Some((effect::POSITION_JUMP, value)),
        0x0F => Some((effect::MULTI_RETRIG, value)),
        0x10 => Some((effect::SAMPLE_OFFSET, value)),
        // Fine volume slide.
        0x11 => {
            if value == 0 {
                return None;
            }
            let param = if value & 0x80 != 0 {
                0xF0 | ((-signed) as u8 & 0x0F)
            } else {
                0x0F | ((value & 0x0F) << 4)
            };
            Some((effect::VOLUME_SLIDE, param))
        }
        // Fine and extra-fine portamento share a shape.
        0x12 | 0x16 => {
            if value == 0 {
                return None;
            }
            let up = value & 0x80 != 0;
            let magnitude = if up {
                (-signed) as u8 & 0x0F
            } else {
                value & 0x0F
            };
            let nibble = if command == 0x16 { 0xE0 } else { 0xF0 };
            let command = if up {
                effect::PORTA_UP
            } else {
                effect::PORTA_DOWN
            };
            Some((command, nibble | magnitude))
        }
        // Retrigger and note delay ride on the extended command.
        0x13 => Some((effect::EXTENDED, 0x90 | (value & 0x0F))),
        0x14 => Some((effect::EXTENDED, 0xC0 | (value & 0x0F))),
        0x15 => Some((effect::SET_SPEED, value.max(32))),
        // Panning, again signed, with 100 meaning surround.
        0x17 => {
            if value == 100 {
                return None;
            }
            let pan = ((signed as i32) + 64).clamp(0, 128) as u8;
            Some((effect::SET_PANNING, pan.saturating_mul(2)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_dsmi_amf_and_its_version_range() {
        assert!(detect(b"AMF\x08rest"));
        assert!(detect(b"AMF\x0Erest"));
        assert!(!detect(b"AMF\x07rest"), "version 7 is not DSMI AMF");
        assert!(!detect(b"AMF\x0Frest"));
        assert!(
            !detect(b"ASYLUM Music Format"),
            "the Asylum format shares the extension but not the header"
        );
    }

    fn cell() -> Cell {
        Cell::default()
    }

    #[test]
    fn a_note_event_sets_the_note_and_volume_together() {
        let mut pattern = Pattern::new(4, 1);
        apply_track(&mut pattern, 0, &[[1, 40, 32]]);
        let c = pattern.cell(1, 0);
        assert_eq!(c.note, 29, "offset to XM's C-4 reference");
        assert_eq!(c.volume, volume::set(32));
    }

    #[test]
    fn a_very_low_note_is_clamped_rather_than_wrapping() {
        let mut pattern = Pattern::new(4, 1);
        // Command 1 is below the offset, so it would go negative.
        apply_track(&mut pattern, 0, &[[0, 1, 0xFF]]);
        assert_eq!(pattern.cell(0, 0).note, 1);
    }

    #[test]
    fn a_volume_of_255_means_leave_it_alone() {
        let mut pattern = Pattern::new(4, 1);
        apply_track(&mut pattern, 0, &[[0, 40, 0xFF]]);
        assert_eq!(pattern.cell(0, 0).volume, volume::NONE);
    }

    #[test]
    fn command_zero_with_value_zero_is_a_note_cut() {
        let mut pattern = Pattern::new(4, 1);
        apply_track(&mut pattern, 0, &[[0, 0, 0]]);
        assert_eq!(pattern.cell(0, 0).note, 97, "XM spells a cut as key off");
    }

    #[test]
    fn an_instrument_event_is_one_based() {
        let mut pattern = Pattern::new(4, 1);
        apply_track(&mut pattern, 0, &[[2, 0x80, 5]]);
        assert_eq!(pattern.cell(2, 0).instrument, 6);
    }

    #[test]
    fn events_past_the_end_of_the_pattern_are_ignored() {
        let mut pattern = Pattern::new(4, 1);
        apply_track(&mut pattern, 0, &[[99, 40, 0xFF]]);
        assert!(pattern.cell(0, 0).is_empty());
    }

    #[test]
    fn a_signed_volume_slide_picks_its_direction() {
        let mut c = cell();
        assert_eq!(
            translate(0x02, 0x03, &mut c),
            Some((effect::VOLUME_SLIDE, 0x30)),
            "positive slides up"
        );
        assert_eq!(
            translate(0x02, (-3i8) as u8, &mut c),
            Some((effect::VOLUME_SLIDE, 0x03)),
            "negative slides down"
        );
    }

    #[test]
    fn a_signed_portamento_picks_its_direction() {
        let mut c = cell();
        assert_eq!(translate(0x04, 10, &mut c), Some((effect::PORTA_DOWN, 10)));
        assert_eq!(
            translate(0x04, (-10i8) as u8, &mut c),
            Some((effect::PORTA_UP, 10))
        );
    }

    #[test]
    fn set_volume_prefers_the_volume_column() {
        let mut c = cell();
        assert_eq!(translate(0x03, 40, &mut c), None);
        assert_eq!(c.volume, volume::set(40));
        // With the column taken it falls back to the effect column.
        assert_eq!(translate(0x03, 20, &mut c), Some((effect::SET_VOLUME, 20)));
    }

    #[test]
    fn fine_portamento_uses_the_right_nibble() {
        let mut c = cell();
        assert_eq!(translate(0x12, 5, &mut c), Some((effect::PORTA_DOWN, 0xF5)));
        assert_eq!(translate(0x16, 5, &mut c), Some((effect::PORTA_DOWN, 0xE5)));
        assert_eq!(
            translate(0x12, (-5i8) as u8, &mut c),
            Some((effect::PORTA_UP, 0xF5))
        );
    }

    #[test]
    fn a_zero_parameter_fine_slide_does_nothing() {
        let mut c = cell();
        assert_eq!(translate(0x11, 0, &mut c), None);
        assert_eq!(translate(0x12, 0, &mut c), None);
    }

    #[test]
    fn surround_panning_is_left_alone_rather_than_faked() {
        let mut c = cell();
        assert_eq!(translate(0x17, 100, &mut c), None);
        assert_eq!(translate(0x17, 0, &mut c), Some((effect::SET_PANNING, 128)));
    }

    #[test]
    fn a_file_that_is_not_amf_is_rejected() {
        assert!(matches!(parse(b"nope"), Err(ReadError::NotThisFormat)));
    }

    #[test]
    fn a_truncated_header_is_an_error_not_a_panic() {
        assert!(parse(b"AMF\x0Eshort").is_err());
    }
}
