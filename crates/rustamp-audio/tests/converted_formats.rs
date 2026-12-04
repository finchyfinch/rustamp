//! End-to-end cover for the formats RustAmp parses itself.
//!
//! UltraTracker, MultiTracker and DSMI's AMF have no Rust importer, so RustAmp
//! parses them and writes an XM for the player to read. These tests build a
//! minimal file of each format byte by byte — no binary fixtures in the
//! repository — and check the whole path: parse, convert, load, render.

use std::path::PathBuf;

use rustamp_audio::decode::Decoder;

const SAMPLE_LEN: usize = 64;
const RATE: u32 = 44_100;

/// A square wave as signed bytes, which is impossible to mistake for silence.
fn signed_sample() -> Vec<u8> {
    (0..SAMPLE_LEN)
        .map(|i| if i < SAMPLE_LEN / 2 { 64u8 } else { 0xC0 })
        .collect()
}

/// The same wave as unsigned bytes, which is what MTM and AMF store.
fn unsigned_sample() -> Vec<u8> {
    (0..SAMPLE_LEN)
        .map(|i| if i < SAMPLE_LEN / 2 { 192u8 } else { 64 })
        .collect()
}

/// A four-channel UltraTracker v4 module with one looping sample.
fn build_ult() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"MAS_UTrack_V004");
    out.extend_from_slice(&{
        let mut name = b"ult test".to_vec();
        name.resize(32, b' ');
        name
    });
    out.push(0); // no message lines

    out.push(1); // one sample
    let mut name = b"square".to_vec();
    name.resize(32, 0);
    out.extend_from_slice(&name);
    out.extend_from_slice(&[0u8; 12]); // DOS name
    out.extend_from_slice(&0u32.to_le_bytes()); // loop start
    out.extend_from_slice(&(SAMPLE_LEN as u32).to_le_bytes()); // loop end
    out.extend_from_slice(&0u32.to_le_bytes()); // size start
    out.extend_from_slice(&(SAMPLE_LEN as u32).to_le_bytes()); // size end
    out.push(255); // volume, full scale
    out.push(8); // flags: looping
    out.extend_from_slice(&8363u16.to_le_bytes()); // speed
    out.extend_from_slice(&0i16.to_le_bytes()); // finetune

    // Order table: pattern 0, then the terminator.
    let mut orders = vec![0xFFu8; 256];
    orders[0] = 0;
    out.extend_from_slice(&orders);

    out.push(3); // four channels
    out.push(0); // one pattern
    out.extend_from_slice(&[8u8, 8, 8, 8]); // pan positions

    // Pattern data is channel-major. Channel 0 plays a note every 16 rows.
    for channel in 0..4 {
        let mut row = 0;
        while row < 64 {
            if channel == 0 && row % 16 == 0 {
                out.extend_from_slice(&[37, 1, 0, 0, 0]); // note, sample, no effects
                row += 1;
            } else {
                // Run-length encode the empty rows that follow.
                let run = if channel == 0 { 15 } else { 64 };
                out.extend_from_slice(&[0xFC, run as u8, 0, 0, 0, 0, 0]);
                row += run;
            }
        }
    }
    out.extend_from_slice(&signed_sample());
    out
}

/// A four-channel MultiTracker module with one track and one sample.
fn build_mtm() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"MTM");
    out.push(0x10); // version 1.0
    let mut name = b"mtm test".to_vec();
    name.resize(20, 0);
    out.extend_from_slice(&name);
    out.extend_from_slice(&1u16.to_le_bytes()); // one track
    out.push(0); // last pattern
    out.push(0); // last order
    out.extend_from_slice(&0u16.to_le_bytes()); // no comment
    out.push(1); // one sample
    out.push(0); // attribute
    out.push(64); // rows per track
    out.push(4); // four channels
    out.extend_from_slice(&[8u8; 32]); // pan positions

    let mut sample_name = b"square".to_vec();
    sample_name.resize(22, 0);
    out.extend_from_slice(&sample_name);
    out.extend_from_slice(&(SAMPLE_LEN as u32).to_le_bytes()); // length
    out.extend_from_slice(&0u32.to_le_bytes()); // loop start
    out.extend_from_slice(&(SAMPLE_LEN as u32).to_le_bytes()); // loop end
    out.push(0); // finetune
    out.push(64); // volume
    out.push(0); // attribute: 8-bit

    let mut orders = vec![0u8; 128];
    orders[0] = 0;
    out.extend_from_slice(&orders);

    // One track: a note every 16 rows.
    for row in 0..64 {
        if row % 16 == 0 {
            // Note index 36 in the top six bits, sample 1 across both bytes.
            out.push((36u8 << 2) | 0);
            out.push((1u8 << 4) | 0);
            out.push(0);
        } else {
            out.extend_from_slice(&[0, 0, 0]);
        }
    }

    // The pattern's 32 track slots; only channel 0 plays track 1.
    for channel in 0..32u16 {
        out.extend_from_slice(&(if channel == 0 { 1u16 } else { 0 }).to_le_bytes());
    }
    out.extend_from_slice(&unsigned_sample());
    out
}

/// A four-channel DSMI AMF (version 14) with one track and one sample.
fn build_amf() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"AMF");
    out.push(14);
    let mut name = b"amf test".to_vec();
    name.resize(32, 0);
    out.extend_from_slice(&name);
    out.push(1); // one sample
    out.push(1); // one order
    out.extend_from_slice(&1u16.to_le_bytes()); // one track
    out.push(4); // four channels
    out.extend_from_slice(&[0i8 as u8; 32]); // centred panning
    out.push(125); // tempo
    out.push(6); // speed

    // The single order: 64 rows, and channel 0 plays track 1.
    out.extend_from_slice(&64u16.to_le_bytes());
    for channel in 0..4u16 {
        out.extend_from_slice(&(if channel == 0 { 1u16 } else { 0 }).to_le_bytes());
    }

    // Sample header, in the wide (version >= 10) layout.
    out.push(1); // type
    let mut sample_name = b"square".to_vec();
    sample_name.resize(32, 0);
    out.extend_from_slice(&sample_name);
    out.extend_from_slice(&[0u8; 13]); // DOS name
    out.extend_from_slice(&1u32.to_le_bytes()); // data block index
    out.extend_from_slice(&(SAMPLE_LEN as u32).to_le_bytes()); // length
    out.extend_from_slice(&8363u16.to_le_bytes()); // rate
    out.push(64); // volume
    out.extend_from_slice(&0u32.to_le_bytes()); // loop start
    out.extend_from_slice(&(SAMPLE_LEN as u32).to_le_bytes()); // loop end

    // Track map: track 1 refers to real track 1.
    out.extend_from_slice(&1u16.to_le_bytes());

    // The track itself: a note every 16 rows, plus an instrument selection.
    let mut events: Vec<[u8; 3]> = Vec::new();
    events.push([0, 0x80, 0]); // instrument 1
    for row in (0..64).step_by(16) {
        events.push([row as u8, 48, 0xFF]); // note, no volume change
    }
    out.extend_from_slice(&(events.len() as u16).to_le_bytes());
    out.push(0); // padding byte
    for event in &events {
        out.extend_from_slice(event);
    }
    out.extend_from_slice(&unsigned_sample());
    out
}

struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str, data: Vec<u8>) -> TempFile {
        let mut path = std::env::temp_dir();
        path.push(format!("rustamp-converted-{}-{name}", std::process::id()));
        std::fs::write(&path, data).unwrap();
        TempFile(path)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Render up to `seconds` and report the peak level.
fn render_peak(decoder: &mut Decoder, seconds: f64) -> (f32, usize) {
    let mut peak = 0f32;
    let mut frames = 0usize;
    let limit = (seconds * RATE as f64) as usize;
    while frames < limit {
        match decoder.next_block() {
            Ok(Some(block)) => {
                for s in block {
                    assert!(s.is_finite(), "rendered a non-finite sample");
                    peak = peak.max(s.abs());
                }
                frames += block.len() / 2;
            }
            Ok(None) => break,
            Err(e) => panic!("render failed: {e}"),
        }
    }
    (peak, frames)
}

fn check_format(name: &str, data: Vec<u8>, codec: &str) {
    let file = TempFile::new(name, data);
    let mut decoder = Decoder::open(&file.0).unwrap_or_else(|e| panic!("{name} should open: {e}"));

    let info = decoder.info().clone();
    assert_eq!(info.codec, codec, "{name} reported the wrong format");
    assert_eq!(info.sample_rate, RATE);
    assert_eq!(info.channels, 2, "modules render in stereo");
    assert_eq!(
        info.bitrate_kbps, None,
        "a module is synthesised, not decoded"
    );
    let duration = info.duration.expect("a module has a known length");
    assert!(
        duration.as_secs_f64() > 1.0,
        "{name} reported a length of {duration:?}"
    );

    let (peak, frames) = render_peak(&mut decoder, 5.0);
    assert!(frames > 0, "{name} rendered nothing");
    assert!(peak > 0.01, "{name} rendered silence (peak {peak})");
    assert!(
        peak <= 1.0,
        "{name} rendered above full scale (peak {peak})"
    );
}

#[test]
fn an_ultratracker_module_plays() {
    check_format("test.ult", build_ult(), "ult");
}

#[test]
fn a_multitracker_module_plays() {
    check_format("test.mtm", build_mtm(), "mtm");
}

#[test]
fn a_dsmi_amf_module_plays() {
    check_format("test.amf", build_amf(), "amf");
}

#[test]
fn a_module_reports_its_own_title() {
    for (name, data, title) in [
        ("title.ult", build_ult(), "ult test"),
        ("title.mtm", build_mtm(), "mtm test"),
        ("title.amf", build_amf(), "amf test"),
    ] {
        let file = TempFile::new(name, data);
        let decoder = Decoder::open(&file.0).unwrap();
        assert_eq!(decoder.info().title.as_deref(), Some(title), "{name}");
    }
}

#[test]
fn each_converted_format_can_be_seeked() {
    for (name, data) in [
        ("seek.ult", build_ult()),
        ("seek.mtm", build_mtm()),
        ("seek.amf", build_amf()),
    ] {
        let file = TempFile::new(name, data);
        let mut decoder = Decoder::open(&file.0).unwrap();
        decoder.next_block().unwrap();
        decoder.seek(3.0).unwrap_or_else(|e| panic!("{name}: {e}"));
        let position = decoder.position_secs();
        assert!(
            (2.0..4.5).contains(&position),
            "{name} seeked to 3s but reports {position}"
        );
    }
}

#[test]
fn a_file_with_the_right_extension_but_wrong_contents_is_rejected() {
    for name in ["junk.ult", "junk.mtm", "junk.amf"] {
        let file = TempFile::new(name, vec![0u8; 4096]);
        assert!(
            Decoder::open(&file.0).is_err(),
            "{name} should have been rejected"
        );
    }
}

#[test]
fn a_truncated_module_does_not_panic() {
    // Cut each file to a third, which lands part way through the structures.
    for (name, full) in [
        ("cut.ult", build_ult()),
        ("cut.mtm", build_mtm()),
        ("cut.amf", build_amf()),
    ] {
        let mut data = full;
        data.truncate(data.len() / 3);
        let file = TempFile::new(name, data);
        // Either outcome is fine; crashing is not.
        if let Ok(mut decoder) = Decoder::open(&file.0) {
            let _ = render_peak(&mut decoder, 1.0);
        }
    }
}
