//! Play a file silently and watch the reported position, to check that it
//! only ever moves forward — the position slider draws exactly this value.
//!
//!     cargo run --release -p rustamp-audio --example position_trace -- song.mp3 [SECONDS]
//!
//! Halfway through it seeks back to one second in, which is the one place the
//! position is allowed to go backwards.

use std::time::{Duration, Instant};

use rustamp_audio::{Engine, PlaybackState};

fn main() {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("usage: position_trace FILE [SECONDS]");
        std::process::exit(2);
    };
    let seconds: f64 = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(6.0);

    let engine = Engine::new();
    // Silent: the output still consumes audio, so the clock still runs.
    engine.set_volume(0.0);
    engine.load(&path, true);
    let waited = Instant::now();
    while engine.state() != PlaybackState::Playing && waited.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    if engine.state() != PlaybackState::Playing {
        eprintln!("playback never started");
        std::process::exit(1);
    }

    let start = Instant::now();
    let mut samples: Vec<(Duration, Duration)> = Vec::new();
    let mut seek_at = None;
    while start.elapsed().as_secs_f64() < seconds {
        if seek_at.is_none() && start.elapsed().as_secs_f64() >= seconds / 2.0 {
            seek_at = Some(samples.len());
            engine.seek(1.0);
        }
        samples.push((start.elapsed(), engine.position()));
        std::thread::sleep(Duration::from_millis(2));
    }
    engine.stop();

    let mut backwards = 0;
    let mut worst_back = Duration::ZERO;
    let mut biggest_step = Duration::ZERO;
    // The seek is meant to jump back once. It is carried out on the audio
    // thread, so the jump lands a reading or two after it was asked for;
    // allow exactly one backward step in the moments that follow.
    let mut seek_pending = false;
    for (i, pair) in samples.windows(2).enumerate() {
        let (a, b) = (pair[0].1, pair[1].1);
        if Some(i + 1) == seek_at {
            seek_pending = true;
        }
        if seek_pending && b < a {
            seek_pending = false;
            continue;
        }
        if b < a {
            backwards += 1;
            worst_back = worst_back.max(a - b);
        } else {
            biggest_step = biggest_step.max(b - a);
        }
    }

    // How closely the position keeps pace with the wall clock after the seek.
    let after = &samples[seek_at.unwrap_or(0)..];
    let (first, last) = (after[after.len() / 4], after[after.len() - 1]);
    let pace = (last.1.as_secs_f64() - first.1.as_secs_f64())
        / (last.0.as_secs_f64() - first.0.as_secs_f64()).max(1e-9);

    println!("{} readings over {seconds:.1} s", samples.len());
    println!("  steps backwards:      {backwards}");
    println!("  worst step backwards: {} ms", worst_back.as_millis());
    println!("  biggest step forward: {} ms", biggest_step.as_millis());
    println!("  pace against the wall clock: {pace:.3}x");
    if backwards > 0 {
        std::process::exit(1);
    }
}
