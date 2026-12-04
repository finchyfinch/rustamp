# Changelog

All notable changes to RustAmp are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/).

## [0.1.1] - 2026-12-05

### Added

- An MIT `LICENSE` file. The code was always meant to be MIT, but the file was
  missing.
- Credits and terms for every bundled skin, in `assets/skins/README.md`.
- Continuous integration: formatting, clippy with warnings denied, and the test
  suite on Linux, Windows and macOS, plus a build at the minimum supported Rust
  version.
- `render_shot --rebrand`, to draw the base skin the way the player shows it.

### Changed

- The whole workspace is formatted with rustfmt and clean under
  `cargo clippy --all-targets -- -D warnings`.

### Fixed

- The UltraTracker importer had a loop that could only ever run once; it is now
  written as what it is.
- The `render_shot` example panicked on start.

### Removed

- `reference/skins`, which held duplicate copies of the bundled skins plus two
  that nothing used.

## [0.1.0] - 2026-11-29

First tagged release.

### Added

- The title bars of the built-in skin read RUSTAMP instead of WINAMP, including
  the playlist and equalizer titles.
- A new application icon: a cream lightning bolt on an orange tile, on Windows
  and as the Android launcher icon.

[0.1.1]: https://github.com/finchyfinch/rustamp/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/finchyfinch/rustamp/releases/tag/v0.1.0
