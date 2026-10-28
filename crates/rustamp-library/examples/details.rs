//! Print what File Info would show about each file named on the command
//! line, with anything outside ASCII spelled out, since the skin's bitmap
//! font can only show ASCII and this is how to see what a tag really holds.
//!
//!     cargo run -p rustamp-library --example details -- song.mp3 other.flac

use std::path::Path;

/// `text`, with every non-ASCII character written as `\u{...}`.
fn spelled_out(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii() && !c.is_control() {
                c.to_string()
            } else {
                format!("\\u{{{:04x}}}", c as u32)
            }
        })
        .collect()
}

fn main() {
    let paths: Vec<_> = std::env::args_os().skip(1).collect();
    if paths.is_empty() {
        eprintln!("usage: details FILE...");
        std::process::exit(2);
    }
    for arg in paths {
        let path = Path::new(&arg);
        let d = rustamp_library::read_details(path);
        println!("{}", path.display());
        println!("  format:      {:?}", d.format);
        println!("  size:        {:?} bytes", d.size_bytes);
        println!("  length:      {:?}", d.duration);
        println!("  bitrate:     {:?} kbps", d.bitrate_kbps);
        println!("  sample rate: {:?} Hz", d.sample_rate);
        println!("  channels:    {:?}", d.channels);
        println!("  bit depth:   {:?}", d.bit_depth);
        println!("  writable:    {}", d.writable);
        let present = d.fields.present();
        if present.is_empty() {
            println!("  (no tags)");
        }
        for (label, value) in &present {
            println!("  {label:>12}: {}", spelled_out(value));
        }
    }
}
