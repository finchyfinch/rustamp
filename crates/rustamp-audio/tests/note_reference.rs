//! Pin down which XM note plays a sample at its own rate.
//!
//! Every format these parsers read stores notes against a reference note, and
//! the reference is not the same everywhere: FastTracker II plays a sample at
//! its recorded rate on **C-4**, while Impulse Tracker and OpenMPT use
//! **C-5**. Converting a note with the wrong reference transposes the whole
//! module by an octave — which still renders perfectly good audio, so nothing
//! but a pitch measurement catches it.
//!
//! This measures the pitch a ProTracker MOD renders at, and the pitch the XM
//! written by [`rustamp_audio::tracker::xm_writer`] renders at, and requires
//! that the two agree.

use rustamp_audio::tracker::song::{Cell, LoopType, Pattern, Sample, Song};
use rustamp_audio::tracker::xm_writer;
use xmrs::prelude::Module;
use xmrsplayer::prelude::XmrsPlayer;

/// ProTracker's period for C-2, the note a MOD plays at roughly 8287 Hz.
const PERIOD_C2: u16 = 428;
/// XM's C-4: the note FastTracker II plays a sample at its own rate.
const XM_NOTE_C4: u8 = 49;
const SAMPLE_LEN: usize = 64;
const RATE: u32 = 44_100;

/// A looping square wave, so the rendered pitch is unambiguous.
fn square_wave() -> Vec<i16> {
    (0..SAMPLE_LEN)
        .map(|i| if i < SAMPLE_LEN / 2 { 16_000 } else { -16_000 })
        .collect()
}

/// A minimal ProTracker MOD holding one note.
fn build_mod(period: u16) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&[0u8; 20]); // title

    for i in 0..31 {
        out.extend_from_slice(&[0u8; 22]); // name
        if i == 0 {
            let words = (SAMPLE_LEN / 2) as u16;
            out.extend_from_slice(&words.to_be_bytes());
            out.push(0); // finetune
            out.push(64); // volume
            out.extend_from_slice(&0u16.to_be_bytes()); // repeat start
            out.extend_from_slice(&words.to_be_bytes()); // repeat length
        } else {
            out.extend_from_slice(&0u16.to_be_bytes());
            out.extend_from_slice(&[0, 0]);
            out.extend_from_slice(&0u16.to_be_bytes());
            out.extend_from_slice(&1u16.to_be_bytes());
        }
    }

    out.push(1); // one pattern in the order
    out.push(127); // restart
    out.extend_from_slice(&[0u8; 128]); // order table, all pattern 0
    out.extend_from_slice(b"M.K.");

    for row in 0..64 {
        for channel in 0..4 {
            if channel == 0 && row == 0 {
                // Sample 1: its high nibble goes in byte 0, its low nibble in
                // the top of byte 2, with the period split across bytes 0-1.
                let sample = 1u8;
                out.push((sample & 0xF0) | ((period >> 8) as u8 & 0x0F));
                out.push((period & 0xFF) as u8);
                out.push((sample << 4) & 0xF0);
                out.push(0);
            } else {
                out.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    // 8-bit signed sample data.
    for i in 0..SAMPLE_LEN {
        out.push(if i < SAMPLE_LEN / 2 { 62 } else { 0xC2 });
    }
    out
}

/// An XM holding the same sample and one note.
fn build_xm(note: u8) -> Vec<u8> {
    let mut pattern = Pattern::new(64, 4);
    pattern.set(
        0,
        0,
        Cell {
            note,
            instrument: 1,
            ..Default::default()
        },
    );
    let sample = Sample {
        name: "square".into(),
        data: square_wave(),
        loop_start: 0,
        loop_len: SAMPLE_LEN as u32,
        loop_type: LoopType::Forward,
        volume: 64,
        panning: 128,
        // Recorded at the Amiga reference rate, so no transposition applies.
        ..Default::default()
    };
    xm_writer::write(&Song {
        name: "pitch".into(),
        channels: 4,
        orders: vec![0],
        patterns: vec![pattern],
        samples: vec![sample],
        ..Default::default()
    })
}

/// Render a module and estimate the fundamental from zero crossings.
///
/// A looping square wave crosses zero exactly twice per period, which makes
/// this far more robust than picking an FFT peak out of a harmonic series.
fn measure_pitch(module: &Module) -> f64 {
    let mut player = XmrsPlayer::new(module, RATE, 0);
    player.set_max_loop_count(1);

    // Skip the attack, then measure over a fixed window.
    let samples: Vec<i16> = player.take(RATE as usize * 2).collect();
    let left: Vec<i16> = samples
        .iter()
        .skip(RATE as usize / 4)
        .step_by(2)
        .copied()
        .collect();

    let mut crossings = 0usize;
    let mut first = None;
    let mut last = 0usize;
    for (i, pair) in left.windows(2).enumerate() {
        let rising = pair[0] <= 0 && pair[1] > 0;
        if rising {
            if first.is_none() {
                first = Some(i);
            }
            last = i;
            crossings += 1;
        }
    }
    let Some(first) = first else { return 0.0 };
    if crossings < 2 {
        return 0.0;
    }
    let span = (last - first) as f64 / RATE as f64;
    (crossings - 1) as f64 / span
}

#[test]
fn a_mod_and_our_xm_agree_on_pitch_for_the_same_sample() {
    let mod_module = Module::load_mod(&build_mod(PERIOD_C2)).expect("the MOD should load");
    let mod_pitch = measure_pitch(&mod_module);
    assert!(mod_pitch > 0.0, "the MOD rendered no measurable pitch");

    let xm_module = Module::load_xm(&build_xm(XM_NOTE_C4)).expect("the XM should load");
    let xm_pitch = measure_pitch(&xm_module);
    assert!(xm_pitch > 0.0, "the XM rendered no measurable pitch");

    // Within a quarter tone: the two references differ by less than 1%, and an
    // octave error would be a factor of two.
    let ratio = xm_pitch / mod_pitch;
    assert!(
        (0.97..1.03).contains(&ratio),
        "ProTracker C-2 rendered at {mod_pitch:.1} Hz but XM note {XM_NOTE_C4} \
         rendered at {xm_pitch:.1} Hz (ratio {ratio:.3}); the reference note is wrong"
    );
}

#[test]
fn an_octave_up_in_xm_really_is_an_octave() {
    let low = Module::load_xm(&build_xm(XM_NOTE_C4)).unwrap();
    let high = Module::load_xm(&build_xm(XM_NOTE_C4 + 12)).unwrap();
    let ratio = measure_pitch(&high) / measure_pitch(&low);
    assert!(
        (1.94..2.06).contains(&ratio),
        "twelve semitones gave a ratio of {ratio:.3}"
    );
}

#[test]
fn the_written_xm_plays_a_sample_at_its_recorded_rate_on_c4() {
    let module = Module::load_xm(&build_xm(XM_NOTE_C4)).unwrap();
    let pitch = measure_pitch(&module);
    // A 64-frame loop at 8363 Hz is one cycle every 64 frames.
    let expected = 8363.0 / SAMPLE_LEN as f64;
    let ratio = pitch / expected;
    assert!(
        (0.97..1.03).contains(&ratio),
        "expected about {expected:.1} Hz, measured {pitch:.1} Hz"
    );
}
