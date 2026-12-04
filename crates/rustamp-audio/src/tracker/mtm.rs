//! MultiTracker (`.mtm`) import.
//!
//! MTM's distinguishing idea is that patterns are built from shared *tracks*:
//! a track is one channel's worth of 64 rows, and a pattern is a list of 32
//! track numbers. Repeated material is stored once, which is why the files are
//! small. Everything else is close to MOD, effects included.

use super::reader::{ReadError, Reader, Result};
use super::song::{effect, Cell, LoopType, Pattern, Sample, Song};

const TRACK_BYTES: usize = 192; // 64 rows x 3 bytes
const CHANNELS_PER_PATTERN: usize = 32;

/// Semitones between MultiTracker's note numbering and XM's.
///
/// Reference implementations map note 0 onto Impulse Tracker's C-3, whose
/// numbering puts a sample's own rate on C-5; XM's reference is C-4, an octave
/// lower. See `note_reference.rs`, which measures that rather than assuming it.
const NOTE_OFFSET: i32 = 25;

/// True if `data` starts with a MultiTracker signature.
pub fn detect(data: &[u8]) -> bool {
    data.len() > 4 && &data[..3] == b"MTM"
}

/// Parse a MultiTracker module.
pub fn parse(data: &[u8]) -> Result<Song> {
    if !detect(data) {
        return Err(ReadError::NotThisFormat);
    }
    let mut r = Reader::new(data);
    r.skip(3)?;
    let _version = r.u8()?;
    let name = r.name(20)?;
    let track_count = r.u16le()? as usize;
    let last_pattern = r.u8()? as usize;
    let last_order = r.u8()? as usize;
    let comment_len = r.u16le()? as usize;
    let sample_count = r.u8()? as usize;
    let _attribute = r.u8()?;
    let rows = match r.u8()? {
        0 => 64,
        n => n as usize,
    };
    let channels = r.u8()? as usize;
    if channels == 0 || channels > 32 {
        return Err(ReadError::Invalid("channel count out of range"));
    }
    let pan_bytes = r.take(32)?.to_vec();

    let mut samples = Vec::with_capacity(sample_count);
    for _ in 0..sample_count {
        samples.push(read_sample_header(&mut r)?);
    }

    let order_bytes = r.take(128)?;
    let orders: Vec<u8> = order_bytes
        .iter()
        .take(last_order + 1)
        .take_while(|b| **b != 0xFF && **b != 0xFE)
        .copied()
        .collect();

    // Track data comes before the pattern tables that refer to it.
    let tracks_start = r.position();
    r.skip(TRACK_BYTES * track_count)?;

    let mut patterns = Vec::with_capacity(last_pattern + 1);
    for _ in 0..=last_pattern {
        let mut pattern = Pattern::new(rows, channels);
        // Every pattern lists 32 slots regardless of how many are in use.
        for channel in 0..CHANNELS_PER_PATTERN {
            let track = r.u16le()? as usize;
            if track == 0 || track > track_count || channel >= channels {
                continue;
            }
            let offset = tracks_start + TRACK_BYTES * (track - 1);
            let mut track_reader = Reader::new(data);
            track_reader.seek(offset)?;
            read_track(&mut track_reader, &mut pattern, channel, rows)?;
        }
        patterns.push(pattern);
    }

    r.skip(comment_len)?;
    for sample in samples.iter_mut() {
        read_sample_data(&mut r, sample);
    }

    let channel_pan = (0..channels)
        .map(|chn| {
            // Four bits of pan, spread over the full range.
            let pan = pan_bytes.get(chn).copied().unwrap_or(8) & 0x0F;
            (pan << 4) | 8
        })
        .collect();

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

struct MtmSample {
    sample: Sample,
    byte_len: usize,
    sixteen_bit: bool,
}

fn read_sample_header(r: &mut Reader) -> Result<MtmSample> {
    let name = r.name(22)?;
    let length = r.u32le()?;
    let loop_start = r.u32le()?;
    let loop_end = r.u32le()?;
    let finetune = r.i8()?;
    let volume = r.u8()?;
    let attribute = r.u8()?;

    let sixteen_bit = attribute & 0x01 != 0;
    let divisor = if sixteen_bit { 2 } else { 1 };
    let mut sample = Sample {
        name,
        volume: volume.min(64),
        panning: 128,
        // MOD-style finetune, an eighth of a semitone per step, expressed in
        // XM's 1/128ths.
        finetune: (finetune as i32 * 16).clamp(-128, 127) as i8,
        ..Default::default()
    };
    if loop_end > loop_start && loop_end > 2 {
        sample.loop_start = loop_start / divisor;
        sample.loop_len = (loop_end - loop_start) / divisor;
        sample.loop_type = LoopType::Forward;
    }

    Ok(MtmSample {
        sample,
        byte_len: length as usize,
        sixteen_bit,
    })
}

fn read_sample_data(r: &mut Reader, sample: &mut MtmSample) {
    let raw = r.take_available(sample.byte_len);
    // MultiTracker stores unsigned PCM, unlike MOD's signed samples.
    sample.sample.data = if sample.sixteen_bit {
        raw.as_chunks::<2>()
            .0
            .iter()
            .map(|c| (u16::from_le_bytes([c[0], c[1]]) as i32 - 32_768) as i16)
            .collect()
    } else {
        raw.iter()
            .map(|b| ((*b as i32 - 128) * 256) as i16)
            .collect()
    };
}

/// Read one track's 64 rows into a pattern column.
fn read_track(r: &mut Reader, pattern: &mut Pattern, channel: usize, rows: usize) -> Result<()> {
    for row in 0..rows.min(64) {
        let bytes = r.take(3)?;
        let (note_instr, instr_cmd, param) = (bytes[0], bytes[1], bytes[2]);
        let mut cell = Cell::default();
        if note_instr & 0xFC != 0 {
            // The note occupies the top six bits of the first byte.
            let note = (note_instr >> 2) as i32 + NOTE_OFFSET;
            cell.note = note.clamp(1, 96) as u8;
        }
        cell.instrument = ((note_instr & 0x03) << 4) | (instr_cmd >> 4);
        let (command, param) = translate(instr_cmd & 0x0F, param);
        cell.effect = command;
        cell.param = param;
        pattern.set(row, channel, cell);
    }
    Ok(())
}

/// MTM uses MOD's effect numbering, with a few commands it never wrote.
fn translate(command: u8, param: u8) -> (u8, u8) {
    match command {
        0x0A => {
            // Only one slide direction at a time.
            let param = if param & 0xF0 != 0 {
                param & 0xF0
            } else {
                param & 0x0F
            };
            (effect::VOLUME_SLIDE, param)
        }
        // MultiTracker never wrote a panning command; the byte means nothing.
        0x08 => (effect::NONE, 0),
        0x0E => match param & 0xF0 {
            // Sub-commands MultiTracker did not implement.
            0x00 | 0x30 | 0x40 | 0x60 | 0x70 | 0xF0 => (effect::NONE, 0),
            _ => (effect::EXTENDED, param),
        },
        other => (other, param),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_its_own_signature() {
        assert!(detect(b"MTM\x10rest"));
        assert!(!detect(b"MAS_UTrack_V004"));
        assert!(!detect(b"MTM"), "too short to carry a version");
    }

    #[test]
    fn a_note_is_offset_to_xms_reference_and_stays_in_range() {
        // Note index 1 in the top six bits.
        let data = [0x04u8, 0x00, 0x00];
        let mut r = Reader::new(&data);
        let mut pattern = Pattern::new(1, 1);
        read_track(&mut r, &mut pattern, 0, 1).unwrap();
        assert_eq!(pattern.cell(0, 0).note, 26);

        // The very top of MultiTracker's range still lands inside XM's.
        let data = [0xFCu8, 0x00, 0x00];
        let mut r = Reader::new(&data);
        let mut pattern = Pattern::new(1, 1);
        read_track(&mut r, &mut pattern, 0, 1).unwrap();
        assert_eq!(pattern.cell(0, 0).note, 88);
        assert!(pattern.cell(0, 0).note <= 96, "must stay inside XM's range");
    }

    #[test]
    fn the_instrument_number_spans_two_bytes() {
        // Low two bits of byte 0 are the high bits of the instrument.
        let data = [0x03u8, 0x50, 0x00];
        let mut r = Reader::new(&data);
        let mut pattern = Pattern::new(1, 1);
        read_track(&mut r, &mut pattern, 0, 1).unwrap();
        assert_eq!(pattern.cell(0, 0).instrument, 0x35);
    }

    #[test]
    fn mod_effects_pass_straight_through() {
        assert_eq!(translate(0x01, 0x10), (effect::PORTA_UP, 0x10));
        assert_eq!(translate(0x0C, 0x20), (effect::SET_VOLUME, 0x20));
        assert_eq!(translate(0x0F, 0x06), (effect::SET_SPEED, 0x06));
    }

    #[test]
    fn commands_multitracker_never_wrote_are_dropped() {
        assert_eq!(translate(0x08, 0x40), (effect::NONE, 0));
        assert_eq!(translate(0x0E, 0x30), (effect::NONE, 0));
        assert_eq!(translate(0x0E, 0x90), (effect::EXTENDED, 0x90));
    }

    #[test]
    fn a_volume_slide_keeps_only_one_direction() {
        assert_eq!(translate(0x0A, 0x34), (effect::VOLUME_SLIDE, 0x30));
        assert_eq!(translate(0x0A, 0x04), (effect::VOLUME_SLIDE, 0x04));
    }

    #[test]
    fn unsigned_sample_data_is_recentred() {
        let data = [0u8, 128, 255];
        let mut r = Reader::new(&data);
        let mut sample = MtmSample {
            sample: Sample::default(),
            byte_len: 3,
            sixteen_bit: false,
        };
        read_sample_data(&mut r, &mut sample);
        assert_eq!(sample.sample.data[0], -32_768, "0 is the negative peak");
        assert_eq!(sample.sample.data[1], 0, "128 is silence");
        assert_eq!(sample.sample.data[2], 32_512);
    }

    #[test]
    fn a_file_that_is_not_mtm_is_rejected() {
        assert!(matches!(parse(b"nope"), Err(ReadError::NotThisFormat)));
    }

    #[test]
    fn a_truncated_header_is_an_error_not_a_panic() {
        assert!(parse(b"MTM\x10short").is_err());
    }
}
