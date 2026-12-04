//! Drawing the three windows.
//!
//! Each function is a pure render of a view model onto a canvas, in the same
//! order Winamp composites its own windows: background sheet first, then the
//! title bar, then every control on top.

use rustamp_skin::{sprites as spr, Sheet, Skin, Sprite};

use crate::canvas::{Canvas, Rect};
use crate::layout::{self, PlaylistLayout};
use crate::view::{
    EqView, MainView, PlaylistView, ScopeStyle, SpectrumPalette, Transport, VisFrame, VisKind,
    Widget,
};

/// Pick between the normal and pressed sprite for a control.
fn press(view_pressed: Option<Widget>, widget: Widget, up: Sprite, down: Sprite) -> Sprite {
    if view_pressed == Some(widget) {
        down
    } else {
        up
    }
}

/// The clutterbar, with a letter lit while it is held down or while the
/// option it stands for is on.
fn clutter_bar(canvas: &mut Canvas, skin: &Skin, view: &MainView) {
    use layout::main as L;
    canvas.blit(skin, spr::CLUTTER_BAR, L::CLUTTER_BAR.x, L::CLUTTER_BAR.y);
    let held = |widget| view.pressed == Some(widget);
    for (lit, sprite, rect) in [
        (
            held(Widget::ClutterOptions),
            spr::CLUTTER_O_DOWN,
            L::CLUTTER_O,
        ),
        (
            held(Widget::ClutterAlwaysOnTop) || view.always_on_top,
            spr::CLUTTER_A_DOWN,
            L::CLUTTER_A,
        ),
        (held(Widget::ClutterInfo), spr::CLUTTER_I_DOWN, L::CLUTTER_I),
        (
            held(Widget::ClutterDoubleSize) || view.double_size,
            spr::CLUTTER_D_DOWN,
            L::CLUTTER_D,
        ),
        (held(Widget::ClutterVis), spr::CLUTTER_V_DOWN, L::CLUTTER_V),
    ] {
        if lit {
            canvas.blit(skin, sprite, rect.x, rect.y);
        }
    }
}

fn frame_index(fraction: f32, frames: u32) -> u32 {
    let last = frames.saturating_sub(1);
    (fraction.clamp(0.0, 1.0) * last as f32).round() as u32
}

/// Draw the main window at its full 275x116 size.
pub fn main_window(canvas: &mut Canvas, skin: &Skin, view: &MainView) {
    use layout::main as L;

    canvas.blit(skin, spr::MAIN_BG, 0, 0);
    canvas.blit(
        skin,
        if view.active {
            spr::TITLE_BAR_ACTIVE
        } else {
            spr::TITLE_BAR
        },
        0,
        0,
    );
    title_buttons(canvas, skin, view);
    clutter_bar(canvas, skin, view);

    // Playback state indicator.
    let indicator = match view.transport {
        Transport::Playing => spr::IND_PLAYING,
        Transport::Paused => spr::IND_PAUSED,
        Transport::Stopped => spr::IND_STOPPED,
    };
    canvas.blit(skin, indicator, L::PLAY_INDICATOR.x, L::PLAY_INDICATOR.y);

    // The time readout is blank when stopped, as in the original.
    if view.transport != Transport::Stopped {
        time_readout(canvas, skin, view);
    }

    // Scrolling title.
    let capacity = Canvas::text_capacity(L::MARQUEE.w);
    canvas.text_clipped(skin, &view.marquee_text(capacity), L::MARQUEE);

    if view.transport != Transport::Stopped {
        // Right-aligned so a lossless file's four-digit bitrate shows in full.
        if let Some(kbps) = view.kbps {
            canvas.text_right_aligned(skin, &kbps.to_string(), L::KBPS.right(), L::KBPS.y);
        }
        if let Some(khz) = view.khz {
            canvas.text_right_aligned(skin, &khz.to_string(), L::KHZ.right(), L::KHZ.y);
        }
    }
    canvas.blit(
        skin,
        if view.stereo { spr::MONO } else { spr::MONO_ON },
        L::MONO.x,
        L::MONO.y,
    );
    canvas.blit(
        skin,
        if view.stereo {
            spr::STEREO_ON
        } else {
            spr::STEREO
        },
        L::STEREO.x,
        L::STEREO.y,
    );

    // Volume: a 28-frame well plus a thumb.
    let vol_frame = frame_index(view.volume, spr::VOLUME_FRAMES);
    canvas.blit(skin, spr::volume_well(vol_frame), L::VOLUME.x, L::VOLUME.y);
    let vol_x =
        L::VOLUME.x + (view.volume.clamp(0.0, 1.0) * L::VOLUME_TRAVEL as f32).round() as i32;
    canvas.blit(
        skin,
        press(
            view.pressed,
            Widget::Volume,
            spr::VOLUME_THUMB,
            spr::VOLUME_THUMB_DOWN,
        ),
        vol_x,
        L::VOLUME_THUMB_Y,
    );

    // Balance: the well animates by distance from centre.
    let bal_fraction = (view.balance.abs() as f32 / 100.0).clamp(0.0, 1.0);
    let bal_frame = frame_index(bal_fraction, spr::VOLUME_FRAMES);
    canvas.blit(
        skin,
        spr::balance_well(bal_frame),
        L::BALANCE.x,
        L::BALANCE.y,
    );
    let bal_norm = (view.balance.clamp(-100, 100) + 100) as f32 / 200.0;
    let bal_x = L::BALANCE.x + (bal_norm * L::BALANCE_TRAVEL as f32).round() as i32;
    canvas.blit(
        skin,
        press(
            view.pressed,
            Widget::Balance,
            spr::BALANCE_THUMB,
            spr::BALANCE_THUMB_DOWN,
        ),
        bal_x,
        L::BALANCE_THUMB_Y,
    );

    canvas.blit(
        skin,
        if view.eq_open {
            press(
                view.pressed,
                Widget::EqButton,
                spr::BTN_EQ_ON,
                spr::BTN_EQ_ON_DOWN,
            )
        } else {
            press(
                view.pressed,
                Widget::EqButton,
                spr::BTN_EQ,
                spr::BTN_EQ_DOWN,
            )
        },
        L::BTN_EQ.x,
        L::BTN_EQ.y,
    );
    canvas.blit(
        skin,
        if view.playlist_open {
            press(
                view.pressed,
                Widget::PlaylistButton,
                spr::BTN_PL_ON,
                spr::BTN_PL_ON_DOWN,
            )
        } else {
            press(
                view.pressed,
                Widget::PlaylistButton,
                spr::BTN_PL,
                spr::BTN_PL_DOWN,
            )
        },
        L::BTN_PL.x,
        L::BTN_PL.y,
    );

    // Position bar. The thumb is hidden while stopped, as in the original.
    canvas.blit(skin, spr::POS_BG, L::POSITION.x, L::POSITION.y);
    if view.transport != Transport::Stopped && view.duration.is_some() {
        let x = L::POSITION.x + (view.progress() * L::POSITION_TRAVEL as f32).round() as i32;
        canvas.blit(
            skin,
            press(
                view.pressed,
                Widget::Position,
                spr::POS_THUMB,
                spr::POS_THUMB_DOWN,
            ),
            x,
            L::POSITION.y,
        );
    }

    for (widget, up, down, rect) in [
        (
            Widget::Previous,
            spr::BTN_PREV,
            spr::BTN_PREV_DOWN,
            L::BTN_PREV,
        ),
        (Widget::Play, spr::BTN_PLAY, spr::BTN_PLAY_DOWN, L::BTN_PLAY),
        (
            Widget::Pause,
            spr::BTN_PAUSE,
            spr::BTN_PAUSE_DOWN,
            L::BTN_PAUSE,
        ),
        (Widget::Stop, spr::BTN_STOP, spr::BTN_STOP_DOWN, L::BTN_STOP),
        (Widget::Next, spr::BTN_NEXT, spr::BTN_NEXT_DOWN, L::BTN_NEXT),
        (
            Widget::Eject,
            spr::BTN_EJECT,
            spr::BTN_EJECT_DOWN,
            L::BTN_EJECT,
        ),
    ] {
        canvas.blit(skin, press(view.pressed, widget, up, down), rect.x, rect.y);
    }

    canvas.blit(
        skin,
        match (view.shuffle, view.pressed == Some(Widget::Shuffle)) {
            (true, false) => spr::BTN_SHUFFLE_ON,
            (true, true) => spr::BTN_SHUFFLE_ON,
            (false, _) => spr::BTN_SHUFFLE,
        },
        L::BTN_SHUFFLE.x,
        L::BTN_SHUFFLE.y,
    );
    canvas.blit(
        skin,
        if view.repeat {
            spr::BTN_REPEAT_ON
        } else {
            spr::BTN_REPEAT
        },
        L::BTN_REPEAT.x,
        L::BTN_REPEAT.y,
    );

    visualizer(canvas, skin, &view.vis, layout::main::VISUALIZER);
}

fn title_buttons(canvas: &mut Canvas, skin: &Skin, view: &MainView) {
    use layout::main as L;
    let pressed = view.pressed;

    if !view.window_buttons {
        // Painted out, not merely skipped: the bar artwork draws these two as
        // well, so leaving the blits off would still show them. One strip
        // covers both buttons and the column between them.
        canvas.blit(
            skin,
            if view.active {
                spr::TITLE_BAR_GRIP_ACTIVE
            } else {
                spr::TITLE_BAR_GRIP
            },
            L::BTN_MINIMIZE.x,
            L::BTN_MINIMIZE.y,
        );
    }

    for (widget, up, down, rect) in [
        (
            Widget::Options,
            spr::BTN_OPTIONS,
            spr::BTN_OPTIONS_DOWN,
            L::BTN_OPTIONS,
        ),
        (
            Widget::Minimize,
            spr::BTN_MINIMIZE,
            spr::BTN_MINIMIZE_DOWN,
            L::BTN_MINIMIZE,
        ),
        (
            Widget::Shade,
            spr::BTN_SHADE,
            spr::BTN_SHADE_DOWN,
            L::BTN_SHADE,
        ),
        (
            Widget::Close,
            spr::BTN_CLOSE,
            spr::BTN_CLOSE_DOWN,
            L::BTN_CLOSE,
        ),
    ] {
        if !view.window_buttons && matches!(widget, Widget::Minimize | Widget::Shade) {
            continue;
        }
        canvas.blit(skin, press(pressed, widget, up, down), rect.x, rect.y);
    }
}

fn time_readout(canvas: &mut Canvas, skin: &Skin, view: &MainView) {
    use layout::main as L;
    let (minus, digits) = view.time_digits();
    // NUMS_EX gives a proper minus glyph; without it we fall back to the
    // one-pixel dash the original NUMBERS sheet provides.
    let ex = skin.has_sheet(Sheet::NumsEx);
    if ex {
        canvas.blit(
            skin,
            if minus {
                spr::MINUS_SIGN_EX
            } else {
                spr::NO_MINUS_SIGN_EX
            },
            L::TIME_DIGIT_X[0] - 12,
            L::TIME_DIGIT_Y,
        );
    } else if minus {
        canvas.blit(skin, spr::MINUS_SIGN, L::TIME_MINUS.x, L::TIME_MINUS.y);
    }
    for (i, d) in digits.iter().enumerate() {
        let sprite = if ex {
            spr::digit_ex(*d)
        } else {
            spr::digit(*d)
        };
        canvas.blit(skin, sprite, L::TIME_DIGIT_X[i], L::TIME_DIGIT_Y);
    }
}

/// Draw the main window collapsed to its title bar.
pub fn main_window_shade(canvas: &mut Canvas, skin: &Skin, view: &MainView) {
    use layout::main as L;
    canvas.blit(
        skin,
        if view.active {
            spr::MAIN_SHADE_BG_ACTIVE
        } else {
            spr::MAIN_SHADE_BG
        },
        0,
        0,
    );
    canvas.blit(skin, spr::BTN_OPTIONS, L::BTN_OPTIONS.x, L::BTN_OPTIONS.y);
    canvas.blit(
        skin,
        spr::BTN_MINIMIZE,
        L::BTN_MINIMIZE.x,
        L::BTN_MINIMIZE.y,
    );
    canvas.blit(skin, spr::BTN_UNSHADE, L::BTN_SHADE.x, L::BTN_SHADE.y);
    canvas.blit(skin, spr::BTN_CLOSE, L::BTN_CLOSE.x, L::BTN_CLOSE.y);

    // A compact "m:ss" readout in the bitmap font.
    if view.transport != Transport::Stopped {
        let (minus, d) = view.time_digits();
        let text = format!(
            "{}{}{}:{}{}",
            if minus { "-" } else { " " },
            d[0],
            d[1],
            d[2],
            d[3]
        );
        canvas.text_clipped(skin, &text, L::SHADE_TIME);
    }

    canvas.blit(
        skin,
        spr::SHADE_POS_BG,
        L::SHADE_POSITION.x,
        L::SHADE_POSITION.y,
    );
    if view.transport != Transport::Stopped && view.duration.is_some() {
        let travel = L::SHADE_POSITION.w as i32 - 3;
        let x = L::SHADE_POSITION.x + (view.progress() * travel as f32).round() as i32;
        canvas.blit(skin, spr::SHADE_POS_THUMB, x, L::SHADE_POSITION.y);
    }
}

/// The visualiser, drawn into `area`.
///
/// Every mode shares the skin's `viscolor.txt` palette, so a skin's own colour
/// scheme carries through whichever one is showing.
pub fn visualizer(canvas: &mut Canvas, skin: &Skin, vis: &VisFrame, area: Rect) {
    if vis.kind == VisKind::Off || area.w == 0 || area.h == 0 {
        // Leave the skin's own artwork showing.
        return;
    }
    let colors = &skin.vis;
    canvas.fill_rect(area, colors.get(0).argb());

    match vis.kind {
        VisKind::Spectrum => spectrum(canvas, skin, vis, area),
        VisKind::Oscilloscope => oscilloscope(canvas, skin, vis, area),
        VisKind::VuMeter => level_meters(canvas, skin, vis, area),
        VisKind::Off => {}
    }
}

fn spectrum(canvas: &mut Canvas, skin: &Skin, vis: &VisFrame, area: Rect) {
    if vis.bars.is_empty() {
        return;
    }
    let colors = &skin.vis;
    let pitch = vis.style.bars.pitch();
    let bar_w = vis.style.bars.width();
    let rows = area.h.max(1);

    for (i, height) in vis.bars.iter().enumerate() {
        let x = area.x + (i as u32 * pitch) as i32;
        if x >= area.right() {
            break;
        }
        let pixels = (height.clamp(0.0, 1.0) * rows as f32).round() as u32;
        for row in 0..pixels {
            // `row` counts up from the bottom of the display.
            let y = area.bottom() - 1 - row as i32;
            let colour = match vis.style.palette {
                // Colour by height up the whole display: only tall bars reach
                // the hot end of the ramp.
                SpectrumPalette::Normal => colors.spectrum(spectrum_index(row, rows)),
                // Colour by height up this bar, so every bar runs the full
                // ramp regardless of how tall it is.
                SpectrumPalette::Fire => colors.spectrum(spectrum_index(row, pixels.max(1))),
                // One flat colour for the whole bar, picked by its height.
                SpectrumPalette::Lines => {
                    colors.spectrum(spectrum_index(pixels.saturating_sub(1), rows))
                }
            };
            canvas.fill_rect(Rect::new(x, y, bar_w, 1), colour.argb());
        }

        if vis.style.peaks {
            let peak = vis.peaks.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            if peak > 0.0 {
                let y = area.bottom() - 1 - (peak * (rows - 1) as f32).round() as i32;
                canvas.fill_rect(Rect::new(x, y, bar_w, 1), colors.peak().argb());
            }
        }
    }
}

/// Map a row counted from the bottom of a `rows`-tall span to a palette index,
/// where 0 is the hottest colour at the top.
fn spectrum_index(row_from_bottom: u32, rows: u32) -> usize {
    let rows = rows.max(1);
    (rows - 1).saturating_sub(row_from_bottom.min(rows - 1)) as usize
}

fn oscilloscope(canvas: &mut Canvas, skin: &Skin, vis: &VisFrame, area: Rect) {
    if vis.wave.is_empty() {
        return;
    }
    let colors = &skin.vis;
    let mid = area.y + area.h as i32 / 2;
    let half = ((area.h as i32 - 1) / 2).max(1);
    let mut previous: Option<i32> = None;

    for col in 0..area.w as i32 {
        // Resample the waveform across the display width.
        let idx = (col as usize * vis.wave.len()) / area.w as usize;
        let sample = vis.wave[idx.min(vis.wave.len() - 1)].clamp(-1.0, 1.0);
        let y = (mid - (sample * half as f32).round() as i32).clamp(area.y, area.bottom() - 1);

        let (from, to) = match vis.style.scope {
            ScopeStyle::Dot => (y, y),
            // Join to the previous column so a steep waveform stays continuous.
            ScopeStyle::Line => {
                let previous = previous.unwrap_or(y);
                (previous.min(y), previous.max(y))
            }
            // Fill between the centre line and the sample.
            ScopeStyle::Solid => (mid.min(y), mid.max(y)),
        };
        for py in from..=to {
            let shade = ((py - mid).abs() * 5 / half) as usize;
            canvas.fill_rect(
                Rect::new(area.x + col, py, 1, 1),
                colors.oscilloscope(shade).argb(),
            );
        }
        previous = Some(y);
    }
}

/// Stereo level meters with peak-hold markers.
///
/// Not a Winamp mode, but the obvious companion to the analyser: it answers
/// "how loud is this, and are the channels balanced" at a glance.
fn level_meters(canvas: &mut Canvas, skin: &Skin, vis: &VisFrame, area: Rect) {
    let colors = &skin.vis;
    // Two bars with a gap, filling the height available.
    let bar_h = ((area.h - 1) / 2).max(1);
    let gap = area.h.saturating_sub(bar_h * 2);

    for (channel, (level, peak)) in [
        (vis.level_left, vis.peak_left),
        (vis.level_right, vis.peak_right),
    ]
    .into_iter()
    .enumerate()
    {
        let y = area.y + (channel as u32 * (bar_h + gap)) as i32;
        let filled = (level.clamp(0.0, 1.0) * area.w as f32).round() as u32;
        for col in 0..filled.min(area.w) {
            // Green on the left through to red at full scale, so clipping is
            // obvious without needing a scale printed alongside.
            let index = (col * 16 / area.w.max(1)) as usize;
            canvas.fill_rect(
                Rect::new(area.x + col as i32, y, 1, bar_h),
                colors.spectrum(15 - index.min(15)).argb(),
            );
        }
        let peak = peak.clamp(0.0, 1.0);
        if peak > 0.0 {
            let x = area.x + ((peak * (area.w - 1) as f32).round() as i32).min(area.w as i32 - 1);
            canvas.fill_rect(Rect::new(x, y, 1, bar_h), colors.peak().argb());
        }
    }
}

/// Draw the equalizer window.
pub fn eq_window(canvas: &mut Canvas, skin: &Skin, view: &EqView) {
    use layout::eq as L;

    canvas.blit(skin, spr::EQ_BG, 0, 0);
    canvas.blit(
        skin,
        if view.active {
            spr::EQ_TITLE_ACTIVE
        } else {
            spr::EQ_TITLE
        },
        0,
        0,
    );
    canvas.blit(
        skin,
        press(
            view.pressed,
            Widget::EqClose,
            spr::EQ_CLOSE,
            spr::EQ_CLOSE_DOWN,
        ),
        L::BTN_CLOSE.x,
        L::BTN_CLOSE.y,
    );
    // The title bar art already draws the shade button; EQ_EX only supplies
    // the pressed state, so blit it solely while the button is held.
    if view.pressed == Some(Widget::EqShade) && skin.has_sheet(Sheet::EqEx) {
        canvas.blit(skin, spr::EQ_MINIMIZE_DOWN, L::BTN_SHADE.x, L::BTN_SHADE.y);
    }

    canvas.blit(
        skin,
        if view.enabled {
            spr::EQ_ON_ACTIVE
        } else {
            spr::EQ_ON
        },
        L::BTN_ON.x,
        L::BTN_ON.y,
    );
    canvas.blit(
        skin,
        if view.auto {
            spr::EQ_AUTO_ACTIVE
        } else {
            spr::EQ_AUTO
        },
        L::BTN_AUTO.x,
        L::BTN_AUTO.y,
    );
    canvas.blit(
        skin,
        press(
            view.pressed,
            Widget::EqPresets,
            spr::EQ_PRESETS,
            spr::EQ_PRESETS_DOWN,
        ),
        L::BTN_PRESETS.x,
        L::BTN_PRESETS.y,
    );

    eq_graph(canvas, skin, view);

    slider(
        canvas,
        skin,
        L::PREAMP,
        view.preamp_db,
        view.pressed == Some(Widget::EqPreamp),
    );
    for (i, gain) in view.bands_db.iter().enumerate() {
        slider(
            canvas,
            skin,
            L::band(i),
            *gain,
            view.pressed == Some(Widget::EqBand(i)),
        );
    }
}

/// One equalizer slider: an animated well plus a thumb.
fn slider(canvas: &mut Canvas, skin: &Skin, well: Rect, gain_db: f32, held: bool) {
    let normalized = ((gain_db.clamp(-12.0, 12.0) + 12.0) / 24.0).clamp(0.0, 1.0);
    let frame = frame_index(normalized, spr::EQ_SLIDER_FRAMES);
    canvas.blit(skin, spr::eq_slider_well(frame), well.x, well.y);
    let y = well.y + ((1.0 - normalized) * layout::eq::SLIDER_TRAVEL as f32).round() as i32;
    canvas.blit(
        skin,
        if held {
            spr::EQ_THUMB_DOWN
        } else {
            spr::EQ_THUMB
        },
        // The 11px thumb is centred in the 14px well.
        well.x + 1,
        y,
    );
}

/// The response curve across the top of the equalizer window.
fn eq_graph(canvas: &mut Canvas, skin: &Skin, view: &EqView) {
    let area = layout::eq::GRAPH;
    canvas.blit(skin, spr::EQ_GRAPH_BG, area.x, area.y);

    // The preamp is drawn as a horizontal line at its own level.
    let preamp_y = gain_to_row(view.preamp_db, area.h);
    canvas.blit(skin, spr::EQ_PREAMP_LINE, area.x, area.y + preamp_y);

    // The curve colour comes from a 1px-wide vertical gradient in the sheet:
    // hot at the top of the graph, cool at the bottom.
    let gradient = skin.sheet(Sheet::Eqmain);
    let colour_at = |row: i32| -> u32 {
        match gradient {
            Some(img) => {
                let y = spr::EQ_GRAPH_LINE_COLORS.y + row.clamp(0, area.h as i32 - 1) as u32;
                let px = img.pixel(spr::EQ_GRAPH_LINE_COLORS.x, y);
                if px >> 24 == 0 {
                    0xFF00_FF00
                } else {
                    px
                }
            }
            None => 0xFF00_FF00,
        }
    };

    let mut previous: Option<i32> = None;
    for col in 0..area.w as i32 {
        let gain = interpolate_bands(&view.bands_db, col as f32 / (area.w - 1) as f32);
        let row = gain_to_row(gain, area.h);
        let from = previous.unwrap_or(row);
        let (lo, hi) = if from <= row {
            (from, row)
        } else {
            (row, from)
        };
        for y in lo..=hi {
            canvas.fill_rect(Rect::new(area.x + col, area.y + y, 1, 1), colour_at(y));
        }
        previous = Some(row);
    }
}

/// Map a gain in dB to a row in a graph `height` pixels tall, with 0 dB in
/// the middle and +12 dB at the top.
fn gain_to_row(gain_db: f32, height: u32) -> i32 {
    let normalized = ((gain_db.clamp(-12.0, 12.0) + 12.0) / 24.0).clamp(0.0, 1.0);
    ((1.0 - normalized) * (height - 1) as f32).round() as i32
}

/// Linearly interpolate between band gains at `t` in 0.0..=1.0 across the
/// whole band range, so the drawn curve passes through each slider's value.
fn interpolate_bands(bands: &[f32; 10], t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let scaled = t * (bands.len() - 1) as f32;
    let i = scaled.floor() as usize;
    if i >= bands.len() - 1 {
        return bands[bands.len() - 1];
    }
    let frac = scaled - i as f32;
    bands[i] + (bands[i + 1] - bands[i]) * frac
}

/// Draw the equalizer collapsed to its title bar.
pub fn eq_window_shade(canvas: &mut Canvas, skin: &Skin, view: &EqView) {
    use layout::eq as L;
    canvas.blit(
        skin,
        if view.active {
            spr::EQ_SHADE_BG_ACTIVE
        } else {
            spr::EQ_SHADE_BG
        },
        0,
        0,
    );
    canvas.blit(skin, spr::EQ_SHADE_CLOSE, L::BTN_CLOSE.x, L::BTN_CLOSE.y);
    canvas.blit(skin, spr::EQ_MAXIMIZE_DOWN, L::BTN_SHADE.x, L::BTN_SHADE.y);
}

/// Draw the playlist window at `layout`'s size.
pub fn playlist_window(
    canvas: &mut Canvas,
    skin: &Skin,
    layout: PlaylistLayout,
    view: &PlaylistView,
) {
    let w = layout.width as i32;
    let h = layout.height as i32;

    // --- frame: title bar, side tiles, bottom bar
    let (left, tile, title, right) = if view.active {
        (
            spr::PL_TOP_LEFT_ACTIVE,
            spr::PL_TOP_TILE_ACTIVE,
            spr::PL_TITLE_ACTIVE,
            spr::PL_TOP_RIGHT_ACTIVE,
        )
    } else {
        (
            spr::PL_TOP_LEFT,
            spr::PL_TOP_TILE,
            spr::PL_TITLE,
            spr::PL_TOP_RIGHT,
        )
    };
    canvas.blit(skin, left, 0, 0);
    canvas.blit_tiled_h(skin, tile, Rect::new(25, 0, layout.width - 50, 20));
    canvas.blit(skin, right, w - 25, 0);
    canvas.blit(skin, title, (w - 100) / 2, 0);

    let side = Rect::new(0, 20, 12, layout.height - 58);
    canvas.blit_tiled_v(skin, spr::PL_LEFT_TILE, side);
    canvas.blit_tiled_v(
        skin,
        spr::PL_RIGHT_TILE,
        Rect::new(w - 20, 20, 20, layout.height - 58),
    );

    canvas.blit(skin, spr::PL_BOTTOM_LEFT, 0, h - 38);
    if layout.width > 275 {
        canvas.blit_tiled_h(
            skin,
            spr::PL_BOTTOM_TILE,
            Rect::new(125, h - 38, layout.width - 275, 38),
        );
    }
    canvas.blit(skin, spr::PL_BOTTOM_RIGHT, w - 150, h - 38);

    if !view.menu_buttons {
        // Select and Misc open drop-ups full of things a phone has no use for
        // - invert selection, sort, file info - so they are painted out
        // rather than left to be pressed for nothing.
        //
        // List is not: beside it the bar is the black time display on one
        // side and the button's own face on the other, with no stretch of
        // plain bar anywhere near to copy over it. It keeps its place and is
        // given something to do instead.
        // One stretch across both, rather than a patch per button: the
        // raised edge the bar draws around each one reaches further out than
        // its hit rect, and leaves a thin line behind otherwise. The gap
        // between them is plain bar anyway, and the tile is the same in
        // every column, so this joins up seamlessly.
        let sel = layout.btn_select();
        let misc = layout.btn_misc();
        canvas.blit_tiled_h(
            skin,
            spr::PL_BOTTOM_BLANK,
            Rect::new(
                sel.x - 4,
                sel.y - 1,
                (misc.x + misc.w as i32 + 4 - sel.x + 4) as u32,
                20,
            ),
        );
    }

    // The frame art carries the unfocused buttons; these are the lit versions.
    if view.active {
        canvas.blit(skin, spr::PL_CLOSE_ACTIVE, layout.btn_close().x, 3);
        canvas.blit(skin, spr::PL_SHADE_ACTIVE, layout.btn_shade().x, 3);
    }

    // --- track list
    let list = layout.list();
    canvas.fill_rect(list, skin.playlist.normal_bg.argb());
    let visible = layout.visible_rows();
    for row in 0..visible {
        let Some(entry) = view.rows.get(view.scroll + row) else {
            break;
        };
        let y = list.y + (row as u32 * layout::PLAYLIST_ROW_H) as i32;
        let row_rect = Rect::new(list.x, y, list.w, layout::PLAYLIST_ROW_H);
        if entry.selected {
            canvas.fill_rect(row_rect, skin.playlist.selected_bg.argb());
        }
        let colour = if entry.playing {
            skin.playlist.current
        } else {
            skin.playlist.normal
        };
        // Centre the 6px glyphs in the 13px row.
        let text_y = y + 3;
        let number = format!("{}. ", view.scroll + row + 1);
        let duration = &entry.duration;
        let duration_w = duration.chars().count() as u32 * spr::CHAR_W;
        let text_w = list.w.saturating_sub(duration_w + 8);

        // Masked so the row's colour comes through and the selected-row
        // highlight is not painted over by the font's cell background.
        canvas.text_masked(
            skin,
            &format!("{number}{}", entry.title),
            Rect::new(list.x + 2, text_y, text_w, 6),
            colour.argb(),
        );
        canvas.text_masked(
            skin,
            duration,
            Rect::new(list.right() - duration_w as i32 - 2, text_y, duration_w, 6),
            colour.argb(),
        );
    }

    // --- scrollbar
    let handle = layout.scroll_handle(view.scroll, view.rows.len(), visible);
    canvas.blit(skin, spr::PL_SCROLL_HANDLE, handle.x, handle.y);

    // --- bottom bar
    // The ADD / REM / SEL / MISC / LIST buttons are part of the frame artwork.
    // The sprites named after them are the drop-up menu entries, drawn only
    // while a menu is open.
    if let Some(menu) = view.open_menu {
        draw_playlist_menu(canvas, skin, layout, menu);
    }

    canvas.text_masked(
        skin,
        &view.total_time,
        layout.running_time(),
        skin.playlist.normal.argb(),
    );

    // The mini visualiser only fits once the window is wide enough that the
    // left button block and the right time block stop meeting in the middle.
    let vis_area = layout.visualizer();
    if layout.width >= 350 {
        visualizer(
            canvas,
            skin,
            &view.vis,
            Rect::new(vis_area.x + 2, vis_area.y + 12, 72, 16),
        );
    }
}

/// The drop-up menu that opens above one of the playlist's bottom buttons.
fn draw_playlist_menu(canvas: &mut Canvas, skin: &Skin, layout: PlaylistLayout, menu: Widget) {
    let (anchor, bar, items): (Rect, Sprite, &[Sprite]) = match menu {
        Widget::PlAdd => (
            layout.btn_add(),
            spr::PL_ADD_MENU_BAR,
            &[spr::PL_ADD_URL, spr::PL_ADD_DIR, spr::PL_ADD_FILE],
        ),
        Widget::PlRemove => (
            layout.btn_remove(),
            spr::PL_REMOVE_MENU_BAR,
            &[
                spr::PL_REMOVE_MISC,
                spr::PL_REMOVE_ALL,
                spr::PL_CROP,
                spr::PL_REMOVE_SEL,
            ],
        ),
        Widget::PlSelect => (
            layout.btn_select(),
            spr::PL_SELECT_MENU_BAR,
            &[spr::PL_INVERT_SEL, spr::PL_SELECT_ZERO, spr::PL_SELECT_ALL],
        ),
        Widget::PlMisc => (
            layout.btn_misc(),
            spr::PL_MISC_MENU_BAR,
            &[spr::PL_SORT_LIST, spr::PL_FILE_INFO, spr::PL_MISC_OPTS],
        ),
        Widget::PlList2 => (
            layout.btn_list(),
            spr::PL_LIST_MENU_BAR,
            &[spr::PL_NEW_LIST, spr::PL_SAVE_LIST, spr::PL_LOAD_LIST],
        ),
        _ => return,
    };
    // Entries stack upwards from the button, with a bar down the left edge.
    let top = anchor.bottom() - (items.len() as i32) * 18;
    canvas.blit(skin, bar, anchor.x - 3, top);
    for (i, sprite) in items.iter().enumerate() {
        canvas.blit(skin, *sprite, anchor.x, top + (i as i32) * 18);
    }
}

/// Draw the playlist collapsed to its title bar.
pub fn playlist_window_shade(
    canvas: &mut Canvas,
    skin: &Skin,
    layout: PlaylistLayout,
    view: &PlaylistView,
) {
    let w = layout.width as i32;
    canvas.blit(skin, spr::PL_SHADE_BG_LEFT, 0, 0);
    canvas.blit_tiled_h(
        skin,
        spr::PL_SHADE_BG,
        Rect::new(25, 0, layout.width.saturating_sub(75), 14),
    );
    canvas.blit(
        skin,
        if view.active {
            spr::PL_SHADE_BG_RIGHT_ACTIVE
        } else {
            spr::PL_SHADE_BG_RIGHT
        },
        w - 50,
        0,
    );
    let title = view
        .rows
        .iter()
        .find(|r| r.playing)
        .map(|r| r.title.clone())
        .unwrap_or_else(|| view.name.clone());
    canvas.text_clipped(
        skin,
        &title,
        Rect::new(5, 4, layout.width.saturating_sub(90), 6),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::view::{BarStyle, VisStyle};
    use rustamp_skin::{Rgb, VisColors};

    /// A skin carrying only what the visualiser needs: a known palette.
    ///
    /// Entry 0 is the background, 1 the grid, 2..=17 the spectrum ramp (hot to
    /// cold), 18..=22 the oscilloscope shades and 23 the peak colour. Giving
    /// each a distinct red value makes it obvious which one a test hit.
    fn vis_skin() -> Skin {
        let mut buf = Vec::new();
        {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            w.start_file::<_, ()>("MAIN.BMP", zip::write::SimpleFileOptions::default())
                .unwrap();
            let mut bmp = vec![0u8; 14 + 40];
            bmp[0..2].copy_from_slice(b"BM");
            bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
            bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
            bmp[18..22].copy_from_slice(&1i32.to_le_bytes());
            bmp[22..26].copy_from_slice(&1i32.to_le_bytes());
            bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
            bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
            bmp.extend_from_slice(&[0, 0, 0, 0]);
            std::io::Write::write_all(&mut w, &bmp).unwrap();
            w.finish().unwrap();
        }
        let mut skin = Skin::from_archive(&buf, "vis".into()).unwrap();
        let mut colors = [Rgb(0, 0, 0); 24];
        for (i, c) in colors.iter_mut().enumerate() {
            *c = Rgb(i as u8, 0, 0);
        }
        skin.vis = VisColors(colors);
        skin
    }

    fn bg(skin: &Skin) -> u32 {
        skin.vis.get(0).argb()
    }

    /// Columns in `area` carrying anything other than the background.
    fn lit_columns(canvas: &Canvas, area: Rect, background: u32) -> Vec<i32> {
        let mut out = Vec::new();
        for x in area.x..area.right() {
            let lit =
                (area.y..area.bottom()).any(|y| canvas.pixel(x as u32, y as u32) != background);
            if lit {
                out.push(x);
            }
        }
        out
    }

    fn frame(kind: VisKind, style: VisStyle, bars: Vec<f32>) -> VisFrame {
        VisFrame {
            kind,
            style,
            peaks: bars.clone(),
            bars,
            ..Default::default()
        }
    }

    const AREA: Rect = Rect::new(0, 0, 76, 16);

    #[test]
    fn a_visualiser_that_is_off_leaves_the_artwork_alone() {
        let skin = vis_skin();
        let mut c = Canvas::new(76, 16);
        c.fill_rect(AREA, 0xFFAB_CDEF);
        let vis = frame(VisKind::Off, VisStyle::classic(), vec![1.0]);
        visualizer(&mut c, &skin, &vis, AREA);
        assert_eq!(c.pixel(0, 0), 0xFFAB_CDEF, "the skin should show through");
    }

    #[test]
    fn the_visualiser_paints_its_own_background_first() {
        let skin = vis_skin();
        let mut c = Canvas::new(76, 16);
        c.fill_rect(AREA, 0xFFAB_CDEF);
        let vis = frame(VisKind::Spectrum, VisStyle::classic(), vec![0.0; 19]);
        visualizer(&mut c, &skin, &vis, AREA);
        assert_eq!(c.pixel(0, 0), bg(&skin));
    }

    #[test]
    fn wide_bars_are_three_pixels_on_a_four_pixel_pitch() {
        let skin = vis_skin();
        let mut c = Canvas::new(76, 16);
        let style = VisStyle {
            bars: BarStyle::Wide,
            peaks: false,
            ..VisStyle::classic()
        };
        visualizer(
            &mut c,
            &skin,
            &frame(VisKind::Spectrum, style, vec![1.0; 19]),
            AREA,
        );

        let lit = lit_columns(&c, AREA, bg(&skin));
        assert_eq!(&lit[..6], &[0, 1, 2, 4, 5, 6], "3px bar then a 1px gap");
        assert_eq!(lit.len(), 19 * 3);
    }

    #[test]
    fn thin_bars_are_one_pixel_on_a_two_pixel_pitch() {
        let skin = vis_skin();
        let mut c = Canvas::new(76, 16);
        let style = VisStyle {
            bars: BarStyle::Thin,
            peaks: false,
            ..VisStyle::classic()
        };
        visualizer(
            &mut c,
            &skin,
            &frame(VisKind::Spectrum, style, vec![1.0; 38]),
            AREA,
        );

        let lit = lit_columns(&c, AREA, bg(&skin));
        assert_eq!(&lit[..4], &[0, 2, 4, 6]);
        assert_eq!(lit.len(), 38);
    }

    #[test]
    fn bar_height_follows_the_value_and_grows_from_the_bottom() {
        let skin = vis_skin();
        let mut c = Canvas::new(76, 16);
        let style = VisStyle {
            peaks: false,
            ..VisStyle::classic()
        };
        let mut bars = vec![0.0; 19];
        bars[0] = 0.5;
        visualizer(&mut c, &skin, &frame(VisKind::Spectrum, style, bars), AREA);

        let lit = (0..16).filter(|y| c.pixel(0, *y) != bg(&skin)).count();
        assert_eq!(lit, 8, "half height in a 16px display is 8 pixels");
        assert_ne!(c.pixel(0, 15), bg(&skin), "the bottom row is filled");
        assert_eq!(c.pixel(0, 7), bg(&skin), "the top half is not");
    }

    #[test]
    fn peak_markers_are_drawn_only_when_enabled() {
        let skin = vis_skin();
        let peak_colour = skin.vis.peak().argb();
        let mut bars = vec![0.0; 19];
        bars[0] = 0.1;
        let mut vis = frame(VisKind::Spectrum, VisStyle::classic(), bars);
        vis.peaks = vec![0.0; 19];
        vis.peaks[0] = 0.9;

        let mut on = Canvas::new(76, 16);
        visualizer(&mut on, &skin, &vis, AREA);
        assert!(
            (0..16).any(|y| on.pixel(0, y) == peak_colour),
            "the peak marker was not drawn"
        );

        vis.style.peaks = false;
        let mut off = Canvas::new(76, 16);
        visualizer(&mut off, &skin, &vis, AREA);
        assert!(
            !(0..16).any(|y| off.pixel(0, y) == peak_colour),
            "the peak marker was drawn despite being switched off"
        );
    }

    #[test]
    fn the_lines_palette_gives_each_bar_a_single_flat_colour() {
        let skin = vis_skin();
        let mut c = Canvas::new(76, 16);
        let style = VisStyle {
            peaks: false,
            palette: SpectrumPalette::Lines,
            ..VisStyle::classic()
        };
        visualizer(
            &mut c,
            &skin,
            &frame(VisKind::Spectrum, style, vec![1.0; 19]),
            AREA,
        );

        let colours: Vec<u32> = (0..16).map(|y| c.pixel(0, y)).collect();
        assert!(
            colours.windows(2).all(|w| w[0] == w[1]),
            "a Lines bar should be one colour, got {colours:?}"
        );
    }

    #[test]
    fn the_normal_palette_shades_a_bar_from_top_to_bottom() {
        let skin = vis_skin();
        let mut c = Canvas::new(76, 16);
        let style = VisStyle {
            peaks: false,
            ..VisStyle::classic()
        };
        visualizer(
            &mut c,
            &skin,
            &frame(VisKind::Spectrum, style, vec![1.0; 19]),
            AREA,
        );
        assert_ne!(
            c.pixel(0, 0),
            c.pixel(0, 15),
            "top and bottom should differ"
        );
    }

    #[test]
    fn the_fire_palette_runs_the_whole_ramp_inside_a_short_bar() {
        let skin = vis_skin();
        let mut style = VisStyle {
            peaks: false,
            ..VisStyle::classic()
        };
        let mut bars = vec![0.0; 19];
        bars[0] = 0.25; // four pixels tall

        let mut normal = Canvas::new(76, 16);
        let vis = frame(VisKind::Spectrum, style, bars.clone());
        visualizer(&mut normal, &skin, &vis, AREA);

        style.palette = SpectrumPalette::Fire;
        let mut fire = Canvas::new(76, 16);
        visualizer(
            &mut fire,
            &skin,
            &frame(VisKind::Spectrum, style, bars),
            AREA,
        );

        // Row 12 is the top of a four-pixel bar: a cold colour under Normal,
        // the hot end of the ramp under Fire.
        assert_ne!(normal.pixel(0, 12), fire.pixel(0, 12));
        assert_eq!(fire.pixel(0, 12), skin.vis.spectrum(0).argb());
    }

    fn wave_frame(style: ScopeStyle, wave: Vec<f32>) -> VisFrame {
        VisFrame {
            kind: VisKind::Oscilloscope,
            style: VisStyle {
                scope: style,
                ..VisStyle::classic()
            },
            wave,
            ..Default::default()
        }
    }

    /// A full-scale ramp: steep enough that a dot scope leaves gaps.
    fn ramp_wave() -> Vec<f32> {
        (0..76).map(|i| (i as f32 / 75.0) * 2.0 - 1.0).collect()
    }

    #[test]
    fn the_dot_scope_draws_one_pixel_per_column() {
        let skin = vis_skin();
        let mut c = Canvas::new(76, 16);
        visualizer(
            &mut c,
            &skin,
            &wave_frame(ScopeStyle::Dot, ramp_wave()),
            AREA,
        );
        for x in 0..76u32 {
            let lit = (0..16).filter(|y| c.pixel(x, *y) != bg(&skin)).count();
            assert_eq!(lit, 1, "column {x} should carry exactly one dot");
        }
    }

    #[test]
    fn the_line_scope_joins_steep_columns() {
        let skin = vis_skin();
        let mut c = Canvas::new(76, 16);
        visualizer(
            &mut c,
            &skin,
            &wave_frame(ScopeStyle::Line, ramp_wave()),
            AREA,
        );
        let total: usize = (0..76u32)
            .map(|x| (0..16).filter(|y| c.pixel(x, *y) != bg(&skin)).count())
            .sum();
        assert!(
            total > 76,
            "a line scope should fill the gaps, drew {total}"
        );
    }

    #[test]
    fn the_solid_scope_fills_back_to_the_centre_line() {
        let skin = vis_skin();
        let mut c = Canvas::new(76, 16);
        let vis = wave_frame(ScopeStyle::Solid, vec![1.0; 76]);
        visualizer(&mut c, &skin, &vis, AREA);
        assert_ne!(c.pixel(0, 8), bg(&skin), "the centre row should be filled");
        assert_ne!(c.pixel(0, 1), bg(&skin), "and so should the peak");
        assert_eq!(c.pixel(0, 15), bg(&skin), "but not the far side");
    }

    #[test]
    fn an_empty_waveform_draws_nothing_but_the_background() {
        let skin = vis_skin();
        let mut c = Canvas::new(76, 16);
        visualizer(
            &mut c,
            &skin,
            &wave_frame(ScopeStyle::Line, Vec::new()),
            AREA,
        );
        assert!(lit_columns(&c, AREA, bg(&skin)).is_empty());
    }

    fn meter_frame(left: f32, right: f32, peak_left: f32) -> VisFrame {
        VisFrame {
            kind: VisKind::VuMeter,
            style: VisStyle::classic(),
            level_left: left,
            level_right: right,
            peak_left,
            peak_right: right,
            ..Default::default()
        }
    }

    #[test]
    fn the_level_meter_fills_in_proportion_to_the_level() {
        let skin = vis_skin();
        let mut c = Canvas::new(76, 16);
        visualizer(&mut c, &skin, &meter_frame(0.5, 0.0, 0.0), AREA);
        let filled = (0..76u32).filter(|x| c.pixel(*x, 0) != bg(&skin)).count();
        assert_eq!(filled, 38, "half of 76 columns");
    }

    #[test]
    fn the_two_channels_are_metered_separately() {
        let skin = vis_skin();
        let mut c = Canvas::new(76, 16);
        visualizer(&mut c, &skin, &meter_frame(1.0, 0.0, 0.0), AREA);
        let top = (0..76u32).filter(|x| c.pixel(*x, 0) != bg(&skin)).count();
        let bottom = (0..76u32).filter(|x| c.pixel(*x, 15) != bg(&skin)).count();
        assert_eq!(top, 76, "left channel is at full scale");
        assert_eq!(bottom, 0, "right channel is silent");
    }

    #[test]
    fn the_level_meter_marks_the_held_peak() {
        let skin = vis_skin();
        let peak_colour = skin.vis.peak().argb();
        let mut c = Canvas::new(76, 16);
        visualizer(&mut c, &skin, &meter_frame(0.2, 0.0, 0.9), AREA);
        let x = (0..76u32)
            .find(|x| c.pixel(*x, 0) == peak_colour)
            .expect("no peak marker drawn");
        assert!((66..=68).contains(&x), "marker at {x}, expected about 67");
    }

    #[test]
    fn a_visualiser_with_no_room_draws_nothing_rather_than_panicking() {
        let skin = vis_skin();
        let mut c = Canvas::new(8, 8);
        let vis = frame(VisKind::Spectrum, VisStyle::classic(), vec![1.0]);
        for area in [Rect::new(0, 0, 0, 8), Rect::new(0, 0, 8, 0)] {
            visualizer(&mut c, &skin, &vis, area);
        }
    }

    #[test]
    fn more_bars_than_fit_are_clipped_at_the_edge() {
        let skin = vis_skin();
        let mut c = Canvas::new(76, 16);
        // 40 wide bars would need 160px; drawing must stop at the edge.
        let vis = frame(VisKind::Spectrum, VisStyle::classic(), vec![1.0; 40]);
        visualizer(&mut c, &skin, &vis, AREA);
        let lit = lit_columns(&c, AREA, bg(&skin));
        assert!(lit.iter().all(|x| *x < 76));
    }

    #[test]
    fn frame_index_spans_the_whole_filmstrip() {
        assert_eq!(frame_index(0.0, 28), 0);
        assert_eq!(frame_index(1.0, 28), 27);
        assert_eq!(frame_index(0.5, 28), 14);
        assert_eq!(frame_index(-5.0, 28), 0, "clamped below");
        assert_eq!(frame_index(5.0, 28), 27, "clamped above");
    }

    #[test]
    fn gain_maps_zero_db_to_the_middle_of_the_graph() {
        assert_eq!(gain_to_row(0.0, 19), 9);
        assert_eq!(gain_to_row(12.0, 19), 0, "+12 dB is the top row");
        assert_eq!(gain_to_row(-12.0, 19), 18, "-12 dB is the bottom row");
    }

    #[test]
    fn gain_is_clamped_into_the_graph() {
        assert_eq!(gain_to_row(99.0, 19), gain_to_row(12.0, 19));
        assert_eq!(gain_to_row(-99.0, 19), gain_to_row(-12.0, 19));
    }

    #[test]
    fn the_curve_passes_through_every_band_value() {
        let mut bands = [0.0f32; 10];
        bands[0] = -6.0;
        bands[9] = 9.0;
        bands[4] = 3.0;
        assert!((interpolate_bands(&bands, 0.0) - -6.0).abs() < 1e-5);
        assert!((interpolate_bands(&bands, 1.0) - 9.0).abs() < 1e-5);
        // Band 4 sits at 4/9 of the way across.
        assert!((interpolate_bands(&bands, 4.0 / 9.0) - 3.0).abs() < 1e-4);
    }

    #[test]
    fn the_curve_interpolates_between_bands() {
        let mut bands = [0.0f32; 10];
        bands[0] = 0.0;
        bands[1] = 12.0;
        // Halfway between band 0 and band 1.
        let mid = interpolate_bands(&bands, 0.5 / 9.0);
        assert!((mid - 6.0).abs() < 0.1, "midpoint was {mid}");
    }

    #[test]
    fn interpolation_clamps_outside_the_band_range() {
        let bands = [1.0f32; 10];
        assert_eq!(interpolate_bands(&bands, -1.0), 1.0);
        assert_eq!(interpolate_bands(&bands, 2.0), 1.0);
    }

    #[test]
    fn pressed_controls_select_the_depressed_sprite() {
        assert_eq!(
            press(
                Some(Widget::Play),
                Widget::Play,
                spr::BTN_PLAY,
                spr::BTN_PLAY_DOWN
            ),
            spr::BTN_PLAY_DOWN
        );
        assert_eq!(
            press(
                Some(Widget::Stop),
                Widget::Play,
                spr::BTN_PLAY,
                spr::BTN_PLAY_DOWN
            ),
            spr::BTN_PLAY
        );
        assert_eq!(
            press(None, Widget::Play, spr::BTN_PLAY, spr::BTN_PLAY_DOWN),
            spr::BTN_PLAY
        );
    }
}
