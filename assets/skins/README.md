# Bundled skins

None of these skins are covered by RustAmp's MIT licence. They belong to their
authors and are included as they were published, unmodified.

| File | Skin | Author | Terms |
| --- | --- | --- | --- |
| `base-2.91.wsz` | Winamp 2.91 base skin | Nullsoft | Nullsoft's stock skin, shipped with Winamp itself. It has never had a published licence. |
| `Green-Dimension-V2.wsz` | Green Dimension 0.2 (2004) | Credited by a stylised handle in the skin's `README.txt` | No licence stated. |
| `TopazAmp1-2.wsz` | TopazAmp 1.2 (1999) | Kelly McLarnon | "Distribute freely, but please don't modify the images." |
| `XMMS-Turquoise.wsz` | XMMS Turquoise | Not recorded in the archive | No licence stated. |

## The base skin

`base-2.91.wsz` is compiled into the player as its default skin. When it loads,
RustAmp repaints the WINAMP lettering in its title bars as RUSTAMP, using the
skin's own letters (see `crates/rustamp-skin/src/rebrand.rs`). The file on disk
is never changed, and choosing it from **Options → Skins** shows it exactly as
Nullsoft drew it.

Winamp skins have been passed around freely for over twenty years, and many
open-source Winamp clones ship this one. That is tolerance, not permission. If
you distribute RustAmp commercially, replace it with a skin you have the rights
to: point `DEFAULT_SKIN` in `crates/rustamp/src/app.rs` and `BUILTIN_SKIN` in
`crates/rustamp-android/src/lib.rs` at your own `.wsz`.

## The other skins

These are classic third-party skins, used by `crates/rustamp-skin/tests/real_skins.rs`
because real skins are where loaders break: run-length-encoded sheets,
undersized sheets, odd file-name casing. They are also copied into release
builds so there is something to choose in **Options → Skins**.

If you are the author of one of these skins and would like it credited
differently, or removed, please open an issue.
