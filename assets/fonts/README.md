# Embedded font

`LiberationSans-Regular.ttf` is compiled into RustAmp and used for text that
the skin's bitmap font cannot show properly: the tag editor and File Info,
where you need to see upper and lower case and accented letters.

It is Liberation Sans 2.1.5 from
<https://github.com/liberationfonts/liberation-fonts>, metric-compatible with
Arial — the font Winamp's own dialogs used.

## Licence

Liberation Sans is licensed under the **SIL Open Font License 1.1**; the full
text is in [`LICENSE`](LICENSE). The OFL allows the font to be bundled and
embedded in software, including commercial software, provided the copyright
notice and licence travel with it — the font file carries both in its own
metadata, and this folder carries the licence text. It is *not* covered by
RustAmp's MIT licence, and the font may not be sold on its own.
