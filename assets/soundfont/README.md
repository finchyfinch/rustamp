# Bundled SoundFont

`TimGM6mb.sf2` is a 6 MB General MIDI SoundFont by Tim Brechbill, distributed
with MuseScore 1.x. RustAmp ships it so that `.mid` files play without any
setup.

**It is licensed under the GNU General Public License, version 2** — not under
RustAmp's MIT licence. It is a data file copied alongside the executable rather
than linked into it, which is the "mere aggregation" the GPL explicitly allows,
so the program's own licence is unaffected.

If you would rather not distribute GPL-licensed data, delete this directory.
RustAmp then falls back to a SoundFont chosen under **Options → MIDI
SoundFont**, or to one already installed on the system (`FluidR3_GM.sf2` and
friends, which FluidSynth and TiMidity install on most Linux distributions).
Only MIDI playback depends on it; nothing else changes.

Source: https://sourceforge.net/projects/androidframe/files/soundfonts/
