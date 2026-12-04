//! End-to-end playback through the real engine and a real output device.
//!
//! These tests open the machine's actual audio output. On a host with no
//! usable output device they skip rather than fail, so the suite still runs
//! in a headless environment.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustamp_audio::vis::WINDOW_LEN;
use rustamp_audio::{output_devices, Engine, PlaybackState};

fn write_wav(path: &Path, sample_rate: u32, channels: u16, seconds: f32) {
    let frames = (sample_rate as f32 * seconds) as usize;
    let bytes_per_frame = channels as usize * 2;
    let data_len = (frames * bytes_per_frame) as u32;
    let mut f = File::create(path).unwrap();
    f.write_all(b"RIFF").unwrap();
    f.write_all(&(36 + data_len).to_le_bytes()).unwrap();
    f.write_all(b"WAVEfmt ").unwrap();
    f.write_all(&16u32.to_le_bytes()).unwrap();
    f.write_all(&1u16.to_le_bytes()).unwrap();
    f.write_all(&channels.to_le_bytes()).unwrap();
    f.write_all(&sample_rate.to_le_bytes()).unwrap();
    f.write_all(&(sample_rate * bytes_per_frame as u32).to_le_bytes())
        .unwrap();
    f.write_all(&(bytes_per_frame as u16).to_le_bytes())
        .unwrap();
    f.write_all(&16u16.to_le_bytes()).unwrap();
    f.write_all(b"data").unwrap();
    f.write_all(&data_len.to_le_bytes()).unwrap();
    for i in 0..frames {
        let v = ((std::f32::consts::TAU * 440.0 * i as f32 / sample_rate as f32).sin() * 12_000.0)
            as i16;
        for _ in 0..channels {
            f.write_all(&v.to_le_bytes()).unwrap();
        }
    }
}

fn temp_wav(name: &str, seconds: f32) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!(
        "rustamp-playback-{}-{name}.wav",
        std::process::id()
    ));
    write_wav(&p, 44_100, 2, seconds);
    p
}

/// True when this machine has an output device we can actually open.
///
/// Hosted CI runners are skipped outright: they list a default device that
/// cannot be opened (Linux has no ALSA card behind it, and on Windows opening
/// it kills the test process), so the device list cannot be trusted there.
/// Set `RUSTAMP_AUDIO_TESTS=1` to run these anyway on a runner with real audio.
fn has_audio_output() -> bool {
    let forced = std::env::var_os("RUSTAMP_AUDIO_TESTS").is_some_and(|v| v == "1");
    if std::env::var_os("CI").is_some() && !forced {
        return false;
    }
    !output_devices().is_empty()
}

/// Poll `check` until it passes or `timeout` elapses.
fn wait_for(timeout: Duration, mut check: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if check() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    check()
}

#[test]
fn enumerating_devices_never_panics() {
    // Whatever the host situation, this must return cleanly.
    let devices = output_devices();
    for d in &devices {
        assert!(!d.id.is_empty(), "a device came back with no id");
        assert!(!d.name.is_empty(), "a device came back with no name");
    }
    assert!(
        devices.iter().filter(|d| d.is_default).count() <= 1,
        "more than one device claimed to be the default"
    );
}

#[test]
fn plays_a_file_and_advances_its_position() {
    if !has_audio_output() {
        eprintln!("skipping: no audio output device on this machine");
        return;
    }
    let path = temp_wav("advance", 3.0);
    let engine = Engine::new();
    engine.set_volume(0.05); // audible test, but quietly
    engine.load(&path, true);

    assert!(
        wait_for(Duration::from_secs(5), || engine.state()
            == PlaybackState::Playing),
        "never reached the playing state: {:?}",
        engine.take_error()
    );
    assert_eq!(engine.sample_rate(), 44_100);
    assert_eq!(engine.channels(), 2);
    let duration = engine.duration().expect("WAV should report a duration");
    assert!((duration.as_secs_f64() - 3.0).abs() < 0.2);

    assert!(
        wait_for(Duration::from_secs(5), || engine.position()
            > Duration::from_millis(250)),
        "position stayed at {:?}",
        engine.position()
    );
    assert!(engine.take_error().is_none(), "playback reported an error");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn audio_reaches_the_visualiser_tap() {
    if !has_audio_output() {
        eprintln!("skipping: no audio output device on this machine");
        return;
    }
    let path = temp_wav("vis", 3.0);
    let engine = Engine::new();
    engine.set_volume(0.5);
    engine.load(&path, true);

    let saw_signal = wait_for(Duration::from_secs(5), || {
        let mut window = [0f32; WINDOW_LEN];
        engine.vis_tap().read_window(&mut window);
        window.iter().any(|s| s.abs() > 0.01)
    });
    assert!(
        saw_signal,
        "the visualiser tap never saw audio: {:?}",
        engine.take_error()
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn pause_holds_position_and_play_resumes_it() {
    if !has_audio_output() {
        eprintln!("skipping: no audio output device on this machine");
        return;
    }
    let path = temp_wav("pause", 5.0);
    let engine = Engine::new();
    engine.set_volume(0.05);
    engine.load(&path, true);
    assert!(wait_for(Duration::from_secs(5), || engine.position()
        > Duration::from_millis(250)));

    engine.pause();
    assert!(wait_for(Duration::from_secs(2), || engine.state()
        == PlaybackState::Paused));
    let held = engine.position();
    std::thread::sleep(Duration::from_millis(400));
    let drift = engine.position().as_millis().abs_diff(held.as_millis());
    assert!(drift < 150, "position moved {drift}ms while paused");

    engine.play();
    assert!(
        wait_for(Duration::from_secs(3), || engine.position()
            > held + Duration::from_millis(200)),
        "playback did not resume from {held:?}"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn seeking_jumps_the_position() {
    if !has_audio_output() {
        eprintln!("skipping: no audio output device on this machine");
        return;
    }
    let path = temp_wav("seek", 10.0);
    let engine = Engine::new();
    engine.set_volume(0.05);
    engine.load(&path, true);
    assert!(wait_for(Duration::from_secs(5), || engine.state()
        == PlaybackState::Playing));

    engine.seek(6.0);
    assert!(
        wait_for(Duration::from_secs(3), || {
            let p = engine.position().as_secs_f64();
            (5.5..7.5).contains(&p)
        }),
        "after seeking to 6s the position was {:?}",
        engine.position()
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn stop_resets_to_the_start_and_silences_the_tap() {
    if !has_audio_output() {
        eprintln!("skipping: no audio output device on this machine");
        return;
    }
    let path = temp_wav("stop", 5.0);
    let engine = Engine::new();
    engine.set_volume(0.05);
    engine.load(&path, true);
    assert!(wait_for(Duration::from_secs(5), || engine.position()
        > Duration::from_millis(250)));

    engine.stop();
    assert!(wait_for(Duration::from_secs(2), || engine.state()
        == PlaybackState::Stopped
        && engine.position() == Duration::ZERO));

    let mut window = [0f32; WINDOW_LEN];
    engine.vis_tap().read_window(&mut window);
    assert!(
        window.iter().all(|s| *s == 0.0),
        "the visualiser was not cleared on stop"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_short_track_runs_to_the_end_and_signals_the_playlist() {
    if !has_audio_output() {
        eprintln!("skipping: no audio output device on this machine");
        return;
    }
    let path = temp_wav("ended", 1.0);
    let engine = Engine::new();
    engine.set_volume(0.05);
    engine.load(&path, true);

    assert!(
        wait_for(Duration::from_secs(10), || engine.take_track_ended()),
        "the track never reported reaching its end (state {:?}, error {:?})",
        engine.state(),
        engine.take_error()
    );
    assert_eq!(engine.state(), PlaybackState::Stopped);
    let _ = std::fs::remove_file(&path);
}
