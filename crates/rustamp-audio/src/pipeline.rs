//! Everything between the decoders and the output's ring buffer.
//!
//! One track plays at a time, except at a crossfade, when the next one is
//! opened early and mixed in while the first fades out. With crossfading
//! off, the next track still opens the moment the first runs out, so albums
//! play without a gap. Either way the output receives a single stream at its
//! own rate and channel count, with the equalizer applied to the mix.
//!
//! None of this touches the audio device, so it is tested by playing real
//! files into a ring buffer and reading back what would have been heard.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::decode::{DecodeError, DecodeOptions, Decoder, TrackInfo};
use crate::eq::Equalizer;
use crate::resample::Resampler;
use crate::ring;

/// Frames converted per step: small enough to keep the ring topped up
/// smoothly and to start a crossfade close to the right moment, large enough
/// not to spend the time on bookkeeping.
const CHUNK_FRAMES: usize = 1024;

/// One track, decoded and converted to the output's rate and channels.
pub(crate) struct Source {
    pub(crate) path: PathBuf,
    pub(crate) info: TrackInfo,
    decoder: Decoder,
    resampler: Resampler,
    /// The output's format.
    rate: u32,
    channels: usize,
    /// Converted audio not yet handed on.
    ready: Vec<f32>,
    /// The decoder has nothing more to give.
    exhausted: bool,
    /// Where the track was last started from, and how much has been handed
    /// on since — which says exactly how much is left, whatever size of
    /// block the decoder happens to work in.
    origin_secs: f64,
    taken: u64,
}

impl Source {
    pub(crate) fn open(
        path: &Path,
        options: &DecodeOptions,
        rate: u32,
        channels: usize,
    ) -> Result<Source, DecodeError> {
        Ok(Source::new(
            path,
            Decoder::open_with(path, options)?,
            rate,
            channels,
        ))
    }

    pub(crate) fn new(path: &Path, decoder: Decoder, rate: u32, channels: usize) -> Source {
        let info = decoder.info().clone();
        let channels = channels.max(1);
        Source {
            path: path.to_path_buf(),
            resampler: Resampler::new(info.sample_rate, rate, channels),
            info,
            decoder,
            rate,
            channels,
            ready: Vec::new(),
            exhausted: false,
            origin_secs: 0.0,
            taken: 0,
        }
    }

    /// Convert for a different output, e.g. after switching device.
    fn retarget(&mut self, rate: u32, channels: usize) {
        self.rate = rate;
        self.channels = channels.max(1);
        self.resampler
            .reconfigure(self.info.sample_rate, rate, self.channels);
        self.ready.clear();
    }

    /// Up to `frames` of converted audio; fewer only when the track ends.
    fn take(&mut self, frames: usize) -> (Vec<f32>, Option<DecodeError>) {
        let want = frames * self.channels;
        let mut error = None;
        while self.ready.len() < want && !self.exhausted {
            match self.decoder.next_block() {
                Ok(Some(block)) => {
                    let matched = crate::engine::match_channels(
                        block,
                        self.info.channels as usize,
                        self.channels,
                    );
                    self.resampler.process(&matched, &mut self.ready);
                }
                Ok(None) => self.exhausted = true,
                Err(e) => {
                    self.exhausted = true;
                    error = Some(e);
                }
            }
        }
        // Whole frames only.
        let n = want.min(self.ready.len()) / self.channels * self.channels;
        self.taken += (n / self.channels) as u64;
        (self.ready.drain(..n).collect(), error)
    }

    fn finished(&self) -> bool {
        self.exhausted && self.ready.is_empty()
    }

    /// Seconds still to hand on, when the track's length is known.
    fn remaining_secs(&self) -> Option<f64> {
        let played = self.origin_secs + self.taken as f64 / self.rate.max(1) as f64;
        self.info
            .duration
            .map(|d| (d.as_secs_f64() - played).max(0.0))
    }

    fn seek(&mut self, secs: f64) -> Result<(), DecodeError> {
        self.decoder.seek(secs)?;
        self.ready.clear();
        self.exhausted = false;
        self.resampler.reset();
        self.origin_secs = secs;
        self.taken = 0;
        Ok(())
    }
}

/// The next track, fading in over the end of the current one.
struct Incoming {
    source: Source,
    /// Frames of the fade gone by, of `total`.
    done: u64,
    total: u64,
}

/// Where a following track's audio begins, in frames handed to the output,
/// so the display can switch to it exactly when it is heard rather than
/// when it was decoded, a ring-buffer's length earlier.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Handoff {
    pub(crate) frame: u64,
    pub(crate) path: PathBuf,
    pub(crate) info: TrackInfo,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Event {
    /// Something failed; the message is for the user.
    Error(String),
    /// The next track has been taken up, or tried and found unplayable:
    /// the caller should forget it rather than offer it again.
    TookNext,
    /// Everything has been played and the ring is empty.
    Ended,
}

/// What dropping unheard audio left behind.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Flushed {
    /// A next track that was fading in and has been dropped — still to come.
    pub(crate) next: Option<PathBuf>,
    /// A track that had already taken over but was not heard yet — it is now
    /// the one playing.
    pub(crate) adopted: Option<Handoff>,
}

pub(crate) struct Pipeline {
    current: Option<Source>,
    incoming: Option<Incoming>,
    /// Following tracks queued but not heard yet, in order.
    handoffs: VecDeque<Handoff>,
    eq: Equalizer,
    /// Mixed, equalized audio waiting for room in the ring.
    pending: Vec<f32>,
    /// Frames handed to the ring, in the output's count of frames played.
    pushed: u64,
    /// The output's format.
    rate: u32,
    channels: usize,
    /// The last track has run out; waiting for the ring to empty.
    draining: bool,
}

impl Pipeline {
    pub(crate) fn new(rate: u32, channels: usize) -> Pipeline {
        let channels = channels.max(1);
        Pipeline {
            current: None,
            incoming: None,
            handoffs: VecDeque::new(),
            eq: Equalizer::new(rate, channels),
            pending: Vec::new(),
            pushed: 0,
            rate,
            channels,
            draining: false,
        }
    }

    pub(crate) fn eq_mut(&mut self) -> &mut Equalizer {
        &mut self.eq
    }

    pub(crate) fn has_track(&self) -> bool {
        self.current.is_some()
    }

    pub(crate) fn current_info(&self) -> Option<TrackInfo> {
        self.current.as_ref().map(|c| c.info.clone())
    }

    /// Play `source` from here, dropping anything else in flight.
    pub(crate) fn set_track(&mut self, source: Source) {
        self.current = Some(source);
        self.cancel();
    }

    pub(crate) fn clear_track(&mut self) {
        self.current = None;
        self.cancel();
    }

    fn cancel(&mut self) {
        self.incoming = None;
        self.handoffs.clear();
        self.pending.clear();
        self.draining = false;
    }

    /// Drop everything not yet heard, as the ring has just been emptied.
    /// `played` is the output's frame count now, which is where the next
    /// frame handed over will be heard.
    pub(crate) fn flush(&mut self, played: u64) -> Flushed {
        let mut flushed = Flushed::default();
        if let Some(incoming) = self.incoming.take() {
            // Its handoff is the most recent one.
            self.handoffs.pop_back();
            flushed.next = Some(incoming.source.path);
        }
        flushed.adopted = self.handoffs.drain(..).next_back();
        self.pending.clear();
        self.draining = false;
        self.pushed = played;
        self.eq.reset();
        flushed
    }

    /// Jump to `secs` in the current track, dropping everything unheard.
    pub(crate) fn seek(&mut self, secs: f64, played: u64) -> (Flushed, Result<(), DecodeError>) {
        let flushed = self.flush(played);
        let result = match self.current.as_mut() {
            Some(current) => current.seek(secs),
            None => Ok(()),
        };
        (flushed, result)
    }

    /// Work in a new output format, e.g. after opening a different device.
    pub(crate) fn reformat(&mut self, rate: u32, channels: usize, played: u64) -> Flushed {
        let flushed = self.flush(played);
        self.rate = rate;
        self.channels = channels.max(1);
        self.eq.reconfigure(rate, self.channels);
        if let Some(current) = self.current.as_mut() {
            current.retarget(rate, self.channels);
        }
        flushed
    }

    /// The following track the output has now reached, if it has.
    pub(crate) fn heard(&mut self, played: u64) -> Option<Handoff> {
        if self.handoffs.front()?.frame <= played {
            self.handoffs.pop_front()
        } else {
            None
        }
    }

    /// If the current track is within `crossfade` of its end, how long the
    /// fade into the next should last.
    fn fade_window(&self, crossfade: Duration) -> Option<f64> {
        let current = self.current.as_ref()?;
        let duration = current.info.duration?.as_secs_f64();
        let remaining = current.remaining_secs()?;
        // A short track fades over no more than half of itself.
        let window = crossfade.as_secs_f64().min(duration / 2.0);
        (remaining <= window).then_some(remaining.max(0.01))
    }

    /// Decode, mix, equalize and queue until the ring is full.
    ///
    /// `next` is the track to follow this one: it is opened early and mixed
    /// in when `crossfade` is set, or the moment this one ends when it is
    /// not. `TookNext` says it was taken up.
    pub(crate) fn fill(
        &mut self,
        ring: &mut ring::Producer,
        next: Option<&Path>,
        crossfade: Duration,
        options: &DecodeOptions,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        // Taken up at most once per call.
        let mut next = next;
        let ch = self.channels;
        loop {
            if !self.pending.is_empty() {
                let written = ring.push(&self.pending);
                self.pushed += (written / ch) as u64;
                self.pending.drain(..written);
                if !self.pending.is_empty() {
                    break; // the ring is full
                }
            }
            if ring.free() == 0 {
                break;
            }
            if self.draining {
                // Everything is queued; once the ring empties it has all
                // been heard.
                if ring.free() == ring.capacity() {
                    self.draining = false;
                    events.push(Event::Ended);
                }
                break;
            }
            if self.current.is_none() {
                break;
            }

            // Close enough to the end: bring the next track in.
            if self.incoming.is_none() && !crossfade.is_zero() {
                if let (Some(path), Some(fade)) = (next, self.fade_window(crossfade)) {
                    next = None;
                    events.push(Event::TookNext);
                    match Source::open(path, options, self.rate, ch) {
                        Ok(source) => {
                            self.handoffs.push_back(Handoff {
                                frame: self.pushed + (self.pending.len() / ch) as u64,
                                path: path.to_path_buf(),
                                info: source.info.clone(),
                            });
                            let total = ((fade * self.rate as f64) as u64).max(1);
                            self.incoming = Some(Incoming {
                                source,
                                done: 0,
                                total,
                            });
                        }
                        Err(e) => events.push(Event::Error(format!("{}: {e}", path.display()))),
                    }
                }
            }

            let current = self.current.as_mut().expect("checked above");
            let (mut chunk, error) = current.take(CHUNK_FRAMES);
            let current_done = current.finished();
            if let Some(e) = error {
                events.push(Event::Error(e.to_string()));
            }

            let mut promote = false;
            if let Some(incoming) = self.incoming.as_mut() {
                let (fresh, error) = incoming.source.take(CHUNK_FRAMES);
                if let Some(e) = error {
                    events.push(Event::Error(e.to_string()));
                }
                mix(&mut chunk, &fresh, ch, incoming.done, incoming.total);
                incoming.done += (chunk.len() / ch) as u64;
                // The fade is over, or the old track ran out first.
                promote = incoming.done >= incoming.total || current_done;
            }

            if promote {
                let incoming = self.incoming.take().expect("just checked");
                self.current = Some(incoming.source);
            } else if current_done && self.incoming.is_none() {
                // No crossfade: open the next track the moment this one runs
                // out, so it follows on the very next sample.
                match next.take() {
                    Some(path) => {
                        events.push(Event::TookNext);
                        match Source::open(path, options, self.rate, ch) {
                            Ok(source) => {
                                let queued = (self.pending.len() + chunk.len()) / ch;
                                self.handoffs.push_back(Handoff {
                                    frame: self.pushed + queued as u64,
                                    path: path.to_path_buf(),
                                    info: source.info.clone(),
                                });
                                self.current = Some(source);
                            }
                            Err(e) => {
                                events.push(Event::Error(format!("{}: {e}", path.display())));
                                self.draining = true;
                            }
                        }
                    }
                    None => self.draining = true,
                }
            }

            self.eq.process(&mut chunk);
            self.pending.extend_from_slice(&chunk);
        }
        events
    }
}

/// Mix `fresh` into `out` over a crossfade `total` frames long, `done` of
/// which have already gone by. The outgoing track falls as the incoming one
/// rises, along quarter cosine and sine curves, so their combined power
/// stays level rather than dipping in the middle.
fn mix(out: &mut Vec<f32>, fresh: &[f32], channels: usize, done: u64, total: u64) {
    // The outgoing track may already have run out: silence from there.
    if out.len() < fresh.len() {
        out.resize(fresh.len(), 0.0);
    }
    for (k, frame) in out.chunks_mut(channels).enumerate() {
        let t = ((done + k as u64) as f32 / total.max(1) as f32).min(1.0);
        let angle = t * std::f32::consts::FRAC_PI_2;
        let (fall, rise) = (angle.cos(), angle.sin());
        for (c, sample) in frame.iter_mut().enumerate() {
            let incoming = fresh.get(k * channels + c).copied().unwrap_or(0.0);
            *sample = *sample * fall + incoming * rise;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    /// A stereo 16-bit WAV of `frames` frames, every sample `value`.
    fn wav(name: &str, frames: usize, value: i16) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "rustamp-pipeline-{}-{name}.wav",
            std::process::id()
        ));
        let data_len = (frames * 4) as u32;
        let mut bytes = Vec::with_capacity(44 + data_len as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&RATE.to_le_bytes());
        bytes.extend_from_slice(&(RATE * 4).to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for _ in 0..frames * 2 {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[derive(Default)]
    struct Run {
        /// The left channel of everything heard.
        heard: Vec<f32>,
        handoffs: Vec<(u64, PathBuf)>,
        errors: Vec<String>,
        ended: bool,
    }

    /// Play `first` through a pipeline into a ring and out again, the way
    /// the audio output would, with `next` queued to follow.
    fn play(first: &Path, mut next: Option<PathBuf>, crossfade: Duration) -> Run {
        let options = DecodeOptions::default();
        let mut pipeline = Pipeline::new(RATE, 2);
        pipeline.set_track(Source::open(first, &options, RATE, 2).unwrap());
        let (mut producer, mut consumer) = ring::channel(4096 * 2);
        let mut run = Run::default();
        let mut scratch = vec![0.0f32; 512 * 2];
        let mut played = 0u64;
        for _ in 0..100_000 {
            for event in pipeline.fill(&mut producer, next.as_deref(), crossfade, &options) {
                match event {
                    Event::TookNext => next = None,
                    Event::Error(e) => run.errors.push(e),
                    Event::Ended => run.ended = true,
                }
            }
            if run.ended {
                break;
            }
            let n = consumer.available().min(scratch.len());
            consumer.pop(&mut scratch[..n]);
            run.heard
                .extend(scratch[..n].chunks(2).map(|frame| frame[0]));
            played += (n / 2) as u64;
            while let Some(handoff) = pipeline.heard(played) {
                run.handoffs.push((handoff.frame, handoff.path));
            }
        }
        run
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn with_crossfade_off_the_next_track_follows_on_the_very_next_sample() {
        let (a, b) = (wav("gap-a", 3_000, 8_192), wav("gap-b", 2_000, -8_192));
        let run = play(&a, Some(b.clone()), Duration::ZERO);
        let _ = (std::fs::remove_file(&a), std::fs::remove_file(&b));
        assert_eq!(run.heard.len(), 5_000, "nothing lost and nothing added");
        assert!(
            run.heard[..3_000].iter().all(|s| near(*s, 0.25)),
            "the first track, whole"
        );
        assert!(
            run.heard[3_000..].iter().all(|s| near(*s, -0.25)),
            "then the second, with no gap"
        );
        assert_eq!(
            run.handoffs,
            vec![(3_000, b)],
            "the switch lands on the first frame of the second"
        );
        assert!(run.ended);
        assert!(run.errors.is_empty(), "{:?}", run.errors);
    }

    #[test]
    fn without_a_next_track_the_first_plays_out_and_ends() {
        let a = wav("alone", 3_000, 8_192);
        let run = play(&a, None, Duration::from_millis(500));
        let _ = std::fs::remove_file(&a);
        assert_eq!(run.heard.len(), 3_000);
        assert!(run.ended);
        assert!(run.handoffs.is_empty());
    }

    #[test]
    fn a_crossfade_overlaps_the_tracks_by_its_length() {
        let (a, b) = (wav("xf-a", 44_100, 16_384), wav("xf-b", 44_100, 16_384));
        let run = play(&a, Some(b.clone()), Duration::from_millis(250));
        let _ = (std::fs::remove_file(&a), std::fs::remove_file(&b));
        let fade = 11_025usize;
        let overlap = 88_200 - run.heard.len();
        assert!(
            (fade - CHUNK_FRAMES..=fade).contains(&overlap),
            "overlapped by {overlap} frames, wanted about {fade}"
        );
        // Midway, equal power sums two identical signals to about 0.707.
        let peak = run.heard.iter().copied().fold(0.0f32, f32::max);
        assert!((0.68..0.72).contains(&peak), "peak {peak}");
        assert!(
            near(*run.heard.last().unwrap(), 0.5),
            "ends on the second track alone"
        );
        assert!(near(run.heard[0], 0.5), "starts on the first alone");
        // The display switches where the second track starts to be heard.
        assert_eq!(run.handoffs.len(), 1);
        assert_eq!(run.handoffs[0], ((44_100 - overlap) as u64, b));
        assert!(run.ended);
    }

    #[test]
    fn a_next_track_that_will_not_open_is_reported_once_and_the_first_ends() {
        for crossfade in [Duration::ZERO, Duration::from_millis(250)] {
            let a = wav("broken-next", 3_000, 8_192);
            let run = play(&a, Some(PathBuf::from("no-such-file.wav")), crossfade);
            let _ = std::fs::remove_file(&a);
            assert_eq!(run.heard.len(), 3_000, "{crossfade:?}");
            assert_eq!(run.errors.len(), 1, "{crossfade:?}: {:?}", run.errors);
            assert!(run.ended, "{crossfade:?}");
            assert!(run.handoffs.is_empty(), "{crossfade:?}");
        }
    }

    #[test]
    fn stopping_mid_crossfade_gives_the_next_track_back() {
        let (a, b) = (
            wav("stop-xf-a", 20_000, 8_192),
            wav("stop-xf-b", 20_000, 8_192),
        );
        let options = DecodeOptions::default();
        let mut pipeline = Pipeline::new(RATE, 2);
        pipeline.set_track(Source::open(&a, &options, RATE, 2).unwrap());
        let (mut producer, mut consumer) = ring::channel(4096 * 2);
        let mut scratch = vec![0.0f32; 1024 * 2];
        let mut played = 0;
        let mut took = false;
        for _ in 0..1_000 {
            let events = pipeline.fill(
                &mut producer,
                Some(&b),
                Duration::from_millis(250),
                &options,
            );
            if events.contains(&Event::TookNext) {
                took = true;
                break;
            }
            let n = consumer.available().min(scratch.len());
            consumer.pop(&mut scratch[..n]);
            played += (n / 2) as u64;
        }
        assert!(took, "the crossfade never started");
        let flushed = pipeline.flush(played);
        let _ = (std::fs::remove_file(&a), std::fs::remove_file(&b));
        assert_eq!(flushed.next, Some(b), "still to come");
        assert_eq!(flushed.adopted, None);
        assert_eq!(pipeline.heard(u64::MAX), None, "its handoff went with it");
    }

    #[test]
    fn stopping_just_after_a_gapless_switch_reports_the_new_track() {
        let (a, b) = (
            wav("stop-gap-a", 3_000, 8_192),
            wav("stop-gap-b", 20_000, 8_192),
        );
        let options = DecodeOptions::default();
        let mut pipeline = Pipeline::new(RATE, 2);
        pipeline.set_track(Source::open(&a, &options, RATE, 2).unwrap());
        let (mut producer, _consumer) = ring::channel(4096 * 2);
        // One fill queues all of the first track and the start of the second.
        let events = pipeline.fill(&mut producer, Some(&b), Duration::ZERO, &options);
        assert!(events.contains(&Event::TookNext));
        let flushed = pipeline.flush(0);
        let _ = (std::fs::remove_file(&a), std::fs::remove_file(&b));
        assert_eq!(flushed.next, None);
        let adopted = flushed
            .adopted
            .expect("the second track is the one playing now");
        assert_eq!(adopted.path, b);
        assert_eq!(adopted.frame, 3_000);
    }

    #[test]
    fn the_crossfade_curve_keeps_the_power_level() {
        let mut out = vec![1.0f32; 2 * 5];
        mix(&mut out, &[1.0; 2 * 5], 2, 0, 4);
        assert!(near(out[0], 1.0), "all outgoing at the start");
        assert!(near(out[4], std::f32::consts::SQRT_2), "equal parts midway");
        assert!(near(out[8], 1.0), "all incoming at the end");
        // Against silence, each curve alone: their squares sum to one.
        let mut falling = vec![1.0f32; 2 * 5];
        mix(&mut falling, &[0.0; 2 * 5], 2, 0, 4);
        let mut rising = vec![0.0f32; 2 * 5];
        mix(&mut rising, &[1.0; 2 * 5], 2, 0, 4);
        for k in 0..5 {
            let power = falling[k * 2].powi(2) + rising[k * 2].powi(2);
            assert!(near(power, 1.0), "frame {k}: {power}");
        }
    }

    #[test]
    fn an_outgoing_track_that_ran_out_counts_as_silence() {
        let mut out = vec![1.0f32; 2 * 2];
        mix(&mut out, &[1.0; 2 * 4], 2, 100, 100);
        assert_eq!(out.len(), 2 * 4, "grown to the incoming length");
        assert!(out.iter().all(|s| near(*s, 1.0)), "{out:?}");
    }

    #[test]
    fn a_short_track_fades_over_no_more_than_half_of_itself() {
        let a = wav("short", 8_820, 8_192); // 0.2 s
        let mut pipeline = Pipeline::new(RATE, 2);
        pipeline.set_track(Source::open(&a, &DecodeOptions::default(), RATE, 2).unwrap());
        let _ = std::fs::remove_file(&a);
        assert_eq!(
            pipeline.fade_window(Duration::from_secs(5)),
            None,
            "a whole 0.2 s left"
        );
        let source = pipeline.current.as_mut().unwrap();
        source.take(4_410); // half of it
        assert!(pipeline.fade_window(Duration::from_secs(5)).is_some());
    }
}
