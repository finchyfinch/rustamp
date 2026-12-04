# RustAmp

[![CI](https://github.com/finchyfinch/rustamp/actions/workflows/ci.yml/badge.svg)](https://github.com/finchyfinch/rustamp/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/finchyfinch/rustamp)](https://github.com/finchyfinch/rustamp/releases/latest)
[![MIT licence](https://img.shields.io/badge/licence-MIT-blue.svg)](LICENSE)
![Rust 1.89+](https://img.shields.io/badge/rust-1.89%2B-orange.svg)

A cross-platform music player in Rust that reproduces the classic Winamp 2
interface — the same 275×116 window, the same sprite layout, and the same
`.wsz` skins — on Windows, macOS, Linux and Android.

<p align="center">
  <img src="docs/images/rustamp.png" alt="RustAmp's main, equalizer and playlist windows in the default skin" width="330">
</p>

The layout is not an approximation. Every widget rectangle is Winamp 2.x's own,
so a skin authored against the original template lines up exactly. The
screenshot above is RustAmp's own software renderer.

**[Download the latest release](https://github.com/finchyfinch/rustamp/releases/latest)**
— a portable Windows build and an Android APK. On macOS and Linux, build it
from source with one command (below).

---

## What it does

**Playback**

- Three decoders, all pure Rust — no codec packs, no system codecs, nothing
  to install:

  | Kind | Formats | Handled by |
  | --- | --- | --- |
  | MPEG audio | `.mp3` `.mp2` `.mp1` | [Symphonia](https://github.com/pdeljanov/symphonia) |
  | AAC | `.aac` `.adts` `.m4a` `.mp4` | Symphonia |
  | ALAC (Apple Lossless) | `.m4a` `.m4b` `.caf` | Symphonia |
  | FLAC | `.flac` | Symphonia |
  | Vorbis | `.ogg` `.oga` | Symphonia |
  | PCM and ADPCM | `.wav` `.aiff` `.aif` `.aifc` `.caf` | Symphonia |
  | Matroska / WebM | `.mka` `.webm` | Symphonia |
  | Tracker modules | `.mod` `.s3m` `.xm` `.it` `.nst` `.wow` | [xmrs](https://codeberg.org/sbechet/xmrs) |
  | Tracker modules | `.ult` `.mtm` `.amf` | parsed by RustAmp, see below |
  | MIDI | `.mid` `.midi` `.rmi` | [rustysynth](https://github.com/sinshu/rustysynth), see below |

  Tracker modules are songs rather than recordings — patterns of notes plus the
  instrument samples to play them — so they are synthesised rather than
  decoded, and show no bitrate for that reason.

  **Not supported:** Opus, WavPack, Musepack, Monkey's Audio and WMA. No Rust
  decoder exists for any of them, so RustAmp does not list them in its open
  dialog or pick them up when scanning — better than showing you files that
  fail to play.
- Ten-band equalizer on Winamp's own frequencies (60 Hz … 16 kHz), ±12 dB, with
  a preamp and nine built-in presets.
- Output device selection, remembered across restarts by a stable device id, so
  unplugging and replugging an interface does not lose the setting.
- Volume, balance, seeking, shuffle, and repeat (off / all / one).

**Visualisers**

All driven by a real FFT over the audio that is actually playing, and all
coloured from the skin's own `viscolor.txt`, so they change with the skin.
Click the display to cycle modes, or pick one from **Options → Visualization**.

| Mode | Options |
| --- | --- |
| Spectrum analyser | Wide (19) or thin (38) bars; Normal, Fire or Lines colouring; peak markers on or off |
| Oscilloscope | Dot, Line or Solid trace |
| VU meter | Stereo levels with peak hold |
| Off | Shows the skin's own artwork |

*Normal* colours by height up the display, so only loud bars reach the hot end
of the ramp; *Fire* runs the whole ramp inside each bar; *Lines* gives each bar
one flat colour picked by its height.

**Library and playlists**

- Add media folders and scan them into a library. Rescans reuse cached tags for
  files whose modification time has not changed, so the second scan is fast.
- Tags read with [Lofty](https://github.com/Serial-ATA/lofty-rs).
- Playlists load and save as M3U/M3U8 and PLS, with sorting, cropping and
  selection tools.
- The current playlist and window layout are restored on the next launch.

**Interface**

- Original `.wsz` skins, including the run-length-encoded bitmaps that trip up
  most image libraries. Partial skins borrow whatever they omit from the
  built-in default.
- High DPI: the window is scaled by a whole number and sampled
  nearest-neighbour, so the skin stays sharp and stays the same physical size
  as the original did on a 96 DPI monitor.
- **Double Size** (`Ctrl`+`D`, the options menu, or the **D** on the
  clutterbar), as in Winamp: every window at twice that scale, for large
  high-resolution screens where the original size is too small to use. It
  stays pixel-perfect, windows docked to the main one grow with it and stay
  joined, and the choice is remembered.
- Main, equalizer and playlist windows, each collapsible to its title bar
  (windowshade), that snap to each other and to screen edges, and drag as a
  group when they are attached.
- Window positions, the playlist's size, volume, balance, equalizer settings
  and the chosen skin are all remembered.
- A system tray icon with transport controls, and an optional "minimise to
  tray". See below for what that needs on each platform.

---

## Getting it running

You need [Rust](https://rustup.rs). Then:

```bash
cargo run --release -p rustamp
```

Pass files or folders to load them at startup:

```bash
cargo run --release -p rustamp -- ~/Music
```

### Building a distributable

Each platform has a script that runs the tests, builds a release binary, and
stages something you can copy elsewhere.

**Windows** — a single `.exe` plus a skins folder. Audio goes through WASAPI and
drawing through GDI, both part of Windows, so there is nothing to redistribute.
Release builds are GUI-subsystem binaries with the icon compiled in, so
double-clicking does not flash up a console window; run it from a terminal and
it still attaches to that console and prints.

```bash
powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1
```

**macOS** — a `.app` bundle, universal by default (Apple silicon + Intel). Uses
CoreAudio and Cocoa. Needs the Xcode command line tools.

```bash
./scripts/build-macos.sh            # universal
./scripts/build-macos.sh --dmg      # and a disk image
```

**Linux** — a plain native binary and a tarball with an install script. No snap,
no flatpak, no `.deb`: unpack it and run it, or run `install.sh` to put it in
`~/.local/bin` with a desktop entry. Nothing needs root.

```bash
./scripts/build-linux.sh
dist/RustAmp-linux/rustamp          # run straight away
dist/RustAmp-linux/install.sh       # or install for your user
```

To compile on Linux you need ALSA's development headers, which is the one
system package involved:

| Distribution   | Command                                                        |
| -------------- | -------------------------------------------------------------- |
| Debian/Ubuntu  | `sudo apt install build-essential pkg-config libasound2-dev`    |
| Fedora         | `sudo dnf install gcc pkgconf-pkg-config alsa-lib-devel`        |
| Arch           | `sudo pacman -S base-devel alsa-lib`                            |

At runtime it uses `libasound` (on every desktop install) and talks to X11 or
Wayland through libraries the desktop already provides. File dialogs go through
the XDG desktop portal over D-Bus, so there is **no GTK or Qt dependency**.

A Flatpak manifest is in [`packaging/flatpak`](packaging/flatpak) if you would
rather have one, but the native build is the recommended way.

### Android

The same renderer and audio engine run on Android 8.0 and later, as a
portrait stack of the three windows. It plays in the background with lock-screen
and notification controls, resumes where it left off, keeps playlists in the
phone's Music folder, and works as a media app in **Android Auto**, browsable
from the car's screen.

<p align="center">
  <img src="packaging/android/screenshots/dhu-now-playing.png" alt="RustAmp playing in Android Auto" width="600">
</p>

The APK is built without Gradle, from the SDK's command-line tools. You need the
Android SDK (build-tools 35, platform 35), NDK 28 and
[cargo-ndk](https://github.com/bbqsrc/cargo-ndk):

```bash
./scripts/build-android-spike.sh        # writes packaging/android/build/rustamp-spike.apk
adb install -r packaging/android/build/rustamp-spike.apk
```

The Android port is newer than the desktop one and still carries its original
"spike" package name (`com.rustamp.spike`), kept so existing installs update in
place. Builds are signed with a local debug key. Android Auto lists sideloaded
media apps only after **Unknown sources** is turned on in its developer
settings.

---

## Using it

Click the button at the top left of the title bar (or right-click anywhere) for
the options menu: playback device, media folders, skins, visualisation, and the
equalizer and playlist windows.

### Opening files

Only one RustAmp runs at a time. Opening a file while it is running — by
double-clicking it, or from the command line — hands the file to the running
player, which comes to the front, rather than starting a second one.

```bash
rustamp song.mp3 album/            # replace the playlist and play
rustamp --enqueue more.flac        # add to the end (Winamp's /ADD works too)
```

On Windows, **Options → Add to Explorer menus** puts **Play in RustAmp** and
**Enqueue in RustAmp** on the right-click menu of every file type it plays,
adds it to **Open with**, and lists it in **Settings → Default apps**. It is
written for your user only, so it needs no administrator rights, and choosing
the option again removes it all. Windows does not let a program make itself
the default player; pick RustAmp in Default apps if you want double-clicking
to use it. Selecting several files and choosing Play builds one playlist from
all of them.

On Linux the desktop entry installed by `install.sh` offers the same **Enqueue
in RustAmp** action.

### The visualiser window

**Visualization → Visualiser window**, or `Ctrl`+`Shift`+`K` as in Winamp,
opens a resizable window of MilkDrop-style effects: each frame the last
picture is drawn back over itself zoomed, turned and warped, and a little
darker, and the music's waveform is drawn over it, so shapes stream into
trails that move with the music. Eight built-in presets — Tunnel, Spiral
Galaxy, Liquid, Kaleidoscope, Starburst, Ripples, Nebula and Drift — blend
into one another every 25 seconds or so, changing on a beat, and the bass
kicks the motion.

Double-click it, or press `F` or `Alt`+`Enter`, for full screen; `Esc` leaves
full screen and then closes it. `→` or `Space` moves to another preset, `←` or
`Backspace` goes back, and `L` holds the current one. Winamp's transport keys
work over it too. It is drawn entirely in software — the feedback runs at
about a third of the window's resolution and is smoothed up to fill it, spread
across the processor's cores — so it needs no graphics driver or library, and
remembers its size, place and preset.

### Media keys

The keyboard's play/pause, next, previous and stop keys control RustAmp even
when it is in the background, and the system's own media controls show what
is playing: the overlay that appears with the volume keys on Windows, the
media widgets of GNOME, KDE and most Linux panels (over MPRIS), and Now
Playing on macOS. RustAmp joins the system's media session rather than
grabbing the keys, so it works alongside other players — the keys go to
whichever one was playing most recently. **Options → Media keys** turns it
off.

### Keyboard

The classic Winamp row along the bottom of the keyboard:

| Key | Action | | Key | Action |
| --- | --- | --- | --- | --- |
| `Z` | Previous track | | `L` | Open files |
| `X` | Play | | `S` | Toggle shuffle |
| `C` | Pause / resume | | `R` | Toggle repeat |
| `V` | Stop | | `E` | Equalizer window |
| `B` | Next track | | `P` | Playlist window |

`Shift`+`V` fades out over three seconds and stops; `Ctrl`+`V` toggles **stop
after current**, which ends playback when this track does. Both are also on
the **Playback** menu, along with **Crossfade**: off, or 1 to 8 seconds of
overlap between one track and the next. With crossfade off, the next track
still starts on the very next sample, so live albums and DJ mixes play without
a gap.

`Space` pauses, `↑`/`↓` change volume, `←`/`→` seek by five seconds (one second
with `Shift`), `Enter` plays the selected playlist row, `Delete` removes the
selection, `Ctrl`+`D` toggles Double Size, `Alt`+`3` shows File Info, and
`Esc` closes an open menu.

### Mouse

Drag a title bar to move a window; attached windows come with it. Drag the
bottom-right corner of the playlist to resize it, in the same 25×29 pixel steps
Winamp used. Double-click a playlist row to play it; `Ctrl`-click toggles one
row and `Shift`-click extends the selection. Drag rows to reorder them: a
whole selection moves together, keeping its spacing, and holding it past the
top or bottom of the list scrolls. The scroll wheel changes volume
over the main window and scrolls the playlist over the playlist window.

The column of letters left of the display is Winamp's clutterbar: **O** opens
the options menu, **A** toggles always-on-top, **I** shows File Info, **D**
toggles Double Size, and **V** opens the visualisation menu. A and D stay lit
while their option is on.

**File Info** describes the current track — or, from the playlist's **MISC**
menu or with the playlist focused, the selected row: its tags, format, length,
bitrate, sample rate, channels and bit depth, and where it lives.

It is also the **tag editor**. For MP3, FLAC, Ogg Vorbis, M4A, WAV and AIFF
files, title, artist, album, album artist, year, track, disc, genre, composer
and comment are edit boxes. Click into one or `Tab` between them; the usual
editing keys work, including `Ctrl`+`A`/`C`/`X`/`V` and `Ctrl`+`←`/`→` to move
by word. `Enter` or **Save** writes the tags; `Esc` or **Cancel** throws the
changes away. A year or track number that is not a number is caught before
anything is written, and saving the track that is playing carries on from the
same moment. Tracker modules and MIDI files have no tags, so for those it shows
the title stored in the module itself.

The text is set in an embedded copy of **Liberation Sans** — metric-compatible
with Arial, which Winamp's own dialogs used — drawn at the screen's full
resolution, so tags show their real case and accents and stay sharp at any
size. Labels and buttons keep the skin's bitmap font.

### UltraTracker, MultiTracker and AMF

Three tracker formats have no Rust importer at all: UltraTracker's `.ult`,
MultiTracker's `.mtm`, and DSMI's `.amf`. The only library that reads them is
[libopenmpt](https://lib.openmpt.org/libopenmpt/), which is C++ and would mean
a separate toolchain and a runtime dependency.

RustAmp parses them itself instead. Rather than teaching the player three more
formats, each parser fills in a neutral song structure — samples, patterns,
orders — which is then written out as an XM and handed to the importer and
player everything else already uses. The format-specific code stays plain
parsing, and playback goes down one well-exercised path.

Two things make that conversion easy to get subtly wrong, and both are pinned
down by tests rather than assumption:

- **The reference note.** FastTracker II plays a sample at its recorded rate on
  C-4; Impulse Tracker and the reference implementations use C-5. Convert with
  the wrong one and the whole module is an octave out — which still sounds like
  music, so only a pitch measurement catches it.
  `tests/note_reference.rs` renders a ProTracker MOD and a written XM and
  requires that they agree.
- **Two effects per cell.** UltraTracker stores two effects where XM has one
  effect column plus a volume column, so the parser puts whatever fits into the
  volume column and keeps the more significant of the rest.

Checked against a folder of 85 real modules: 83 play, one is a zero-byte file
and one is a truncated 15-sample Soundtracker MOD that the underlying importer
declines. `cargo run -p rustamp-audio --example modinfo -- <folder>` reports
what a converted module came out as — note range, sample coverage, effects used
— which is how the octave error above was found.

### MIDI

A MIDI file contains instructions, not audio, so it has to be synthesised —
and a synthesiser needs a set of instrument samples in a SoundFont (`.sf2`).

RustAmp bundles **TimGM6mb** (6 MB) beside the executable, so `.mid` files play
with no setup at all. It looks, in order, at

1. the SoundFont chosen under **Options → MIDI SoundFont**,
2. the bundled `soundfont/TimGM6mb.sf2`, or a `soundfont.sf2` you drop beside
   the executable or in the settings folder,
3. the usual system locations — `/usr/share/soundfonts/default.sf2`,
   `/usr/share/sounds/sf2/FluidR3_GM.sf2` and friends.

Point the setting at a larger SoundFont for better sound;
[FluidR3_GM](https://member.keymusician.com/Member/FluidR3_GM/) (140 MB) is a
common free choice.

> **Licence note.** TimGM6mb is licensed under the **GPL v2**, not under
> RustAmp's MIT licence. It is a data file copied alongside the executable
> rather than linked into it — the "mere aggregation" the GPL allows — so the
> program's own licence is unaffected. Delete `assets/soundfont/` if you would
> rather not ship it; only MIDI playback depends on it. See
> [`assets/soundfont/README.md`](assets/soundfont/README.md).

### System tray

The tray icon gives you show/hide, play/pause, stop, previous, next and exit
without bringing the windows back. Turn it off, or make the minimise button
hide to the tray instead of the taskbar, under **Options**.

| Platform | How |
| --- | --- |
| Windows | `Shell_NotifyIcon` — part of the OS |
| macOS | `NSStatusItem` — part of the OS |
| Linux | The freedesktop StatusNotifierItem protocol over D-Bus, via [ksni](https://github.com/iovxw/ksni), which is pure Rust. **No GTK and no libappindicator to install.** |

On Linux this works out of the box on KDE and anything else implementing the
spec; on GNOME it needs an AppIndicator extension, which most distributions
ship enabled. If nothing on your session is listening — a bare window manager,
or a sandbox that blocks the bus — RustAmp detects that at startup, says so
once, and carries on without an icon. "Minimise to tray" is greyed out in that
case, so you can never end up with the player hidden and no way to get it back.

### Skins

Drop `.wsz` files into the skins folder inside the config directory below, then
pick one from **Options → Skins**. Or use **Options → Skins → Load skin file…**
to load one from anywhere. Classic Winamp 2.x skins from the era work as-is.

### Where settings live

| Platform | Location |
| --- | --- |
| Windows | `%APPDATA%\RustAmp\config\` |
| macOS   | `~/Library/Application Support/RustAmp/` |
| Linux   | `~/.config/RustAmp/` |

That folder holds `config.json` (settings and window layout), `library.json`
(the scanned library), `session.m3u8` (the playlist to restore), `playlists/`
and `skins/`. Dropping a `soundfont.sf2` in there is enough to get MIDI
working without touching the setting.

---

## How it is put together

Seven crates, so the parts that matter can be tested without a window or a
sound card:

| Crate | What it does |
| --- | --- |
| `rustamp-skin` | `.wsz` loading, a BMP decoder that copes with the run-length-encoded and truncated bitmaps real skins ship, and the sprite atlas |
| `rustamp-icon` | The application icon, drawn in code, and an ICO encoder for the Windows executable's resource |
| `rustamp-audio` | Decoding (Symphonia, tracker and MIDI backends), the ULT/MTM/AMF parsers and XM writer, sample-rate conversion, the equalizer, the visualiser taps, and the cpal output engine |
| `rustamp-library` | Folder scanning, tag reading, playlists, and the shuffle/repeat play queue |
| `rustamp-ui` | The software renderer, layout, hit testing, window snapping, the window shell, and full-resolution text in the embedded font |
| `rustamp` | Settings, menus, File Info and the tag editor, and the event loop that wires it together |
| `rustamp-android` | The Android front end: touch input, the background player, the MediaSession and Android Auto's browse tree |

Three threads carry audio: the UI thread only ever reads atomics, a worker
thread decodes and filters into a lock-free ring buffer, and cpal's callback
drains that ring. Nothing in the callback allocates or locks.

### Tests

```bash
cargo test --workspace
```

About 660 tests, run on Linux, Windows and macOS by CI. The interesting ones measure real behaviour rather than restating the
code: the equalizer is checked by pushing sine waves through it and measuring
the gain at each band's centre frequency; the resampler by confirming a tone
keeps its frequency and amplitude and that out-of-band content is rejected
rather than aliased; the ring buffer by running a producer and consumer
concurrently over 200,000 samples; the skin loader against the real `.wsz`
files in `assets/skins`.

Tracker playback is checked against MOD, ULT, MTM and AMF files the tests build
themselves, byte by byte, so the repository carries no binary fixture: it asserts the module loads,
renders audible audio, reports a sensible length, seeks, and stops at the end
instead of looping for ever.

The visualiser modes are checked by rendering them onto a canvas with a known
palette and reading the pixels back: that wide bars really are three pixels on
a four-pixel pitch, that a dot scope leaves exactly one pixel per column while
a line scope fills the gaps, that peak markers appear only when enabled.

`crates/rustamp-audio/tests/playback.rs` plays actual audio through the real
output device — loading, seeking, pausing and track-end detection — and skips
itself on a machine with no sound card.

To see the renderer's output without running the app:

```bash
cargo run -p rustamp-ui --example render_shot -- assets/skins/base-2.91.wsz out/ --rebrand
cargo run -p rustamp-ui --example vis_modes  -- assets/skins/base-2.91.wsz out/
cargo run -p rustamp --example dump_tray_icon -- out/
```

`reference/tools/render_reference.py` composites the same windows independently
in Python. The two agreeing is what pins the layout down.

---

## What is not there

Being straight about the gaps:

- **Playlist text uses the skin's bitmap font**, not a TrueType font. Winamp
  offered this as an option; here it is the only mode, so the playlist looks
  slightly more "pixel" than Winamp's default. The `Font=` line in `pledit.txt`
  is parsed but not yet used.
- **`region.txt` is ignored**, so skins that define a non-rectangular window
  shape render as rectangles. This affects a small minority of skins.
- **Classic skins only.** Winamp 3/5 "modern" skins (`.wal`) are a completely
  different format and are not supported.
- **Winamp's visualisation plugins (MilkDrop, AVS) are not loaded.** They are
  32-bit Windows DLLs, which a 64-bit program cannot load. The built-in
  visualiser window does the same kind of thing, on every platform.
- **No internet radio.** Everything is file-backed; stream URLs in a playlist
  are skipped rather than played.
- **The equalizer's AUTO button toggles but does nothing yet.** In Winamp it
  loads a saved preset per track; the per-track preset store is not written.
- **A truncated module may be refused** where a more forgiving player would
  load it with a shortened sample. One file in the 85-module test set hits
  this.
- **Tags are edited one file at a time**, and File Info shows no album art.

---

## Contributing

Bug reports and pull requests are welcome. See
[CONTRIBUTING.md](CONTRIBUTING.md) for how to build, test and lint, and
[CHANGELOG.md](CHANGELOG.md) for what changed in each release.

---

## Licensing

RustAmp's own code is [MIT](LICENSE).

The assets it ships are not, and each has its own terms:

- **Skins** — `assets/skins/base-2.91.wsz` is Nullsoft's stock Winamp 2.91
  skin, compiled in as the default so the player looks right out of the box.
  RustAmp repaints its WINAMP title lettering as RUSTAMP when it loads; the file
  itself is unchanged. The other `.wsz` files are classic third-party skins.
  None are covered by RustAmp's licence; authors and terms are in
  [`assets/skins/README.md`](assets/skins/README.md). If you redistribute
  RustAmp commercially, replace the default skin with one you have the rights
  to.
- **Font** — Liberation Sans, compiled in for File Info and the tag editor,
  under the SIL Open Font License 1.1. The build scripts put its licence beside
  the program. See [`assets/fonts/README.md`](assets/fonts/README.md).
- **SoundFont** — TimGM6mb, GPL v2, shipped beside the program rather than
  linked into it. See [`assets/soundfont/README.md`](assets/soundfont/README.md).

Winamp is a trademark of its owner. RustAmp is not affiliated with or endorsed
by them.
