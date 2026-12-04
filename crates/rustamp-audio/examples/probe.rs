//! Open files with the real decoders and report what came out.
//!
//! Used to check new format support against a folder of real files: it prints
//! the reported format, renders the whole thing, and summarises the audio so
//! silence, clipping and NaNs show up immediately.
//!
//!     cargo run -p rustamp-audio --example probe -- "Y:/Music/MODS"
//!     cargo run -p rustamp-audio --example probe -- --soundfont gm.sf2 "Y:/Music/Midi"

use std::path::PathBuf;

use rustamp_audio::decode::{DecodeOptions, Decoder};

/// Stop rendering a single file after this much audio, so one very long track
/// cannot stall a sweep over a whole folder.
const MAX_SECONDS: f64 = 90.0;

struct Summary {
    frames: usize,
    peak: f32,
    rms: f32,
    non_finite: usize,
}

fn render(decoder: &mut Decoder, sample_rate: u32) -> Result<Summary, String> {
    let mut frames = 0usize;
    let mut peak = 0f32;
    let mut sum_squares = 0f64;
    let mut non_finite = 0usize;
    let limit = (MAX_SECONDS * sample_rate as f64) as usize;

    loop {
        match decoder.next_block() {
            Ok(Some(block)) => {
                for s in block {
                    if !s.is_finite() {
                        non_finite += 1;
                        continue;
                    }
                    peak = peak.max(s.abs());
                    sum_squares += (*s as f64) * (*s as f64);
                }
                frames += block.len() / 2;
                if frames >= limit {
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => return Err(e.to_string()),
        }
    }
    let rms = if frames > 0 {
        (sum_squares / (frames * 2) as f64).sqrt() as f32
    } else {
        0.0
    };
    Ok(Summary {
        frames,
        peak,
        rms,
        non_finite,
    })
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut options = DecodeOptions::default();
    if let Some(i) = args.iter().position(|a| a == "--soundfont") {
        if i + 1 < args.len() {
            options.soundfont = Some(PathBuf::from(args.remove(i + 1)));
            args.remove(i);
        }
    }
    let only: Option<String> = args
        .iter()
        .position(|a| a == "--ext")
        .and_then(|i| args.get(i + 1).cloned())
        .map(|e| e.to_ascii_lowercase());
    args.retain(|a| a != "--ext" && Some(a.to_ascii_lowercase()) != only);

    let target = args.first().map(PathBuf::from).unwrap_or_else(|| {
        eprintln!("usage: probe [--soundfont FILE] [--ext EXT] <file-or-folder>");
        std::process::exit(2);
    });

    let mut files: Vec<PathBuf> = Vec::new();
    if target.is_dir() {
        let Ok(entries) = std::fs::read_dir(&target) else {
            eprintln!("cannot read {}", target.display());
            std::process::exit(1);
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                files.push(path);
            }
        }
        files.sort();
    } else {
        files.push(target);
    }

    if let Some(ext) = &only {
        files.retain(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase() == *ext)
                .unwrap_or(false)
        });
    }

    let mut ok = 0;
    let mut failed = 0;
    let mut silent = 0;
    for path in &files {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match Decoder::open_with(path, &options) {
            Ok(mut decoder) => {
                let info = decoder.info().clone();
                let rate = info.sample_rate;
                match render(&mut decoder, rate) {
                    Ok(s) => {
                        let seconds = s.frames as f64 / rate.max(1) as f64;
                        let declared = info
                            .duration
                            .map(|d| format!("{:.1}s", d.as_secs_f64()))
                            .unwrap_or_else(|| "?".into());
                        let flag = if s.peak <= 0.0001 {
                            silent += 1;
                            "  SILENT"
                        } else if s.non_finite > 0 {
                            "  NON-FINITE"
                        } else {
                            ""
                        };
                        println!(
                            "{name:<28} {:<6} {}Hz {}ch  declared {declared:<8} rendered {seconds:6.1}s  peak {:.3} rms {:.4}{flag}",
                            info.codec, rate, info.channels, s.peak, s.rms
                        );
                        ok += 1;
                    }
                    Err(e) => {
                        println!("{name:<28} RENDER FAILED: {e}");
                        failed += 1;
                    }
                }
            }
            Err(e) => {
                println!("{name:<28} OPEN FAILED: {e}");
                failed += 1;
            }
        }
    }
    println!(
        "\n{ok} ok, {failed} failed, {silent} silent, of {} files",
        files.len()
    );
    if failed > 0 {
        std::process::exit(1);
    }
}
