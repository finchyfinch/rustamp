//! Tracker module playback, checked against a module built here rather than a
//! third-party fixture, so the test is self-describing and the repository
//! carries no binary blobs.
//!
//! ProTracker's MOD layout is fixed and well documented:
//!
//! | Offset | Contents |
//! | --- | --- |
//! | 0 | 20 bytes of song title |
//! | 20 | 31 sample headers of 30 bytes each |
//! | 950 | song length, then the restart position |
//! | 952 | 128-byte pattern order table |
//! | 1080 | `M.K.` magic |
//! | 1084 | patterns, 64 rows x 4 channels x 4 bytes |
//! | then | raw 8-bit signed sample data |

use std::path::PathBuf;

use rustamp_audio::decode::Decoder;

/// Period for C-2 in ProTracker's table.
const PERIOD_C2: u16 = 428;
const SAMPLE_BYTES: usize = 64;

/// Build a one-pattern, four-channel MOD that plays a square wave.
fn build_mod() -> Vec<u8> {
    let mut out = Vec::new();

    // Song title, padded to 20 bytes.
    let mut title = b"rustamp test".to_vec();
    title.resize(20, 0);
    out.extend_from_slice(&title);

    // 31 sample headers. Only the first carries anything.
    for i in 0..31 {
        let mut name = vec![0u8; 22];
        if i == 0 {
            name[..6].copy_from_slice(b"square");
        }
        out.extend_from_slice(&name);
        if i == 0 {
            let words = (SAMPLE_BYTES / 2) as u16;
            out.extend_from_slice(&words.to_be_bytes()); // length in words
            out.push(0); // finetune
            out.push(64); // volume, full
            out.extend_from_slice(&0u16.to_be_bytes()); // repeat start
            out.extend_from_slice(&words.to_be_bytes()); // repeat length: loops
        } else {
            out.extend_from_slice(&0u16.to_be_bytes());
            out.push(0);
            out.push(0);
            out.extend_from_slice(&0u16.to_be_bytes());
            out.extend_from_slice(&1u16.to_be_bytes());
        }
    }

    out.push(1); // song length: one pattern in the order
    out.push(127); // restart position
    let mut order = vec![0u8; 128];
    order[0] = 0;
    out.extend_from_slice(&order);
    out.extend_from_slice(b"M.K.");

    // One pattern: a note on channel 0 every 16 rows so there is sound
    // throughout, and silence on the other channels.
    for row in 0..64 {
        for channel in 0..4 {
            if channel == 0 && row % 16 == 0 {
                let sample = 1u8;
                let period = PERIOD_C2;
                out.push((sample & 0xF0) | ((period >> 8) as u8 & 0x0F));
                out.push((period & 0xFF) as u8);
                out.push((sample << 4) & 0xF0); // low sample bits, effect 0
                out.push(0); // effect parameter
            } else {
                out.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }

    // Sample data: a square wave, which is impossible to mistake for silence.
    for i in 0..SAMPLE_BYTES {
        out.push(if i < SAMPLE_BYTES / 2 { 64 } else { 0xC0 });
    }
    out
}

struct TempModule(PathBuf);

impl TempModule {
    fn new(name: &str) -> TempModule {
        let mut path = std::env::temp_dir();
        path.push(format!("rustamp-tracker-{}-{name}", std::process::id()));
        std::fs::write(&path, build_mod()).unwrap();
        TempModule(path)
    }
}

impl Drop for TempModule {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn a_mod_file_opens_and_reports_its_format() {
    let module = TempModule::new("open.mod");
    let decoder = Decoder::open(&module.0).expect("the module should load");
    let info = decoder.info();
    assert_eq!(info.sample_rate, 44_100);
    assert_eq!(info.channels, 2, "modules are rendered in stereo");
    assert_eq!(info.codec, "mod");
    // A module is synthesised, so a bitrate would be meaningless.
    assert_eq!(info.bitrate_kbps, None);
    let duration = info.duration.expect("a module has a known length");
    // 64 rows at the default six ticks a row and 125 BPM is 7.68 seconds.
    assert!(
        (duration.as_secs_f64() - 7.68).abs() < 1.0,
        "duration was {duration:?}"
    );
}

#[test]
fn a_mod_file_renders_audible_audio() {
    let module = TempModule::new("render.mod");
    let mut decoder = Decoder::open(&module.0).unwrap();

    let mut peak = 0f32;
    let mut frames = 0usize;
    // Render a couple of seconds, which is plenty to hit the first note.
    while frames < 44_100 * 2 {
        match decoder.next_block().unwrap() {
            Some(block) => {
                for s in block {
                    peak = peak.max(s.abs());
                }
                frames += block.len() / 2;
            }
            None => break,
        }
    }
    assert!(frames > 0, "nothing was rendered");
    assert!(peak > 0.01, "the module rendered silence (peak {peak})");
    assert!(peak <= 1.0, "samples should be normalised, peak was {peak}");
}

#[test]
fn a_mod_file_runs_to_an_end_rather_than_looping_for_ever() {
    let module = TempModule::new("end.mod");
    let mut decoder = Decoder::open(&module.0).unwrap();

    let mut frames = 0usize;
    // Give it well over the song's length; it must stop of its own accord.
    let limit = 44_100 * 30;
    while frames < limit {
        match decoder.next_block().unwrap() {
            Some(block) => frames += block.len() / 2,
            None => break,
        }
    }
    assert!(decoder.is_finished(), "the module never reported an end");
    assert!(frames < limit, "the module played past its own length");
}

#[test]
fn the_position_advances_as_a_module_plays() {
    let module = TempModule::new("position.mod");
    let mut decoder = Decoder::open(&module.0).unwrap();
    assert_eq!(decoder.position_secs(), 0.0);

    let mut frames = 0usize;
    while frames < 44_100 {
        match decoder.next_block().unwrap() {
            Some(block) => frames += block.len() / 2,
            None => break,
        }
    }
    let position = decoder.position_secs();
    assert!(
        (0.5..2.0).contains(&position),
        "after a second of audio the position was {position}"
    );
}

#[test]
fn seeking_a_module_moves_the_position() {
    let module = TempModule::new("seek.mod");
    let mut decoder = Decoder::open(&module.0).unwrap();
    decoder.next_block().unwrap();

    decoder.seek(4.0).expect("modules should be seekable");
    let position = decoder.position_secs();
    assert!(
        (3.0..5.0).contains(&position),
        "after seeking to 4s the position was {position}"
    );
    // And it still renders from there.
    assert!(decoder.next_block().unwrap().is_some());
}

#[test]
fn seeking_back_to_the_start_replays_the_module() {
    let module = TempModule::new("rewind.mod");
    let mut decoder = Decoder::open(&module.0).unwrap();
    while decoder.next_block().unwrap().is_some() {}
    assert!(decoder.is_finished());

    decoder.seek(0.0).unwrap();
    assert!(!decoder.is_finished(), "seeking should clear the end flag");
    assert!(decoder.next_block().unwrap().is_some());
}

#[test]
fn a_file_that_only_looks_like_a_module_is_rejected() {
    let mut path = std::env::temp_dir();
    path.push(format!("rustamp-fake-{}.mod", std::process::id()));
    std::fs::write(&path, vec![0u8; 2048]).unwrap();
    assert!(Decoder::open(&path).is_err());
    let _ = std::fs::remove_file(&path);
}
