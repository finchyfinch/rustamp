//! Serialise a [`Song`] as a FastTracker II `.xm`.
//!
//! Writing XM rather than teaching the player three more formats means the
//! parsers only have to understand their own file layout, and playback goes
//! through the same well-exercised path as any other module. XM is a good
//! target: up to 32 channels, 128 instruments, 16-bit samples, per-sample
//! panning and loop modes, and an effect set that is a superset of the MOD
//! effects these formats use.

use super::song::{LoopType, Song};

/// XM's own header sizes, which readers use to skip fields they do not know.
const HEADER_SIZE: u32 = 20 + 256;
const PATTERN_HEADER_SIZE: u32 = 9;
/// FastTracker II writes 263 even though it only fills 243; readers rely on
/// the declared size, and matching what FT2 emits is the safest thing to do.
const INSTRUMENT_HEADER_SIZE: u32 = 263;
const SAMPLE_HEADER_SIZE: u32 = 40;

fn write_string(out: &mut Vec<u8>, text: &str, len: usize) {
    let mut bytes: Vec<u8> = text
        .chars()
        // The format predates Unicode; anything outside Latin-1 becomes a
        // space rather than a mojibake byte sequence.
        .map(|c| if (c as u32) < 0x100 { c as u8 } else { b' ' })
        .collect();
    bytes.resize(len, 0);
    out.extend_from_slice(&bytes[..len]);
}

/// Encode a song as XM bytes.
pub fn write(song: &Song) -> Vec<u8> {
    let mut song = song.clone();
    song.clamp_to_xm();

    let mut out = Vec::new();
    out.extend_from_slice(b"Extended Module: ");
    write_string(&mut out, &song.name, 20);
    out.push(0x1A);
    write_string(&mut out, "RustAmp", 20);
    out.extend_from_slice(&0x0104u16.to_le_bytes());

    out.extend_from_slice(&HEADER_SIZE.to_le_bytes());
    out.extend_from_slice(&(song.orders.len() as u16).to_le_bytes());
    out.extend_from_slice(&song.restart_position.to_le_bytes());
    out.extend_from_slice(&(song.channels as u16).to_le_bytes());
    out.extend_from_slice(&(song.patterns.len() as u16).to_le_bytes());
    out.extend_from_slice(&(song.samples.len() as u16).to_le_bytes());
    // Flag 0 selects the Amiga frequency table, which is what these formats'
    // MOD-derived periods assume.
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(song.default_speed as u16).to_le_bytes());
    out.extend_from_slice(&song.default_bpm.to_le_bytes());

    let mut orders = song.orders.clone();
    orders.resize(256, 0);
    out.extend_from_slice(&orders);

    for pattern in &song.patterns {
        let packed = pack_pattern(pattern, song.channels);
        out.extend_from_slice(&PATTERN_HEADER_SIZE.to_le_bytes());
        out.push(0); // packing type
        out.extend_from_slice(&(pattern.rows as u16).to_le_bytes());
        out.extend_from_slice(&(packed.len() as u16).to_le_bytes());
        out.extend_from_slice(&packed);
    }

    // One instrument per sample: these formats have no separate instrument
    // layer, so the mapping is one to one and every note plays sample 0.
    for sample in &song.samples {
        write_instrument(&mut out, sample);
    }
    out
}

fn write_instrument(out: &mut Vec<u8>, sample: &super::song::Sample) {
    let has_data = !sample.data.is_empty();
    if !has_data {
        // An empty instrument stops at the short header.
        out.extend_from_slice(&29u32.to_le_bytes());
        write_string(out, &sample.name, 22);
        out.push(0);
        out.extend_from_slice(&0u16.to_le_bytes());
        return;
    }

    out.extend_from_slice(&INSTRUMENT_HEADER_SIZE.to_le_bytes());
    write_string(out, &sample.name, 22);
    out.push(0); // instrument type
    out.extend_from_slice(&1u16.to_le_bytes()); // one sample

    out.extend_from_slice(&SAMPLE_HEADER_SIZE.to_le_bytes());
    // Every one of the 96 notes maps to our single sample.
    out.extend_from_slice(&[0u8; 96]);
    out.extend_from_slice(&[0u8; 48]); // volume envelope points
    out.extend_from_slice(&[0u8; 48]); // panning envelope points
    out.extend_from_slice(&[0u8; 8]); // envelope point counts and loop markers
    out.push(0); // volume envelope type: off
    out.push(0); // panning envelope type: off
    out.extend_from_slice(&[0u8; 4]); // vibrato type, sweep, depth, rate
    out.extend_from_slice(&0u16.to_le_bytes()); // volume fadeout
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
                                                // Pad out to the header size FT2 declares.
    let written = 29 + 4 + 96 + 48 + 48 + 8 + 2 + 4 + 2 + 2;
    out.extend(std::iter::repeat_n(
        0u8,
        INSTRUMENT_HEADER_SIZE as usize - written,
    ));

    // --- sample header ---
    let byte_len = sample.data.len() * 2;
    let (loop_start, loop_len) = clamp_loop(sample, sample.data.len());
    out.extend_from_slice(&(byte_len as u32).to_le_bytes());
    out.extend_from_slice(&(loop_start * 2).to_le_bytes());
    out.extend_from_slice(&(loop_len * 2).to_le_bytes());
    out.push(sample.volume.min(64));
    out.push(sample.finetune as u8);
    let loop_bits = match sample.loop_type {
        _ if loop_len == 0 => 0,
        LoopType::None => 0,
        LoopType::Forward => 1,
        LoopType::PingPong => 2,
    };
    // Bit 4 marks 16-bit sample data.
    out.push(loop_bits | 0x10);
    out.push(sample.panning);
    out.push(sample.relative_note as u8);
    out.push(0); // reserved
    write_string(out, &sample.name, 22);

    // --- sample data, delta encoded as XM requires ---
    let mut previous = 0i16;
    for value in &sample.data {
        let delta = value.wrapping_sub(previous);
        out.extend_from_slice(&delta.to_le_bytes());
        previous = *value;
    }
}

/// Keep a loop inside the sample, and drop one that is degenerate.
fn clamp_loop(sample: &super::song::Sample, length: usize) -> (u32, u32) {
    if sample.loop_type == LoopType::None || sample.loop_len == 0 {
        return (0, 0);
    }
    let start = (sample.loop_start as usize).min(length) as u32;
    let max_len = length as u32 - start;
    let len = sample.loop_len.min(max_len);
    if len < 2 {
        (0, 0)
    } else {
        (start, len)
    }
}

/// Pack one pattern into XM's per-cell compressed form.
///
/// A cell either starts with a byte whose top bit is set, in which case the
/// remaining bits say which of the five columns follow, or it is five plain
/// bytes. Empty cells cost one byte, which is why a mostly-empty pattern
/// shrinks so much.
fn pack_pattern(pattern: &super::song::Pattern, channels: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for row in 0..pattern.rows {
        for channel in 0..channels {
            let cell = pattern.cell(row, channel);
            let mut mask = 0x80u8;
            if cell.note != 0 {
                mask |= 0x01;
            }
            if cell.instrument != 0 {
                mask |= 0x02;
            }
            if cell.volume != 0 {
                mask |= 0x04;
            }
            if cell.effect != 0 {
                mask |= 0x08;
            }
            if cell.param != 0 {
                mask |= 0x10;
            }
            out.push(mask);
            if mask & 0x01 != 0 {
                out.push(cell.note);
            }
            if mask & 0x02 != 0 {
                out.push(cell.instrument);
            }
            if mask & 0x04 != 0 {
                out.push(cell.volume);
            }
            if mask & 0x08 != 0 {
                out.push(cell.effect);
            }
            if mask & 0x10 != 0 {
                out.push(cell.param);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracker::song::{effect, volume, Cell, Pattern, Sample};

    fn u16_at(b: &[u8], o: usize) -> u16 {
        u16::from_le_bytes([b[o], b[o + 1]])
    }

    fn u32_at(b: &[u8], o: usize) -> u32 {
        u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
    }

    fn demo_song() -> Song {
        let mut pattern = Pattern::new(64, 4);
        pattern.set(
            0,
            0,
            Cell {
                note: 49,
                instrument: 1,
                volume: volume::set(48),
                effect: effect::SET_SPEED,
                param: 6,
            },
        );
        let mut sample = Sample {
            name: "square".into(),
            data: (0..64)
                .map(|i| if i < 32 { 16_000 } else { -16_000 })
                .collect(),
            volume: 64,
            panning: 128,
            loop_start: 0,
            loop_len: 64,
            loop_type: LoopType::Forward,
            ..Default::default()
        };
        sample.set_c5_speed(8363);
        Song {
            name: "demo".into(),
            channels: 4,
            orders: vec![0],
            patterns: vec![pattern],
            samples: vec![sample],
            ..Default::default()
        }
    }

    #[test]
    fn the_file_starts_with_the_xm_signature() {
        let xm = write(&demo_song());
        assert_eq!(&xm[..17], b"Extended Module: ");
        assert_eq!(xm[37], 0x1A, "the DOS end-of-file marker");
        assert_eq!(u16_at(&xm, 58), 0x0104, "format version");
    }

    #[test]
    fn the_header_declares_the_song_shape() {
        let xm = write(&demo_song());
        assert_eq!(u32_at(&xm, 60), HEADER_SIZE);
        assert_eq!(u16_at(&xm, 64), 1, "one order");
        assert_eq!(u16_at(&xm, 66), 0, "restart position");
        assert_eq!(u16_at(&xm, 68), 4, "four channels");
        assert_eq!(u16_at(&xm, 70), 1, "one pattern");
        assert_eq!(u16_at(&xm, 72), 1, "one instrument");
        assert_eq!(u16_at(&xm, 74), 0, "Amiga frequency table");
        assert_eq!(u16_at(&xm, 76), 6, "default speed");
        assert_eq!(u16_at(&xm, 78), 125, "default BPM");
    }

    #[test]
    fn the_pattern_header_follows_the_order_table() {
        let xm = write(&demo_song());
        let pattern_at = 60 + HEADER_SIZE as usize;
        assert_eq!(u32_at(&xm, pattern_at), PATTERN_HEADER_SIZE);
        assert_eq!(xm[pattern_at + 4], 0, "packing type");
        assert_eq!(u16_at(&xm, pattern_at + 5), 64, "rows");
        let packed = u16_at(&xm, pattern_at + 7) as usize;
        // 64 rows x 4 channels; every empty cell costs one byte, and the one
        // filled cell costs its mask plus five columns.
        assert_eq!(packed, 64 * 4 - 1 + 6);
    }

    #[test]
    fn an_empty_cell_packs_to_a_single_byte() {
        let pattern = Pattern::new(1, 1);
        let packed = pack_pattern(&pattern, 1);
        assert_eq!(packed, vec![0x80]);
    }

    #[test]
    fn a_full_cell_packs_to_a_mask_and_five_columns() {
        let mut pattern = Pattern::new(1, 1);
        pattern.set(
            0,
            0,
            Cell {
                note: 49,
                instrument: 2,
                volume: 0x30,
                effect: 0x0F,
                param: 0x06,
            },
        );
        let packed = pack_pattern(&pattern, 1);
        assert_eq!(packed, vec![0x80 | 0x1F, 49, 2, 0x30, 0x0F, 0x06]);
    }

    #[test]
    fn only_the_columns_that_are_used_are_written() {
        let mut pattern = Pattern::new(1, 1);
        pattern.set(
            0,
            0,
            Cell {
                note: 49,
                instrument: 3,
                ..Default::default()
            },
        );
        let packed = pack_pattern(&pattern, 1);
        assert_eq!(packed, vec![0x80 | 0x01 | 0x02, 49, 3]);
    }

    #[test]
    fn sample_data_is_delta_encoded() {
        let mut song = demo_song();
        song.samples[0].data = vec![0, 100, 100, 50];
        let xm = write(&song);
        // Find the sample data: it is the last 8 bytes for four 16-bit values.
        let tail = &xm[xm.len() - 8..];
        let deltas: Vec<i16> = tail
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(deltas, vec![0, 100, 0, -50]);
    }

    #[test]
    fn the_sample_header_records_a_sixteen_bit_looping_sample() {
        let xm = write(&demo_song());
        // 64 samples of 16-bit data plus the 22-byte name.
        let data_len = 64 * 2;
        let header = xm.len() - data_len - SAMPLE_HEADER_SIZE as usize;
        assert_eq!(u32_at(&xm, header), data_len as u32, "length in bytes");
        assert_eq!(u32_at(&xm, header + 4), 0, "loop start");
        assert_eq!(u32_at(&xm, header + 8), data_len as u32, "loop length");
        assert_eq!(xm[header + 12], 64, "volume");
        assert_eq!(xm[header + 14], 0x11, "forward loop, 16-bit");
        assert_eq!(xm[header + 15], 128, "centre panning");
    }

    #[test]
    fn a_degenerate_loop_is_dropped_rather_than_written() {
        let mut song = demo_song();
        song.samples[0].loop_len = 1;
        let xm = write(&song);
        let data_len = 64 * 2;
        let header = xm.len() - data_len - SAMPLE_HEADER_SIZE as usize;
        assert_eq!(u32_at(&xm, header + 8), 0, "loop length");
        assert_eq!(xm[header + 14], 0x10, "no loop, still 16-bit");
    }

    #[test]
    fn a_loop_running_past_the_sample_is_trimmed() {
        let mut song = demo_song();
        song.samples[0].loop_start = 32;
        song.samples[0].loop_len = 999;
        let xm = write(&song);
        let data_len = 64 * 2;
        let header = xm.len() - data_len - SAMPLE_HEADER_SIZE as usize;
        assert_eq!(u32_at(&xm, header + 4), 64, "loop start in bytes");
        assert_eq!(u32_at(&xm, header + 8), 64, "trimmed to the sample end");
    }

    #[test]
    fn an_instrument_with_no_data_uses_the_short_header() {
        let mut song = demo_song();
        song.samples[0].data.clear();
        let xm = write(&song);
        let instrument_at = xm.len() - 29;
        assert_eq!(u32_at(&xm, instrument_at), 29);
        assert_eq!(u16_at(&xm, instrument_at + 27), 0, "no samples");
    }

    #[test]
    fn names_that_are_too_long_or_not_latin1_are_still_written() {
        let mut song = demo_song();
        song.name = "a very long module name that will not fit at all".into();
        song.samples[0].name = "café ☕ sample".into();
        let xm = write(&song);
        assert_eq!(&xm[17..21], b"a ve");
        // The whole file must still be well formed.
        assert_eq!(u16_at(&xm, 72), 1);
    }

    #[test]
    fn what_we_write_is_what_the_player_can_read() {
        // The whole point of writing XM is that the existing importer and
        // player accept it, so check that rather than only the byte layout.
        let xm = write(&demo_song());
        let module = xmrs::prelude::Module::load_xm(&xm).expect("the XM we wrote should load");
        assert_eq!(module.name.trim(), "demo");
        assert_eq!(module.instrument.len(), 1);

        let mut player = xmrsplayer::prelude::XmrsPlayer::new(&module, 44_100, 0);
        player.set_max_loop_count(1);
        let mut peak = 0i16;
        for sample in player.take(44_100 * 2) {
            peak = peak.max(sample.abs());
        }
        assert!(peak > 1_000, "the module we wrote rendered silence");
    }

    #[test]
    fn the_order_table_is_padded_to_the_full_256_bytes() {
        let xm = write(&demo_song());
        let orders_at = 80;
        assert_eq!(xm[orders_at], 0);
        assert!(xm[orders_at + 1..orders_at + 256].iter().all(|b| *b == 0));
    }
}
