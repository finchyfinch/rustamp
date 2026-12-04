//! Report the structure of a module the hand-written parsers handle.
//!
//! Rendering audio only proves a file was not rejected. This checks the
//! things that would still be wrong if a field offset had drifted: whether
//! samples came back at a plausible length, whether notes land in the range
//! real tracker music uses (an octave error shows up immediately here), and
//! whether the pattern grid is the shape the header promised.
//!
//!     cargo run -p rustamp-audio --example modinfo -- "Y:/Music/MODS"

use std::path::PathBuf;

use rustamp_audio::tracker::song::Song;
use rustamp_audio::tracker::{amf, mtm, ult};

fn parse(path: &PathBuf) -> Option<(&'static str, Song)> {
    let data = std::fs::read(path).ok()?;
    if ult::detect(&data) {
        return ult::parse(&data).ok().map(|s| ("ult", s));
    }
    if mtm::detect(&data) {
        return mtm::parse(&data).ok().map(|s| ("mtm", s));
    }
    if amf::detect(&data) {
        return amf::parse(&data).ok().map(|s| ("amf", s));
    }
    None
}

/// XM note numbers, where 1 is C-0 and 49 is C-4.
fn note_name(note: u8) -> String {
    if note == 0 {
        return "-".into();
    }
    if note >= 97 {
        return "off".into();
    }
    const NAMES: [&str; 12] = [
        "C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-",
    ];
    let index = (note - 1) as usize;
    format!("{}{}", NAMES[index % 12], index / 12)
}

fn main() {
    let target = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            eprintln!("usage: modinfo <file-or-folder>");
            std::process::exit(2);
        });

    let mut files = Vec::new();
    if target.is_dir() {
        if let Ok(entries) = std::fs::read_dir(&target) {
            for entry in entries.flatten() {
                if entry.path().is_file() {
                    files.push(entry.path());
                }
            }
        }
        files.sort();
    } else {
        files.push(target);
    }

    for path in &files {
        let Some((kind, song)) = parse(path) else {
            continue;
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let file_len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);

        let mut notes: Vec<u8> = Vec::new();
        let mut cells_used = 0usize;
        let mut instruments_used = std::collections::BTreeSet::new();
        let mut effects_used = std::collections::BTreeSet::new();
        for pattern in &song.patterns {
            for row in 0..pattern.rows {
                for channel in 0..pattern.channels {
                    let cell = pattern.cell(row, channel);
                    if cell.is_empty() {
                        continue;
                    }
                    cells_used += 1;
                    if cell.note > 0 && cell.note < 97 {
                        notes.push(cell.note);
                    }
                    if cell.instrument > 0 {
                        instruments_used.insert(cell.instrument);
                    }
                    if cell.effect != 0 || cell.param != 0 {
                        effects_used.insert(cell.effect);
                    }
                }
            }
        }
        notes.sort_unstable();

        let empty_samples = song.samples.iter().filter(|s| s.data.is_empty()).count();
        let sample_frames: usize = song.samples.iter().map(|s| s.data.len()).sum();
        // Sample data dominates a module's size, so this ratio catching most
        // of the file is a good sign that the offsets did not drift.
        let coverage = if file_len > 0 {
            sample_frames as f64 * 100.0 / file_len as f64
        } else {
            0.0
        };

        println!("{name}  [{kind}]  {file_len} bytes");
        println!(
            "   {} channels, {} patterns, {} orders, {} samples ({} empty)",
            song.channels,
            song.patterns.len(),
            song.orders.len(),
            song.samples.len(),
            empty_samples
        );
        println!(
            "   {} bpm, speed {}, {} cells used, instruments {}..{}",
            song.default_bpm,
            song.default_speed,
            cells_used,
            instruments_used.first().copied().unwrap_or(0),
            instruments_used.last().copied().unwrap_or(0),
        );
        if notes.is_empty() {
            println!("   NO NOTES AT ALL");
        } else {
            let low = notes[0];
            let high = notes[notes.len() - 1];
            let median = notes[notes.len() / 2];
            let suspicious = if low < 13 || high > 84 {
                "  <-- CHECK"
            } else {
                ""
            };
            println!(
                "   notes {}..{} (median {}), {} played{suspicious}",
                note_name(low),
                note_name(high),
                note_name(median),
                notes.len()
            );
        }
        println!(
            "   {sample_frames} sample frames, {coverage:.0}% of the file{}",
            if coverage < 20.0 { "  <-- LOW" } else { "" }
        );
        let effects: Vec<String> = effects_used.iter().map(|e| format!("{e:02X}")).collect();
        println!("   effects used: {}", effects.join(" "));
        println!();
    }
}
