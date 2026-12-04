//! A tracker song in a neutral shape, between a format parser and the XM
//! serialiser.
//!
//! The formats RustAmp parses itself — UltraTracker, MultiTracker and DSMI's
//! AMF — all describe the same thing: a bank of samples, a grid of patterns,
//! and an order to play them in. Rather than teach the player three more
//! formats, each parser fills in this structure and it is written out as an
//! XM, which the player already reads. That keeps the format-specific code to
//! straight parsing, and the playback path is the one that is already
//! exercised by every other module.

/// A cell's effect column, using XM's own effect numbering so the serialiser
/// stays a plain encoder and each parser owns its own translation.
pub mod effect {
    pub const NONE: u8 = 0;
    pub const ARPEGGIO: u8 = 0x00;
    pub const PORTA_UP: u8 = 0x01;
    pub const PORTA_DOWN: u8 = 0x02;
    pub const TONE_PORTA: u8 = 0x03;
    pub const VIBRATO: u8 = 0x04;
    pub const TONE_PORTA_VOL: u8 = 0x05;
    pub const VIBRATO_VOL: u8 = 0x06;
    pub const TREMOLO: u8 = 0x07;
    pub const SET_PANNING: u8 = 0x08;
    pub const SAMPLE_OFFSET: u8 = 0x09;
    pub const VOLUME_SLIDE: u8 = 0x0A;
    pub const POSITION_JUMP: u8 = 0x0B;
    pub const SET_VOLUME: u8 = 0x0C;
    pub const PATTERN_BREAK: u8 = 0x0D;
    /// The `Exy` family; the parameter's high nibble selects the sub-command.
    pub const EXTENDED: u8 = 0x0E;
    /// Below 0x20 sets ticks per row, at or above sets BPM.
    pub const SET_SPEED: u8 = 0x0F;
    pub const SET_GLOBAL_VOLUME: u8 = 0x10;
    pub const GLOBAL_VOLUME_SLIDE: u8 = 0x11;
    pub const KEY_OFF: u8 = 0x14;
    pub const PANNING_SLIDE: u8 = 0x19;
    pub const MULTI_RETRIG: u8 = 0x1B;
    pub const TREMOR: u8 = 0x1D;
    pub const EXTRA_FINE_PORTA: u8 = 0x21;
}

/// Volume-column encodings, again following XM.
pub mod volume {
    /// No volume-column command.
    pub const NONE: u8 = 0;

    /// Set volume, 0..=64.
    pub fn set(v: u8) -> u8 {
        0x10 + v.min(64)
    }

    /// Set panning, 0..=255 scaled into the column's 16 steps.
    pub fn panning(p: u8) -> u8 {
        0xC0 + (p >> 4)
    }
}

/// How a sample loops.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum LoopType {
    #[default]
    None,
    Forward,
    PingPong,
}

/// One instrument's worth of audio. Always kept as 16-bit here; the
/// serialiser writes 16-bit XM samples, so an 8-bit source is widened once on
/// the way in rather than losing anything on the way out.
#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub name: String,
    pub data: Vec<i16>,
    pub loop_start: u32,
    pub loop_len: u32,
    pub loop_type: LoopType,
    /// 0..=64.
    pub volume: u8,
    /// Sixteenths of a semitone... in XM's units: 1/128 of a semitone.
    pub finetune: i8,
    /// Semitone offset applied on top of the note.
    pub relative_note: i8,
    /// 0..=255, 128 being centre.
    pub panning: u8,
}

impl Sample {
    /// Derive `relative_note` and `finetune` from a sample rate at middle C.
    ///
    /// XM has no "C-5 speed" field: pitch is expressed as a semitone offset
    /// plus a fine offset from the 8363 Hz Amiga reference, so a format that
    /// stores a rate has to be converted.
    pub fn set_c5_speed(&mut self, c5_speed: u32) {
        if c5_speed == 0 {
            return;
        }
        let semitones = 12.0 * (c5_speed as f64 / 8363.0).log2();
        let whole = semitones.round();
        let fraction = semitones - whole;
        self.relative_note = whole.clamp(-128.0, 127.0) as i8;
        self.finetune = (fraction * 128.0).round().clamp(-128.0, 127.0) as i8;
    }
}

/// One cell of a pattern.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    /// 0 for none, 1..=96 for C-0..B-7, 97 for key off.
    pub note: u8,
    /// 0 for none, otherwise a 1-based instrument number.
    pub instrument: u8,
    /// Volume-column byte; see [`volume`].
    pub volume: u8,
    pub effect: u8,
    pub param: u8,
}

impl Cell {
    pub fn is_empty(&self) -> bool {
        *self == Cell::default()
    }
}

/// A grid of cells, `rows` by `channels`.
#[derive(Clone, Debug)]
pub struct Pattern {
    pub rows: usize,
    pub channels: usize,
    cells: Vec<Cell>,
}

impl Pattern {
    pub fn new(rows: usize, channels: usize) -> Pattern {
        Pattern {
            rows,
            channels,
            cells: vec![Cell::default(); rows * channels],
        }
    }

    pub fn cell(&self, row: usize, channel: usize) -> Cell {
        if row < self.rows && channel < self.channels {
            self.cells[row * self.channels + channel]
        } else {
            Cell::default()
        }
    }

    /// Mutable access, ignoring out-of-range coordinates so a malformed file
    /// cannot make the parser panic.
    pub fn set(&mut self, row: usize, channel: usize, cell: Cell) {
        if row < self.rows && channel < self.channels {
            self.cells[row * self.channels + channel] = cell;
        }
    }

    pub fn cell_mut(&mut self, row: usize, channel: usize) -> Option<&mut Cell> {
        if row < self.rows && channel < self.channels {
            Some(&mut self.cells[row * self.channels + channel])
        } else {
            None
        }
    }
}

/// A whole song, ready to be serialised.
#[derive(Clone, Debug)]
pub struct Song {
    pub name: String,
    pub channels: usize,
    /// Ticks per row.
    pub default_speed: u8,
    pub default_bpm: u16,
    pub restart_position: u16,
    /// Pattern index per order slot.
    pub orders: Vec<u8>,
    pub patterns: Vec<Pattern>,
    pub samples: Vec<Sample>,
    /// Initial panning per channel, 0..=255.
    pub channel_pan: Vec<u8>,
}

impl Default for Song {
    fn default() -> Self {
        Song {
            name: String::new(),
            channels: 4,
            default_speed: 6,
            default_bpm: 125,
            restart_position: 0,
            orders: Vec::new(),
            patterns: Vec::new(),
            samples: Vec::new(),
            channel_pan: Vec::new(),
        }
    }
}

impl Song {
    /// Clamp everything to what XM can express, so the serialiser never has to
    /// second-guess a parser.
    pub fn clamp_to_xm(&mut self) {
        self.channels = self.channels.clamp(1, 32);
        // XM stores the channel count as an even number in practice; trackers
        // cope with odd counts, but rounding up costs one silent channel and
        // avoids surprising a reader.
        if self.channels % 2 == 1 {
            self.channels += 1;
        }
        self.orders.truncate(256);
        self.patterns.truncate(256);
        self.samples.truncate(128);
        if self.default_speed == 0 {
            self.default_speed = 6;
        }
        self.default_bpm = self.default_bpm.clamp(32, 255);
        let orders = self.orders.len() as u16;
        if self.restart_position >= orders {
            self.restart_position = 0;
        }
        // Any order pointing past the end would be a silent hang.
        let patterns = self.patterns.len();
        self.orders.retain(|p| (*p as usize) < patterns);
        self.channel_pan.resize(self.channels, 128);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c5_speed_of_the_amiga_reference_is_neutral() {
        let mut s = Sample::default();
        s.set_c5_speed(8363);
        assert_eq!(s.relative_note, 0);
        assert_eq!(s.finetune, 0);
    }

    #[test]
    fn doubling_the_rate_is_an_octave_up() {
        let mut s = Sample::default();
        s.set_c5_speed(8363 * 2);
        assert_eq!(s.relative_note, 12);
        assert_eq!(s.finetune, 0);
    }

    #[test]
    fn halving_the_rate_is_an_octave_down() {
        let mut s = Sample::default();
        s.set_c5_speed(8363 / 2);
        assert_eq!(s.relative_note, -12);
        assert!(s.finetune.abs() <= 1, "finetune was {}", s.finetune);
    }

    #[test]
    fn an_off_note_rate_lands_between_semitones() {
        let mut s = Sample::default();
        // A quarter-tone above the reference.
        s.set_c5_speed((8363.0 * 2f64.powf(0.5 / 12.0)) as u32);
        assert_eq!(s.relative_note, 0);
        assert!(
            (s.finetune as i32 - 64).abs() <= 2,
            "expected about +64, got {}",
            s.finetune
        );
    }

    #[test]
    fn a_zero_rate_is_ignored_rather_than_producing_infinities() {
        let mut s = Sample {
            relative_note: 3,
            ..Default::default()
        };
        s.set_c5_speed(0);
        assert_eq!(s.relative_note, 3, "the existing value should stand");
    }

    #[test]
    fn volume_column_encodes_set_volume_in_xm_units() {
        assert_eq!(volume::set(0), 0x10);
        assert_eq!(volume::set(64), 0x50);
        assert_eq!(volume::set(200), 0x50, "clamped to full scale");
    }

    #[test]
    fn volume_column_encodes_panning_in_sixteen_steps() {
        assert_eq!(volume::panning(0), 0xC0);
        assert_eq!(volume::panning(255), 0xCF);
        assert_eq!(volume::panning(128), 0xC8);
    }

    #[test]
    fn pattern_cells_round_trip_and_ignore_out_of_range() {
        let mut p = Pattern::new(4, 2);
        let cell = Cell {
            note: 49,
            instrument: 1,
            ..Default::default()
        };
        p.set(1, 1, cell);
        assert_eq!(p.cell(1, 1), cell);
        assert!(p.cell(0, 0).is_empty());
        // Out of range writes are dropped, and reads come back empty.
        p.set(99, 99, cell);
        assert!(p.cell(99, 99).is_empty());
        assert!(p.cell_mut(99, 0).is_none());
    }

    #[test]
    fn clamping_rounds_the_channel_count_up_to_an_even_number() {
        let mut song = Song {
            channels: 5,
            ..Default::default()
        };
        song.clamp_to_xm();
        assert_eq!(song.channels, 6);
        assert_eq!(song.channel_pan.len(), 6);
    }

    #[test]
    fn clamping_drops_orders_that_point_past_the_last_pattern() {
        let mut song = Song {
            channels: 4,
            orders: vec![0, 1, 5, 2],
            patterns: vec![
                Pattern::new(64, 4),
                Pattern::new(64, 4),
                Pattern::new(64, 4),
            ],
            ..Default::default()
        };
        song.clamp_to_xm();
        assert_eq!(song.orders, vec![0, 1, 2]);
    }

    #[test]
    fn clamping_fixes_an_impossible_restart_position() {
        let mut song = Song {
            orders: vec![0],
            patterns: vec![Pattern::new(64, 4)],
            restart_position: 40,
            ..Default::default()
        };
        song.clamp_to_xm();
        assert_eq!(song.restart_position, 0);
    }

    #[test]
    fn clamping_gives_a_sane_speed_and_tempo() {
        let mut song = Song {
            default_speed: 0,
            default_bpm: 5,
            ..Default::default()
        };
        song.clamp_to_xm();
        assert_eq!(song.default_speed, 6);
        assert_eq!(song.default_bpm, 32);
    }
}
