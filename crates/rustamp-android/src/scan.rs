//! A remembered walk of the whole Music folder.
//!
//! "Shuffle everything" has to walk the library before it can play anything,
//! and on Android's emulated storage that is slow - twenty-odd seconds for a
//! few thousand files on the phone this was built for. Twenty seconds of
//! silence after pressing a button in a car is not an answer, so the walk is
//! done once and kept.
//!
//! The car asks for the browse tree the moment it connects, which is the cue
//! to start walking: by the time anyone has read the screen and pressed
//! something, the list is usually already here.
//!
//! Plain filesystem code with no Android in it, so it runs and is tested on
//! the desktop.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a walk is trusted before it is done again. Long enough that a
/// drive is one walk, short enough that music copied onto the phone turns up
/// without restarting the app.
const GOOD_FOR: Duration = Duration::from_secs(300);

/// The last folder walked, and what was under it.
///
/// Only one is kept, and in practice it is the library root: folders below it
/// are small enough to walk on demand.
#[derive(Default)]
struct Cache {
    last: Option<(PathBuf, Instant, Arc<Vec<PathBuf>>)>,
}

impl Cache {
    /// Every track under `dir`, walking it unless this is the folder already
    /// walked and that walk is still fresh.
    fn tracks_under(&mut self, dir: &Path, good_for: Duration) -> Arc<Vec<PathBuf>> {
        if let Some(tracks) = self.fresh(dir, good_for) {
            log::info!(
                "{} tracks under {} (remembered)",
                tracks.len(),
                dir.display()
            );
            return tracks;
        }
        let started = Instant::now();
        let tracks = Arc::new(crate::browser::audio_paths_under(dir));
        log::info!(
            "walked {} in {:.1}s: {} tracks",
            dir.display(),
            started.elapsed().as_secs_f32(),
            tracks.len()
        );
        self.last = Some((dir.to_path_buf(), started, tracks.clone()));
        tracks
    }

    /// The kept walk, if it is of `dir` and still good.
    fn fresh(&self, dir: &Path, good_for: Duration) -> Option<Arc<Vec<PathBuf>>> {
        match &self.last {
            Some((at, when, tracks)) if at == dir && when.elapsed() < good_for => {
                Some(tracks.clone())
            }
            _ => None,
        }
    }

    /// Whether a walk of `dir` would have to do any work.
    fn stale(&self, dir: &Path, good_for: Duration) -> bool {
        self.fresh(dir, good_for).is_none()
    }
}

/// The process's one cache.
///
/// The lock is held for the length of a walk on purpose. A second caller then
/// waits for the first and gets its result, rather than the two of them
/// walking the same thousands of files side by side.
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

/// Every track under the library root, walked afresh only when what is kept
/// no longer applies.
///
/// Only the library's own walk is worth remembering - it is the slow one, and
/// the one "shuffle all music" waits on. A single folder is walked directly
/// through [`crate::browser::audio_paths_under`], so playing one album cannot
/// throw away the library's walk.
///
/// Blocks for as long as the walk takes, so call it from a thread of its own
/// - never while holding the player's lock.
pub fn library(root: &Path) -> Arc<Vec<PathBuf>> {
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get_or_insert_with(Cache::default)
        .tracks_under(root, GOOD_FOR)
}

/// The library's tracks only if they are here already.
///
/// Never waits: a walk in progress holds the lock, and the point of asking is
/// to find out whether playback can start at once or has to be staged from
/// one folder while the walk finishes.
pub fn library_if_ready(root: &Path) -> Option<Arc<Vec<PathBuf>>> {
    CACHE.try_lock().ok()?.as_ref()?.fresh(root, GOOD_FOR)
}

/// Start walking the library in the background unless the answer is already
/// here.
///
/// Called when the browse tree is asked for, so the list is ready before
/// anyone presses "shuffle all music". Returns immediately.
pub fn prefetch(root: PathBuf) {
    // `try_lock` rather than `lock`: failing to take it means a walk is
    // already under way, which is exactly when there is nothing to start.
    match CACHE.try_lock() {
        Ok(guard) => match guard.as_ref() {
            Some(cache) if !cache.stale(&root, GOOD_FOR) => return,
            _ => {}
        },
        Err(_) => return,
    }
    let spawned = std::thread::Builder::new()
        .name("rustamp-scan".into())
        .spawn(move || {
            library(&root);
        });
    if let Err(e) = spawned {
        log::warn!("could not start the library walk: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small library, built fresh per test so the tests can run in
    /// parallel.
    fn fixture(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("rustamp-scan-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("album")).unwrap();
        std::fs::write(root.join("one.mp3"), b"x").unwrap();
        std::fs::write(root.join("album").join("two.mp3"), b"x").unwrap();
        root
    }

    #[test]
    fn a_second_ask_for_the_same_folder_is_answered_from_the_first_walk() {
        let root = fixture("remembered");
        let mut cache = Cache::default();
        let first = cache.tracks_under(&root, GOOD_FOR);
        assert_eq!(first.len(), 2);

        // Deleted behind the cache's back: a second walk would find one
        // track, so two means the kept list was handed back.
        std::fs::remove_file(root.join("one.mp3")).unwrap();
        let again = cache.tracks_under(&root, GOOD_FOR);
        assert_eq!(again.len(), 2);
        assert!(
            Arc::ptr_eq(&first, &again),
            "the same list, not a copy of it"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_walk_that_has_gone_stale_is_done_again() {
        let root = fixture("stale");
        let mut cache = Cache::default();
        assert_eq!(cache.tracks_under(&root, Duration::ZERO).len(), 2);
        assert!(cache.stale(&root, Duration::ZERO));

        std::fs::remove_file(root.join("one.mp3")).unwrap();
        assert_eq!(
            cache.tracks_under(&root, Duration::ZERO).len(),
            1,
            "music added or removed should turn up once the walk expires"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn asking_for_a_different_folder_walks_it() {
        let root = fixture("different");
        let mut cache = Cache::default();
        assert_eq!(cache.tracks_under(&root, GOOD_FOR).len(), 2);
        assert_eq!(cache.tracks_under(&root.join("album"), GOOD_FOR).len(), 1);
        // Only one walk is kept, so the root is walked afresh rather than
        // answered from the subfolder's.
        assert!(cache.stale(&root, GOOD_FOR));
        assert_eq!(cache.tracks_under(&root, GOOD_FOR).len(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_prefetch_leaves_the_list_ready() {
        let root = fixture("prefetch");
        prefetch(root.clone());
        // The walk is on its own thread, so wait for it the way the player
        // does: by asking, which blocks until it is done.
        assert_eq!(library(&root).len(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }
}
