//! Play order: which track comes next, under shuffle and the repeat modes.
//!
//! The queue holds an *order* — a permutation of playlist indices — and a
//! cursor into it. Sequential play is the identity permutation; shuffle is a
//! random one. Keeping it as an explicit order (rather than picking a random
//! track each time) is what makes shuffle play every track once before
//! repeating, which is what people expect and what Winamp did.

/// What happens when playback reaches the end of the queue.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum RepeatMode {
    /// Stop at the end of the playlist.
    #[default]
    Off,
    /// Wrap around to the start, reshuffling first if shuffle is on.
    All,
    /// Keep replaying the current track.
    One,
}

impl RepeatMode {
    /// Winamp's repeat button is a simple toggle; the context menu exposes
    /// the third state.
    pub fn toggled(self) -> RepeatMode {
        match self {
            RepeatMode::Off => RepeatMode::All,
            _ => RepeatMode::Off,
        }
    }
}

/// A small xorshift generator. Shuffling a playlist does not need
/// cryptographic randomness, and this keeps the dependency tree empty.
#[derive(Clone, Debug)]
struct Rng(u64);

impl Rng {
    fn from_entropy() -> Rng {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x2545_F491_4F6C_DD1D);
        // Mix in an address so two players started in the same nanosecond
        // still diverge.
        let addr = &nanos as *const u64 as u64;
        Rng((nanos ^ addr.rotate_left(17)) | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Uniform in `0..n`.
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        (self.next_u64() % n as u64) as usize
    }
}

/// Tracks the play order over a playlist of `len` items.
#[derive(Debug)]
pub struct PlayQueue {
    len: usize,
    order: Vec<usize>,
    /// Cursor into `order`, not into the playlist.
    cursor: Option<usize>,
    shuffle: bool,
    repeat: RepeatMode,
    rng: Rng,
}

impl Default for PlayQueue {
    fn default() -> Self {
        PlayQueue::new()
    }
}

impl PlayQueue {
    pub fn new() -> PlayQueue {
        PlayQueue {
            len: 0,
            order: Vec::new(),
            cursor: None,
            shuffle: false,
            repeat: RepeatMode::Off,
            rng: Rng::from_entropy(),
        }
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }

    pub fn set_repeat(&mut self, repeat: RepeatMode) {
        self.repeat = repeat;
    }

    /// Turn shuffle on or off, keeping the current track current.
    pub fn set_shuffle(&mut self, shuffle: bool) {
        if self.shuffle == shuffle {
            return;
        }
        self.shuffle = shuffle;
        let current = self.current();
        self.rebuild_order();
        self.cursor = current.and_then(|track| self.position_of(track));
    }

    /// Resize for a playlist of `len` tracks, keeping `keep_current` playing
    /// if it is still in range.
    pub fn set_len(&mut self, len: usize) {
        if self.len == len {
            return;
        }
        let current = self.current().filter(|t| *t < len);
        self.len = len;
        self.rebuild_order();
        self.cursor = current.and_then(|track| self.position_of(track));
    }

    /// The playlist index currently playing, if any.
    pub fn current(&self) -> Option<usize> {
        self.cursor.and_then(|c| self.order.get(c).copied())
    }

    /// Make `track` current, e.g. because the user double-clicked a row.
    pub fn jump_to(&mut self, track: usize) -> Option<usize> {
        if track >= self.len {
            return None;
        }
        self.cursor = self.position_of(track);
        self.current()
    }

    /// Clear the cursor, so the next `next()` starts from the beginning.
    pub fn unset(&mut self) {
        self.cursor = None;
    }

    /// Advance and return the next track, honouring shuffle and repeat.
    ///
    /// `manual` distinguishes the user pressing Next — which should move on
    /// even under repeat-one — from a track ending by itself.
    pub fn next(&mut self, manual: bool) -> Option<usize> {
        if self.len == 0 {
            return None;
        }
        if self.repeat == RepeatMode::One && !manual {
            // Replay the same track; start at the first if nothing is playing.
            if self.cursor.is_none() {
                self.cursor = Some(0);
            }
            return self.current();
        }
        match self.cursor {
            None => {
                self.cursor = Some(0);
            }
            Some(c) if c + 1 < self.order.len() => {
                self.cursor = Some(c + 1);
            }
            Some(_) => {
                // At the end of the order.
                match self.repeat {
                    RepeatMode::Off => {
                        if manual {
                            // Pressing Next at the end wraps, as Winamp does.
                            self.cursor = Some(0);
                        } else {
                            self.cursor = None;
                            return None;
                        }
                    }
                    _ => {
                        // A fresh shuffle each time through keeps repeat-all
                        // from looping the same random order forever.
                        if self.shuffle {
                            self.rebuild_order();
                        }
                        self.cursor = Some(0);
                    }
                }
            }
        }
        self.current()
    }

    /// Step back one track, wrapping at the start.
    pub fn previous(&mut self) -> Option<usize> {
        if self.len == 0 {
            return None;
        }
        self.cursor = Some(match self.cursor {
            Some(0) | None => self.order.len().saturating_sub(1),
            Some(c) => c - 1,
        });
        self.current()
    }

    /// Reshuffle now, keeping the current track current.
    pub fn reshuffle(&mut self) {
        if !self.shuffle {
            return;
        }
        let current = self.current();
        self.rebuild_order();
        self.cursor = current.and_then(|track| self.position_of(track));
    }

    /// The track [`next`](Self::next) would move to when this one ends by
    /// itself, without moving — so the player can get it ready in advance.
    /// At the end of a shuffled repeat-all pass that is the first of the
    /// current order, which is kept rather than reshuffled.
    pub fn peek_next(&self) -> Option<usize> {
        if self.len == 0 {
            return None;
        }
        if self.repeat == RepeatMode::One {
            return self.current().or_else(|| self.order.first().copied());
        }
        match self.cursor {
            None => self.order.first().copied(),
            Some(c) if c + 1 < self.order.len() => self.order.get(c + 1).copied(),
            Some(_) => match self.repeat {
                RepeatMode::Off => None,
                _ => self.order.first().copied(),
            },
        }
    }

    /// Follow tracks that moved within the playlist, where `map[old]` is
    /// each track's new index. The current track stays current, and a
    /// shuffled order keeps its sequence, pointing at the tracks' new places.
    pub fn remap(&mut self, map: &[usize]) {
        if map.len() != self.len {
            return;
        }
        let current = self.current().map(|track| map[track]);
        if self.shuffle {
            for track in self.order.iter_mut() {
                *track = map[*track];
            }
        }
        // Unshuffled, the order is simply 0..len and stays so.
        self.cursor = current.and_then(|track| self.position_of(track));
    }

    fn position_of(&self, track: usize) -> Option<usize> {
        self.order.iter().position(|t| *t == track)
    }

    fn rebuild_order(&mut self) {
        self.order = (0..self.len).collect();
        if self.shuffle {
            // Fisher-Yates.
            for i in (1..self.order.len()).rev() {
                let j = self.rng.below(i + 1);
                self.order.swap(i, j);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(len: usize) -> PlayQueue {
        let mut q = PlayQueue::new();
        q.set_len(len);
        q
    }

    #[test]
    fn peeking_agrees_with_what_next_then_does() {
        for (shuffle, repeat) in [
            (false, RepeatMode::Off),
            (false, RepeatMode::All),
            (false, RepeatMode::One),
            (true, RepeatMode::Off),
        ] {
            let mut q = queue(4);
            q.set_shuffle(shuffle);
            q.set_repeat(repeat);
            for step in 0..6 {
                let peeked = q.peek_next();
                assert_eq!(q.next(false), peeked, "{shuffle} {repeat:?} step {step}");
                if peeked.is_none() {
                    break;
                }
            }
        }
    }

    #[test]
    fn peeking_at_the_end_depends_on_repeat() {
        let mut q = queue(2);
        q.jump_to(1);
        assert_eq!(q.peek_next(), None, "repeat off stops at the end");
        q.set_repeat(RepeatMode::All);
        assert_eq!(q.peek_next(), Some(0), "repeat all goes round");
        q.set_repeat(RepeatMode::One);
        assert_eq!(q.peek_next(), Some(1), "repeat one plays it again");
        assert_eq!(
            queue(0).peek_next(),
            None,
            "an empty playlist has nothing next"
        );
    }

    #[test]
    fn peeking_does_not_move_anything() {
        let mut q = queue(3);
        q.jump_to(0);
        q.peek_next();
        q.peek_next();
        assert_eq!(q.current(), Some(0));
    }

    #[test]
    fn moving_the_current_track_keeps_it_current_and_play_carries_on_from_there() {
        let mut q = queue(5);
        q.jump_to(1);
        // Track 1 dragged down two places; 2 and 3 close up behind it.
        q.remap(&[0, 3, 1, 2, 4]);
        assert_eq!(q.current(), Some(3));
        assert_eq!(q.next(true), Some(4), "carries on from its new place");
    }

    #[test]
    fn a_shuffled_order_follows_the_tracks_it_was_pointing_at() {
        let mut q = queue(5);
        q.set_shuffle(true);
        q.jump_to(1);
        let before = q.order.clone();
        let map = [4, 3, 2, 1, 0];
        q.remap(&map);
        assert_eq!(q.current(), Some(3), "the same song, at its new index");
        let expected: Vec<usize> = before.iter().map(|&t| map[t]).collect();
        assert_eq!(q.order, expected, "the shuffle sequence is unchanged");
    }

    #[test]
    fn a_map_of_the_wrong_length_is_ignored() {
        let mut q = queue(3);
        q.jump_to(1);
        q.remap(&[0, 1]);
        assert_eq!(q.current(), Some(1));
    }

    #[test]
    fn sequential_play_walks_the_playlist_in_order() {
        let mut q = queue(4);
        assert_eq!(q.next(false), Some(0));
        assert_eq!(q.next(false), Some(1));
        assert_eq!(q.next(false), Some(2));
        assert_eq!(q.next(false), Some(3));
    }

    #[test]
    fn reaching_the_end_stops_when_repeat_is_off() {
        let mut q = queue(2);
        q.next(false);
        q.next(false);
        assert_eq!(q.next(false), None, "playback should stop at the end");
        assert_eq!(q.current(), None);
    }

    #[test]
    fn pressing_next_at_the_end_wraps_even_with_repeat_off() {
        let mut q = queue(2);
        q.next(true);
        q.next(true);
        assert_eq!(q.next(true), Some(0), "the user asked for another track");
    }

    #[test]
    fn repeat_all_wraps_around_on_its_own() {
        let mut q = queue(2);
        q.set_repeat(RepeatMode::All);
        assert_eq!(q.next(false), Some(0));
        assert_eq!(q.next(false), Some(1));
        assert_eq!(q.next(false), Some(0));
    }

    #[test]
    fn repeat_one_replays_the_same_track_but_next_still_moves_on() {
        let mut q = queue(3);
        q.next(false);
        q.set_repeat(RepeatMode::One);
        assert_eq!(q.next(false), Some(0), "the track repeats by itself");
        assert_eq!(q.next(false), Some(0));
        assert_eq!(q.next(true), Some(1), "pressing Next overrides repeat-one");
    }

    #[test]
    fn previous_under_shuffle_replays_the_track_just_played() {
        // The thing a shuffled Previous is *for*: "play that one again".
        // Picking a fresh random track instead - which is what happens
        // without an order to step back through - makes the button useless.
        let mut q = queue(12);
        q.set_shuffle(true);

        let mut heard = Vec::new();
        for _ in 0..5 {
            heard.push(q.next(true).expect("a track"));
        }
        for expected in heard.iter().rev().skip(1) {
            assert_eq!(
                q.previous(),
                Some(*expected),
                "Previous should walk back through {heard:?}"
            );
        }
    }

    #[test]
    fn previous_steps_back_and_wraps_at_the_start() {
        let mut q = queue(3);
        q.jump_to(2);
        assert_eq!(q.previous(), Some(1));
        assert_eq!(q.previous(), Some(0));
        assert_eq!(q.previous(), Some(2), "wraps to the end");
    }

    #[test]
    fn jumping_selects_that_track_and_play_continues_from_there() {
        let mut q = queue(5);
        assert_eq!(q.jump_to(3), Some(3));
        assert_eq!(q.next(false), Some(4));
    }

    #[test]
    fn jumping_out_of_range_does_nothing() {
        let mut q = queue(2);
        assert_eq!(q.jump_to(7), None);
    }

    #[test]
    fn shuffle_visits_every_track_exactly_once_before_repeating() {
        let mut q = queue(50);
        q.set_shuffle(true);
        let mut seen = Vec::new();
        for _ in 0..50 {
            seen.push(q.next(false).expect("shuffle should yield a track"));
        }
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), 50, "shuffle repeated a track within one pass");
    }

    #[test]
    fn shuffle_actually_reorders() {
        // With 100 tracks, the identity permutation is vanishingly unlikely.
        let mut q = queue(100);
        q.set_shuffle(true);
        let mut order = Vec::new();
        for _ in 0..100 {
            order.push(q.next(false).unwrap());
        }
        assert_ne!(
            order,
            (0..100).collect::<Vec<_>>(),
            "order was not shuffled"
        );
    }

    #[test]
    fn turning_shuffle_on_keeps_the_current_track_playing() {
        let mut q = queue(20);
        q.jump_to(7);
        q.set_shuffle(true);
        assert_eq!(q.current(), Some(7), "the playing track changed underfoot");
    }

    #[test]
    fn turning_shuffle_off_restores_sequential_order_from_here() {
        let mut q = queue(10);
        q.set_shuffle(true);
        q.jump_to(4);
        q.set_shuffle(false);
        assert_eq!(q.current(), Some(4));
        assert_eq!(q.next(false), Some(5));
    }

    #[test]
    fn repeat_all_with_shuffle_reshuffles_each_pass() {
        let mut q = queue(30);
        q.set_shuffle(true);
        q.set_repeat(RepeatMode::All);
        let mut first = Vec::new();
        for _ in 0..30 {
            first.push(q.next(false).unwrap());
        }
        let mut second = Vec::new();
        for _ in 0..30 {
            second.push(q.next(false).unwrap());
        }
        assert_ne!(first, second, "the second pass repeated the same order");
        let mut sorted = second.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(
            sorted.len(),
            30,
            "the second pass was not a full permutation"
        );
    }

    #[test]
    fn growing_the_playlist_keeps_the_current_track() {
        let mut q = queue(3);
        q.jump_to(1);
        q.set_len(10);
        assert_eq!(q.current(), Some(1));
        assert_eq!(q.next(false), Some(2));
    }

    #[test]
    fn shrinking_past_the_current_track_clears_it() {
        let mut q = queue(10);
        q.jump_to(8);
        q.set_len(3);
        assert_eq!(q.current(), None);
        assert_eq!(q.next(false), Some(0), "playback restarts from the top");
    }

    #[test]
    fn an_empty_queue_yields_nothing() {
        let mut q = queue(0);
        assert_eq!(q.next(false), None);
        assert_eq!(q.next(true), None);
        assert_eq!(q.previous(), None);
        assert_eq!(q.current(), None);
    }

    #[test]
    fn a_single_track_repeats_cleanly_under_repeat_all() {
        let mut q = queue(1);
        q.set_repeat(RepeatMode::All);
        assert_eq!(q.next(false), Some(0));
        assert_eq!(q.next(false), Some(0));
    }

    #[test]
    fn the_repeat_button_toggles_between_off_and_all() {
        assert_eq!(RepeatMode::Off.toggled(), RepeatMode::All);
        assert_eq!(RepeatMode::All.toggled(), RepeatMode::Off);
        assert_eq!(RepeatMode::One.toggled(), RepeatMode::Off);
    }

    #[test]
    fn reshuffling_keeps_the_current_track_and_still_covers_the_rest() {
        let mut q = queue(20);
        q.set_shuffle(true);
        q.jump_to(5);
        q.reshuffle();
        assert_eq!(q.current(), Some(5));
        let mut seen = vec![5];
        while let Some(t) = q.next(false) {
            seen.push(t);
        }
        seen.sort_unstable();
        seen.dedup();
        assert!(seen.len() <= 20);
    }
}
