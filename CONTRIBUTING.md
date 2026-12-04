# Contributing to RustAmp

Thanks for taking a look. Bug reports, skins that render wrongly, and pull
requests are all welcome.

## Building and testing

You need a stable Rust toolchain, 1.89 or newer ([rustup.rs](https://rustup.rs)).
On Linux you also need ALSA's headers (`libasound2-dev` on Debian and Ubuntu).

```bash
cargo run --release -p rustamp      # run the player
cargo test --workspace              # run the tests
```

The tests need no window and no sound card: the one test that plays real audio
skips itself when there is no output device.

## Before you open a pull request

CI runs these three, and a pull request needs all of them to pass:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Some other things that help:

- **Test behaviour, not implementation.** The existing tests measure what the
  player does (a sine wave through the equalizer, pixels read back from the
  renderer) rather than restating the code. New tests should do the same.
- **Keep the layout exact.** Widget rectangles come from Winamp 2.x itself. If a
  skin renders wrongly, compare against the reference renderer in
  `reference/tools/render_reference.py` before changing a coordinate.
- **No binary test fixtures.** Tests that need a module or a skin build it in
  code, or use the skins already in `assets/skins`.
- **Say why in comments**, not what. The code already says what.

## Reporting a skin that renders wrongly

Please attach the `.wsz` (or a link to it) and a screenshot of how it should
look. Classic Winamp 2.x skins only; Winamp 3 and 5 "modern" skins (`.wal`) are
a different format and are not supported.

## Licence

By contributing, you agree that your contribution is licensed under the
project's [MIT licence](LICENSE).
