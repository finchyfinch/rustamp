//! Watch a track change on the real audio output, silently: a crossfade (or,
//! with zero seconds, a gapless join) from one file into another, then a
//! fade-out.
//!
//!     cargo run --release -p rustamp-audio --example transition_trace -- A B [CROSSFADE_SECS]
//!
//! It seeks to just before the end of A so the change comes quickly, and
//! reports when the engine moved on, where the position stood either side,
//! and whether playback ever stopped in between.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rustamp_audio::{Engine, PlaybackState};

fn main() {
    let mut args = std::env::args_os().skip(1);
    let (Some(a), Some(b)) = (
        args.next().map(PathBuf::from),
        args.next().map(PathBuf::from),
    ) else {
        eprintln!("usage: transition_trace A B [CROSSFADE_SECS]");
        std::process::exit(2);
    };
    let crossfade: f64 = args
        .next()
        .and_then(|s| s.to_str().and_then(|s| s.parse().ok()))
        .unwrap_or(2.0);

    let engine = Engine::new();
    // Silent: the output still consumes audio, so everything else is real.
    engine.set_volume(0.0);
    engine.set_crossfade(Duration::from_secs_f64(crossfade));
    engine.load(&a, true);
    let waited = Instant::now();
    while engine.state() != PlaybackState::Playing && waited.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let Some(duration) = engine.duration() else {
        eprintln!("{} did not start, or has no known length", a.display());
        std::process::exit(1);
    };
    engine.set_next(Some(b.clone()));
    let lead = crossfade + 3.0;
    let start_at = (duration.as_secs_f64() - lead).max(0.0);
    engine.seek(start_at);
    std::thread::sleep(Duration::from_millis(50));
    let generation = engine.generation();

    let start = Instant::now();
    let mut moved: Option<(f64, PathBuf)> = None;
    let mut before = Duration::ZERO;
    let mut after: Option<Duration> = None;
    let mut last = engine.position();
    let mut backwards = 0;
    let mut stopped = false;
    while start.elapsed().as_secs_f64() < lead + 4.0 {
        let position = engine.position();
        if engine.state() != PlaybackState::Playing {
            stopped = true;
        }
        if let Some(path) = engine.take_moved_on() {
            moved = Some((start.elapsed().as_secs_f64(), path));
            before = last;
        } else if moved.is_some() && after.is_none() {
            after = Some(position);
        } else if position < last && moved.is_none() {
            backwards += 1;
        }
        last = position;
        std::thread::sleep(Duration::from_millis(2));
    }
    let changes = engine.generation() - generation;

    println!(
        "{} ({:.1} s) -> {}, crossfade {crossfade} s",
        a.display(),
        duration.as_secs_f64(),
        b.display()
    );
    match &moved {
        Some((at, path)) => {
            println!(
                "  moved on after {at:.2} s (from {start_at:.1} s in), to {}",
                path.display()
            );
            println!(
                "  position before: {:.2} s   after: {:.2} s",
                before.as_secs_f64(),
                after.unwrap_or_default().as_secs_f64()
            );
        }
        None => println!("  never moved on"),
    }
    println!("  track changes seen: {changes}");
    println!("  stopped in between: {stopped}");
    println!("  steps backwards before the change: {backwards}");

    // Then a fade-out, timed until the engine stops.
    let fade = Duration::from_millis(1500);
    let asked = Instant::now();
    engine.fade_out(fade);
    while engine.state() == PlaybackState::Playing && asked.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(2));
    }
    println!(
        "  fade-out of {} ms stopped after {} ms",
        fade.as_millis(),
        asked.elapsed().as_millis()
    );

    let ok = moved.as_ref().is_some_and(|(_, path)| *path == b)
        && !stopped
        && changes == 1
        && backwards == 0;
    if !ok {
        std::process::exit(1);
    }
}
