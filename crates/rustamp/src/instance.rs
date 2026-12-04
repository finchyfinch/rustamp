//! One RustAmp at a time.
//!
//! Double-clicking a file in Explorer starts a new process for it. Rather
//! than a second player, that process hands its files to the one already
//! running and exits — the way Winamp behaves.
//!
//! The running copy holds an exclusive lock on `instance.lock` in the
//! settings folder for as long as it lives. The operating system drops the
//! lock when the process ends, however it ends, so a crash never leaves a
//! stale claim behind. Beside the lock it writes where to reach it — a port
//! on 127.0.0.1 — and a random token. A later copy that cannot take the lock
//! reads those, connects, sends its request with the token, and exits.
//! Connections without the token are ignored.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

const LOCK_FILE: &str = "instance.lock";
const CONTACT_FILE: &str = "instance.json";
/// How long a new copy keeps trying to reach one that is still starting up.
const CONNECT_PATIENCE: Duration = Duration::from_secs(4);
const IO_TIMEOUT: Duration = Duration::from_secs(2);
/// The longest request line accepted, so a stray connection cannot make the
/// listener buffer without end.
const MAX_REQUEST: u64 = 1 << 20;

/// What a newly started copy asks the running one to do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "paths", rename_all = "lowercase")]
pub enum Request {
    /// Replace the playlist with these and play them — Explorer's "Play".
    Play(Vec<PathBuf>),
    /// Add these to the end of the playlist — "Enqueue".
    Enqueue(Vec<PathBuf>),
    /// Started with nothing to open: just come to the front.
    Show,
}

impl Request {
    /// Read a command line. `--enqueue`, or Winamp's own `/ADD`, adds the
    /// files rather than replacing the playlist. Paths are made absolute,
    /// since the running copy may have a different working directory.
    pub fn from_args(args: impl IntoIterator<Item = std::ffi::OsString>) -> Request {
        let mut enqueue = false;
        let mut paths = Vec::new();
        for arg in args {
            match arg.to_str().map(str::to_ascii_lowercase).as_deref() {
                Some("--enqueue" | "/add") => enqueue = true,
                _ => {
                    let path = PathBuf::from(arg);
                    paths.push(std::path::absolute(&path).unwrap_or(path));
                }
            }
        }
        match (paths.is_empty(), enqueue) {
            (true, _) => Request::Show,
            (false, true) => Request::Enqueue(paths),
            (false, false) => Request::Play(paths),
        }
    }
}

/// A request on the wire, with the token that proves it came from RustAmp.
#[derive(Serialize, Deserialize)]
struct Message {
    token: String,
    request: Request,
}

/// Where the running copy can be reached.
#[derive(Serialize, Deserialize)]
struct Contact {
    port: u16,
    token: String,
    /// So the new copy can let it come to the front.
    pid: u32,
}

/// This process's claim to be the one RustAmp, and the requests other
/// copies send it.
pub struct Instance {
    /// Never read: the lock lasts exactly as long as the file stays open.
    _lock: File,
    requests: Receiver<Request>,
}

impl Instance {
    /// The next request another copy sent, if there is one.
    pub fn try_recv(&self) -> Option<Request> {
        self.requests.try_recv().ok()
    }
}

pub enum Startup {
    /// This is the one RustAmp: carry on, and serve requests.
    Primary(Instance),
    /// The running copy took the request; this one should exit.
    Forwarded,
    /// Could not tell — an unwritable settings folder, or a running copy
    /// that never answered — so run without single-instance behaviour
    /// rather than not at all.
    Alone,
}

/// Become the running RustAmp, or hand `request` to the one that already is.
pub fn claim(dir: &Path, request: &Request) -> Startup {
    if std::fs::create_dir_all(dir).is_err() {
        return Startup::Alone;
    }
    let Ok(lock) = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(LOCK_FILE))
    else {
        return Startup::Alone;
    };
    match lock.try_lock() {
        Ok(()) => serve(dir, lock).map_or(Startup::Alone, Startup::Primary),
        Err(TryLockError::WouldBlock) if forward(dir, request) => Startup::Forwarded,
        Err(_) => Startup::Alone,
    }
}

fn serve(dir: &Path, lock: File) -> Option<Instance> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    let port = listener.local_addr().ok()?.port();
    let token = new_token();
    let contact = Contact {
        port,
        token: token.clone(),
        pid: std::process::id(),
    };
    write_atomically(&dir.join(CONTACT_FILE), &serde_json::to_vec(&contact).ok()?).ok()?;
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("rustamp-instance".into())
        .spawn(move || listen(listener, token, tx))
        .ok()?;
    Some(Instance {
        _lock: lock,
        requests: rx,
    })
}

/// Answer connections for as long as the player wants requests.
fn listen(listener: TcpListener, token: String, requests: Sender<Request>) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        if let Some(request) = receive(stream, &token) {
            if requests.send(request).is_err() {
                return; // the player has gone
            }
        }
    }
}

fn receive(stream: TcpStream, token: &str) -> Option<Request> {
    stream.set_read_timeout(Some(IO_TIMEOUT)).ok()?;
    stream.set_write_timeout(Some(IO_TIMEOUT)).ok()?;
    let mut line = String::new();
    BufReader::new(stream.try_clone().ok()?.take(MAX_REQUEST))
        .read_line(&mut line)
        .ok()?;
    let message: Message = serde_json::from_str(line.trim()).ok()?;
    if message.token != token {
        return None;
    }
    let _ = (&stream).write_all(b"ok\n");
    Some(message.request)
}

/// Pass `request` to the running copy, waiting a little for one that is
/// still starting up to publish where it can be reached.
fn forward(dir: &Path, request: &Request) -> bool {
    let deadline = Instant::now() + CONNECT_PATIENCE;
    loop {
        if read_contact(dir).is_some_and(|contact| send(&contact, request)) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn read_contact(dir: &Path) -> Option<Contact> {
    serde_json::from_slice(&std::fs::read(dir.join(CONTACT_FILE)).ok()?).ok()
}

fn send(contact: &Contact, request: &Request) -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, contact.port));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, IO_TIMEOUT) else {
        return false;
    };
    allow_foreground(contact.pid);
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let message = Message {
        token: contact.token.clone(),
        request: request.clone(),
    };
    let Ok(mut text) = serde_json::to_string(&message) else {
        return false;
    };
    text.push('\n');
    if stream.write_all(text.as_bytes()).is_err() {
        return false;
    }
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).is_ok() && reply.trim() == "ok"
}

/// Let the running copy bring its window to the front. Windows only allows
/// that for the process the user just started — this one — so it has to
/// pass the permission on.
#[cfg(target_os = "windows")]
fn allow_foreground(pid: u32) {
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid);
    }
}

#[cfg(not(target_os = "windows"))]
fn allow_foreground(_pid: u32) {}

/// 128 random bits as hex. `RandomState` is keyed from the operating
/// system's random source, which is plenty to stop another program guessing
/// a token it would also need the user's own settings folder to read.
fn new_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let part = |salt: u64| {
        let mut hasher = std::hash::RandomState::new().build_hasher();
        hasher.write_u64(salt);
        hasher.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        hasher.finish()
    };
    format!(
        "{:016x}{:016x}",
        part(1),
        part(u64::from(std::process::id()))
    )
}

fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, bytes)?;
    std::fs::rename(&temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rustamp-instance-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// Wait a moment for the listener thread to pass a request on.
    fn next_request(instance: &Instance) -> Option<Request> {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if let Some(request) = instance.try_recv() {
                return Some(request);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }

    #[test]
    fn the_first_copy_serves_and_a_later_one_hands_its_files_over() {
        let dir = temp_dir("handover");
        let Startup::Primary(first) = claim(&dir, &Request::Show) else {
            panic!("the first copy should become the running one");
        };
        let files = Request::Enqueue(vec![
            PathBuf::from("/music/a.mp3"),
            PathBuf::from("/music/b.ult"),
        ]);
        assert!(matches!(claim(&dir, &files), Startup::Forwarded));
        assert_eq!(next_request(&first), Some(files));
    }

    #[test]
    fn the_claim_ends_with_the_copy_that_held_it() {
        let dir = temp_dir("release");
        let first = claim(&dir, &Request::Show);
        assert!(matches!(first, Startup::Primary(_)));
        drop(first);
        assert!(matches!(claim(&dir, &Request::Show), Startup::Primary(_)));
    }

    #[test]
    fn a_contact_file_left_by_a_crash_does_not_block_the_next_start() {
        let dir = temp_dir("stale");
        std::fs::create_dir_all(&dir).unwrap();
        // A port nothing is listening on any more.
        let dead = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = dead.local_addr().unwrap().port();
        drop(dead);
        let stale = Contact {
            port,
            token: "old".into(),
            pid: 1,
        };
        std::fs::write(dir.join(CONTACT_FILE), serde_json::to_vec(&stale).unwrap()).unwrap();
        assert!(matches!(claim(&dir, &Request::Show), Startup::Primary(_)));
    }

    #[test]
    fn a_request_without_the_token_is_ignored() {
        let dir = temp_dir("token");
        let Startup::Primary(first) = claim(&dir, &Request::Show) else {
            panic!("expected to become the running copy");
        };
        let forged = Contact {
            token: "guessed".into(),
            ..read_contact(&dir).unwrap()
        };
        assert!(!send(
            &forged,
            &Request::Play(vec![PathBuf::from("/evil.mp3")])
        ));
        assert_eq!(first.try_recv(), None);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(first.try_recv(), None, "nothing arrived late either");
    }

    #[test]
    fn command_lines_become_requests() {
        let args = |list: &[&str]| {
            list.iter()
                .map(std::ffi::OsString::from)
                .collect::<Vec<_>>()
        };
        assert_eq!(Request::from_args(args(&[])), Request::Show);
        let Request::Play(paths) = Request::from_args(args(&["a.mp3", "b.mp3"])) else {
            panic!("plain files are played");
        };
        assert_eq!(paths.len(), 2);
        assert!(
            paths.iter().all(|p| p.is_absolute()),
            "made absolute: {paths:?}"
        );
        assert!(matches!(
            Request::from_args(args(&["--enqueue", "a.mp3"])),
            Request::Enqueue(_)
        ));
        assert!(
            matches!(
                Request::from_args(args(&["/ADD", "a.mp3"])),
                Request::Enqueue(_)
            ),
            "Winamp's switch"
        );
        assert_eq!(
            Request::from_args(args(&["--enqueue"])),
            Request::Show,
            "nothing to add"
        );
    }

    #[test]
    fn requests_survive_the_trip_as_json() {
        for request in [
            Request::Play(vec![PathBuf::from("C:\\Music\\Caf\u{e9} Tacvba.mp3")]),
            Request::Enqueue(vec![]),
            Request::Show,
        ] {
            let text = serde_json::to_string(&request).unwrap();
            assert_eq!(
                serde_json::from_str::<Request>(&text).unwrap(),
                request,
                "{text}"
            );
        }
    }

    #[test]
    fn tokens_are_long_and_differ_between_copies() {
        let (a, b) = (new_token(), new_token());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }
}
