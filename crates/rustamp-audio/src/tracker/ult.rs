//! UltraTracker (`.ult`) import.
//!
//! Versions 1 through 4, distinguished by the digit at the end of the
//! `MAS_UTrack_V00` signature. The awkward parts are that pattern data is
//! stored one channel at a time rather than one row at a time, that events are
//! run-length encoded, and that every cell carries *two* effects where XM has
//! one effect column plus a volume column.

use super::reader::{ReadError, Reader, Result};
use super::song::{effect, volume, Cell, LoopType, Pattern, Sample, Song};

const SIGNATURE: &[u8] = b"MAS_UTrack_V00";
const ROWS: usize = 64;

/// Semitones between UltraTracker's note numbering and XM's.
///
/// Reference implementations place UltraTracker note 1 at Impulse Tracker's
/// C-2, whose numbering puts a sample's own rate on C-5. XM's reference is
/// C-4, so the whole scale comes down an octave. `note_reference.rs` measures
/// that relationship rather than taking it on trust.
const NOTE_OFFSET: i32 = 12;

/// Sample flags.
const FLAG_16BIT: u8 = 4;
const FLAG_LOOP: u8 = 8;
const FLAG_PINGPONG: u8 = 16;

/// True if `data` starts with an UltraTracker signature.
pub fn detect(data: &[u8]) -> bool {
    data.len() > SIGNATURE.len()
        && &data[..SIGNATURE.len()] == SIGNATURE
        && (b'1'..=b'4').contains(&data[SIGNATURE.len()])
}

/// Parse an UltraTracker module.
pub fn parse(data: &[u8]) -> Result<Song> {
    if !detect(data) {
        return Err(ReadError::NotThisFormat);
    }
    let mut r = Reader::new(data);
    r.skip(SIGNATURE.len())?;
    let version = r.u8()? - b'0';
    let name = r.name(32)?;

    // A free-text song message, stored as fixed 32-column lines.
    let message_lines = r.u8()? as usize;
    r.skip(message_lines * 32)?;

    let sample_count = r.u8()? as usize;
    let mut samples = Vec::with_capacity(sample_count);
    for _ in 0..sample_count {
        samples.push(read_sample_header(&mut r, version)?);
    }

    // The order list runs to 256 entries but stops at the first 0xFF.
    let order_bytes = r.take(256)?;
    let orders: Vec<u8> = order_bytes
        .iter()
        .take_while(|b| **b != 0xFF && **b != 0xFE)
        .copied()
        .collect();

    let channels = r.u8()? as usize + 1;
    let pattern_count = r.u8()? as usize + 1;
    if channels == 0 || channels > 32 {
        return Err(ReadError::Invalid("channel count out of range"));
    }

    let mut channel_pan = Vec::with_capacity(channels);
    for chn in 0..channels {
        if version >= 3 {
            // Four bits of pan, spread over the full range.
            let pan = r.u8()? & 0x0F;
            channel_pan.push((pan << 4) | 8);
        } else {
            // Earlier versions use the Amiga LRRL layout.
            channel_pan.push(if chn % 4 == 0 || chn % 4 == 3 {
                48
            } else {
                208
            });
        }
    }

    let mut patterns: Vec<Pattern> = (0..pattern_count)
        .map(|_| Pattern::new(ROWS, channels))
        .collect();

    // Pattern data is channel-major: every pattern's column for channel 0,
    // then every pattern's column for channel 1, and so on.
    'outer: for channel in 0..channels {
        for pattern in patterns.iter_mut() {
            let mut row = 0usize;
            while row < ROWS {
                if r.remaining() < 5 {
                    // Truncated file: keep whatever was read rather than
                    // throwing the whole module away.
                    break 'outer;
                }
                let (cell, repeat) = read_event(&mut r, version)?;
                let repeat = (repeat as usize).clamp(1, ROWS - row);
                for _ in 0..repeat {
                    pattern.set(row, channel, cell);
                    row += 1;
                }
            }
        }
    }

    for sample in samples.iter_mut() {
        read_sample_data(&mut r, sample);
    }

    let mut song = Song {
        name,
        channels,
        default_speed: 6,
        default_bpm: 125,
        restart_position: 0,
        orders,
        patterns,
        samples: samples.into_iter().map(|s| s.sample).collect(),
        channel_pan,
    };
    song.clamp_to_xm();
    Ok(song)
}

/// A sample plus the bits needed to read its data later.
struct UltSample {
    sample: Sample,
    byte_len: usize,
    sixteen_bit: bool,
}

fn read_sample_header(r: &mut Reader, version: u8) -> Result<UltSample> {
    let name = r.name(32)?;
    r.skip(12)?; // DOS file name
    let loop_start = r.u32le()?;
    let loop_end = r.u32le()?;
    let size_start = r.u32le()?;
    let size_end = r.u32le()?;
    let volume = r.u8()?;
    let flags = r.u8()?;
    // Before version 4 the last field is the finetune and there is no speed;
    // the layout is otherwise identical, so the two bytes land in the same
    // place and the meaning is what changes.
    let (speed, finetune) = if version >= 4 {
        (r.u16le()?, r.i16le()?)
    } else {
        (8363, r.i16le()?)
    };

    let mut sample = Sample {
        name,
        // UltraTracker's volume is 0..255 where XM's is 0..64.
        volume: (volume / 4).min(64),
        panning: 128,
        ..Default::default()
    };
    // The stored rate is half the real one, so the note range fits.
    sample.set_c5_speed(speed as u32 * 2);
    if finetune != 0 {
        // Finetune here is a fraction of a semitone in 1/32768 units.
        let extra = (finetune as f64 / 32768.0 * 128.0).round() as i32;
        sample.finetune = (sample.finetune as i32 + extra).clamp(-128, 127) as i8;
    }

    let byte_len = size_end.saturating_sub(size_start) as usize;
    let sixteen_bit = flags & FLAG_16BIT != 0;
    let divisor = if sixteen_bit { 2 } else { 1 };
    if flags & FLAG_LOOP != 0 && loop_end > loop_start {
        sample.loop_start = loop_start / divisor;
        sample.loop_len = (loop_end - loop_start) / divisor;
        sample.loop_type = if flags & FLAG_PINGPONG != 0 {
            LoopType::PingPong
        } else {
            LoopType::Forward
        };
    }

    Ok(UltSample {
        sample,
        byte_len,
        sixteen_bit,
    })
}

fn read_sample_data(r: &mut Reader, sample: &mut UltSample) {
    let raw = r.take_available(sample.byte_len);
    sample.sample.data = if sample.sixteen_bit {
        raw.as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect()
    } else {
        // Signed 8-bit, widened.
        raw.iter().map(|b| (*b as i8 as i16) << 8).collect()
    };
}

/// Read one event, returning the cell and how many rows it covers.
fn read_event(r: &mut Reader, version: u8) -> Result<(Cell, u8)> {
    let mut repeat = 1u8;
    let mut first = r.u8()?;
    if first == 0xFC {
        repeat = r.u8()?;
        first = r.u8()?;
    }

    let mut cell = Cell::default();
    if first > 0 && first < 97 {
        cell.note = to_xm_note(first as i32 + NOTE_OFFSET);
    }
    cell.instrument = r.u8()?;
    let commands = r.u8()?;
    let param1 = r.u8()?;
    let param2 = r.u8()?;

    let low = translate(commands & 0x0F, param1, version);
    let high = translate(commands >> 4, param2, version);
    apply_effects(&mut cell, low, high);
    Ok((cell, repeat))
}

/// Clamp a computed note into the 96 XM can express.
fn to_xm_note(note: i32) -> u8 {
    note.clamp(1, 96) as u8
}

/// One translated effect: an XM effect number and parameter, or nothing.
type Effect = Option<(u8, u8)>;

/// Fit two source effects into XM's one effect column plus volume column.
fn apply_effects(cell: &mut Cell, low: Effect, high: Effect) {
    // Set-volume is the one command that always fits in the volume column,
    // which is what makes carrying two effects possible at all.
    let mut effects = [low, high];
    for slot in effects.iter_mut() {
        if let Some((effect::SET_VOLUME, param)) = *slot {
            if cell.volume == volume::NONE {
                cell.volume = volume::set(param);
                *slot = None;
            }
        }
    }
    // Panning also has a volume-column form, worth using only when there is
    // a second effect that needs the effect column.
    let competing = effects.iter().filter(|e| e.is_some()).count() > 1;
    for slot in effects.iter_mut() {
        if let Some((effect::SET_PANNING, param)) = *slot {
            if cell.volume == volume::NONE && competing {
                cell.volume = volume::panning(param);
                *slot = None;
            }
        }
    }
    // Whatever is left takes the effect column; a second survivor is dropped,
    // which is what any XM-targeting converter has to do.
    if let Some((effect, param)) = effects.iter().flatten().next() {
        cell.effect = *effect;
        cell.param = *param;
    }
}

/// Map an UltraTracker command onto XM's effect set.
fn translate(command: u8, param: u8, version: u8) -> Effect {
    match command {
        // Arpeggio only exists from version 3, and only with a parameter.
        0x00 => (param != 0 && version >= 3).then_some((effect::ARPEGGIO, param)),
        0x01 => Some((effect::PORTA_UP, param)),
        0x02 => Some((effect::PORTA_DOWN, param)),
        0x03 => Some((effect::TONE_PORTA, param)),
        0x04 => Some((effect::VIBRATO, param)),
        // "Special": play backwards, which XM cannot express, or key off.
        0x05 => {
            let low = param & 0x0F;
            let high = param & 0xF0;
            if version >= 3 && (low == 0x0C || high == 0xC0) {
                Some((effect::KEY_OFF, 0))
            } else {
                None
            }
        }
        0x07 => (version >= 4).then_some((effect::TREMOLO, param)),
        // The offset unit is four times XM's.
        0x09 => Some((effect::SAMPLE_OFFSET, param.saturating_mul(4))),
        0x0A => {
            // Only one direction at a time.
            let param = if param & 0xF0 != 0 {
                param & 0xF0
            } else {
                param & 0x0F
            };
            Some((effect::VOLUME_SLIDE, param))
        }
        0x0B => Some((effect::SET_PANNING, (param & 0x0F) * 0x11)),
        // Set volume, 0..255 in the file and 0..64 in XM.
        0x0C => Some((effect::SET_VOLUME, (param / 4).min(64))),
        // The break row is stored as two decimal digits.
        0x0D => Some((effect::PATTERN_BREAK, 10 * (param >> 4) + (param & 0x0F))),
        0x0E => Some((effect::EXTENDED, param)),
        0x0F => Some((effect::SET_SPEED, param)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_its_own_signature_and_versions() {
        assert!(detect(b"MAS_UTrack_V001rest"));
        assert!(detect(b"MAS_UTrack_V004rest"));
        assert!(!detect(b"MAS_UTrack_V005rest"), "version 5 does not exist");
        assert!(!detect(b"MTM\x10something"));
        assert!(!detect(b"short"));
    }

    #[test]
    fn notes_land_one_octave_up_and_stay_inside_xm() {
        let mut data = vec![1u8, 0, 0, 0, 0];
        let mut r = Reader::new(&data);
        let (cell, repeat) = read_event(&mut r, 4).unwrap();
        assert_eq!(cell.note, 13, "ULT note 1 is XM C-1");
        assert_eq!(repeat, 1);

        // The top of the ULT range would run past XM's 96 notes.
        data[0] = 96;
        let mut r = Reader::new(&data);
        let (cell, _) = read_event(&mut r, 4).unwrap();
        assert_eq!(cell.note, 96, "clamped to the highest XM note");
    }

    #[test]
    fn a_repeat_marker_covers_several_rows() {
        // 0xFC, count, then the event.
        let data = [0xFC, 8, 1, 2, 0, 0, 0];
        let mut r = Reader::new(&data);
        let (cell, repeat) = read_event(&mut r, 4).unwrap();
        assert_eq!(repeat, 8);
        assert_eq!(cell.instrument, 2);
    }

    #[test]
    fn set_volume_goes_to_the_volume_column() {
        // Command nibble 0x0C with parameter 128 (half of 255).
        let data = [1u8, 1, 0x0C, 128, 0];
        let mut r = Reader::new(&data);
        let (cell, _) = read_event(&mut r, 4).unwrap();
        assert_eq!(cell.volume, volume::set(32));
        assert_eq!(cell.effect, effect::NONE, "the effect column stays free");
    }

    #[test]
    fn two_effects_use_both_columns_where_they_can() {
        // Low nibble: set volume. High nibble: vibrato.
        let data = [1u8, 1, 0x4C, 200, 0x35];
        let mut r = Reader::new(&data);
        let (cell, _) = read_event(&mut r, 4).unwrap();
        assert_eq!(cell.volume, volume::set(50));
        assert_eq!(cell.effect, effect::VIBRATO);
        assert_eq!(cell.param, 0x35);
    }

    #[test]
    fn the_sample_offset_unit_is_scaled_to_xm() {
        assert_eq!(translate(0x09, 10, 4), Some((effect::SAMPLE_OFFSET, 40)));
        // And saturates rather than wrapping.
        assert_eq!(translate(0x09, 200, 4), Some((effect::SAMPLE_OFFSET, 255)));
    }

    #[test]
    fn pattern_break_converts_from_two_decimal_digits() {
        assert_eq!(translate(0x0D, 0x32, 4), Some((effect::PATTERN_BREAK, 32)));
    }

    #[test]
    fn panning_spreads_four_bits_over_the_full_range() {
        assert_eq!(translate(0x0B, 0x00, 4), Some((effect::SET_PANNING, 0)));
        assert_eq!(translate(0x0B, 0x0F, 4), Some((effect::SET_PANNING, 255)));
    }

    #[test]
    fn version_gated_effects_are_dropped_on_older_files() {
        assert_eq!(translate(0x00, 0x37, 2), None, "no arpeggio before v3");
        assert_eq!(translate(0x00, 0x37, 3), Some((effect::ARPEGGIO, 0x37)));
        assert_eq!(translate(0x07, 0x11, 3), None, "no tremolo before v4");
        assert_eq!(translate(0x07, 0x11, 4), Some((effect::TREMOLO, 0x11)));
    }

    #[test]
    fn a_volume_slide_keeps_only_one_direction() {
        assert_eq!(translate(0x0A, 0x34, 4), Some((effect::VOLUME_SLIDE, 0x30)));
        assert_eq!(translate(0x0A, 0x04, 4), Some((effect::VOLUME_SLIDE, 0x04)));
    }

    #[test]
    fn a_file_that_is_not_ult_is_rejected() {
        assert!(matches!(parse(b"nope"), Err(ReadError::NotThisFormat)));
    }

    #[test]
    fn a_truncated_header_is_an_error_not_a_panic() {
        let mut data = SIGNATURE.to_vec();
        data.push(b'4');
        // Nothing after the signature at all.
        assert!(parse(&data).is_err());
    }
}
