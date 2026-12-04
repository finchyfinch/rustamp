//! The visualiser window's picture: MilkDrop-style effects, drawn in software.
//!
//! MilkDrop's look comes from feedback. Every frame the previous picture is
//! drawn back over itself slightly zoomed, turned and warped, and a little
//! darker, and the music's waveform is drawn on top, so shapes smear into
//! trails that flow with the music. This does the same on the CPU: the
//! feedback runs at a modest resolution and is smoothed up to the window, so
//! it runs anywhere, with no graphics driver or library involved.
//!
//! Built-in presets — how the picture zooms, turns and warps, how long its
//! trails last, the waveform's shape and colours — play in turn and blend
//! from one to the next, and the bass drives a beat that kicks the motion.

use std::time::Duration;

use crate::text::{PxRect, Surface, TextFont};

/// The feedback never runs wider than this, however big the window.
const MAX_WIDTH: usize = 640;
const MIN_WIDTH: usize = 160;
const MIN_HEIGHT: usize = 90;
const MAX_HEIGHT: usize = 480;
/// Window pixels across per feedback pixel.
const DOWNSCALE: f32 = 3.0;
/// How long one preset takes to blend into the next, in seconds.
const BLEND_SECS: f32 = 2.5;
/// How long a preset plays before the next takes over, unless held. It
/// waits for a beat to change on, up to a few seconds more.
const PRESET_SECS: f32 = 25.0;
const PRESET_GRACE_SECS: f32 = 5.0;
/// The warp is worked out on this grid and interpolated in between, as
/// MilkDrop does: smooth, and far cheaper than per pixel.
const GRID_X: usize = 32;
const GRID_Y: usize = 24;

/// The shape the waveform is drawn in.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Wave {
    /// An oscilloscope trace across the middle.
    Line,
    /// The trace and its reflection.
    MirrorLine,
    /// The trace bent round into a ring.
    Circle,
    /// Left against later samples: a phase scope, as scattered dots.
    Dots,
    /// The spectrum as spokes round the centre.
    Spokes,
}

/// One look: how the picture moves, and how the music is drawn on it. The
/// motion figures are per frame at 60 frames a second, scaled to the real
/// frame time.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: &'static str,
    /// Above 1 the picture streams outward from the centre; below, inward.
    zoom: f32,
    /// How much more the edges zoom than the middle.
    radial: f32,
    /// Turn, in radians.
    rotation: f32,
    /// A wobble: its size, spacing and speed.
    warp: f32,
    warp_scale: f32,
    warp_speed: f32,
    /// A slow wandering of the whole picture.
    drift: f32,
    /// How much of the last frame survives: the length of the trails.
    decay: f32,
    wave: Wave,
    wave_size: f32,
    /// Colour cycle speed, in turns of the colour wheel per second.
    hue_speed: f32,
    /// Mirrored left to right, as a kaleidoscope.
    mirror: bool,
    /// How hard a beat kicks the zoom and the turn.
    beat_zoom: f32,
    beat_turn: f32,
}

pub const PRESETS: &[Preset] = &[
    Preset {
        name: "Tunnel",
        zoom: 1.035,
        radial: 0.3,
        rotation: 0.004,
        warp: 0.002,
        warp_scale: 3.0,
        warp_speed: 0.8,
        drift: 0.0,
        decay: 0.94,
        wave: Wave::Circle,
        wave_size: 0.6,
        hue_speed: 0.05,
        mirror: false,
        beat_zoom: 0.03,
        beat_turn: 0.0,
    },
    Preset {
        name: "Spiral Galaxy",
        zoom: 1.012,
        radial: 0.0,
        rotation: 0.028,
        warp: 0.001,
        warp_scale: 2.0,
        warp_speed: 0.5,
        drift: 0.0,
        decay: 0.965,
        wave: Wave::Dots,
        wave_size: 0.8,
        hue_speed: 0.08,
        mirror: false,
        beat_zoom: 0.01,
        beat_turn: 0.03,
    },
    Preset {
        name: "Liquid",
        zoom: 1.004,
        radial: 0.0,
        rotation: 0.0,
        warp: 0.008,
        warp_scale: 4.0,
        warp_speed: 1.2,
        drift: 0.4,
        decay: 0.965,
        wave: Wave::Line,
        wave_size: 0.5,
        hue_speed: 0.04,
        mirror: false,
        beat_zoom: 0.015,
        beat_turn: 0.0,
    },
    Preset {
        name: "Kaleidoscope",
        zoom: 1.02,
        radial: 0.1,
        rotation: 0.014,
        warp: 0.004,
        warp_scale: 5.0,
        warp_speed: 0.7,
        drift: 0.0,
        decay: 0.955,
        wave: Wave::MirrorLine,
        wave_size: 0.55,
        hue_speed: 0.1,
        mirror: true,
        beat_zoom: 0.02,
        beat_turn: -0.02,
    },
    Preset {
        name: "Starburst",
        zoom: 0.985,
        radial: 0.4,
        rotation: -0.006,
        warp: 0.0,
        warp_scale: 1.0,
        warp_speed: 0.0,
        drift: 0.0,
        decay: 0.95,
        wave: Wave::Spokes,
        wave_size: 0.7,
        hue_speed: 0.12,
        mirror: false,
        beat_zoom: -0.035,
        beat_turn: 0.0,
    },
    Preset {
        name: "Ripples",
        zoom: 1.0,
        radial: 0.0,
        rotation: 0.002,
        warp: 0.006,
        warp_scale: 9.0,
        warp_speed: 2.0,
        drift: 0.0,
        decay: 0.97,
        wave: Wave::Circle,
        wave_size: 0.35,
        hue_speed: 0.06,
        mirror: false,
        beat_zoom: 0.02,
        beat_turn: 0.01,
    },
    Preset {
        name: "Nebula",
        zoom: 1.008,
        radial: -0.2,
        rotation: -0.009,
        warp: 0.003,
        warp_scale: 2.5,
        warp_speed: 0.4,
        drift: 0.2,
        decay: 0.985,
        wave: Wave::Dots,
        wave_size: 0.6,
        hue_speed: 0.03,
        mirror: false,
        beat_zoom: 0.01,
        beat_turn: 0.0,
    },
    Preset {
        name: "Drift",
        zoom: 1.006,
        radial: 0.0,
        rotation: 0.0,
        warp: 0.003,
        warp_scale: 3.0,
        warp_speed: 0.6,
        drift: 1.0,
        decay: 0.96,
        wave: Wave::MirrorLine,
        wave_size: 0.45,
        hue_speed: 0.07,
        mirror: false,
        beat_zoom: 0.02,
        beat_turn: 0.0,
    },
];

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// `a` turning into `b`, `t` of the way there, eased at both ends.
fn blend(a: &Preset, b: &Preset, t: f32) -> Preset {
    // The ends are the presets themselves, not arithmetic that nearly is.
    if t <= 0.0 {
        return a.clone();
    }
    if t >= 1.0 {
        return b.clone();
    }
    let t = t * t * (3.0 - 2.0 * t);
    let past_half = t >= 0.5;
    Preset {
        name: if past_half { b.name } else { a.name },
        zoom: lerp(a.zoom, b.zoom, t),
        radial: lerp(a.radial, b.radial, t),
        rotation: lerp(a.rotation, b.rotation, t),
        warp: lerp(a.warp, b.warp, t),
        warp_scale: lerp(a.warp_scale, b.warp_scale, t),
        warp_speed: lerp(a.warp_speed, b.warp_speed, t),
        drift: lerp(a.drift, b.drift, t),
        decay: lerp(a.decay, b.decay, t),
        wave: if past_half { b.wave } else { a.wave },
        wave_size: lerp(a.wave_size, b.wave_size, t),
        hue_speed: lerp(a.hue_speed, b.hue_speed, t),
        mirror: if past_half { b.mirror } else { a.mirror },
        beat_zoom: lerp(a.beat_zoom, b.beat_zoom, t),
        beat_turn: lerp(a.beat_turn, b.beat_turn, t),
    }
}

/// What the visualiser hears in one frame.
pub struct Audio<'a> {
    /// The latest samples, mixed to mono, -1 to 1.
    pub wave: &'a [f32],
    /// Spectrum bands from low to high, 0 to 1.
    pub bands: &'a [f32],
}

/// Hears a beat as the bass jumping well above its recent level.
#[derive(Debug, Default)]
struct Beat {
    average: f32,
    since: f32,
    /// 1 on a beat, falling away over a third of a second.
    envelope: f32,
}

impl Beat {
    fn hear(&mut self, bass: f32, dt: f32) -> bool {
        self.since += dt;
        self.envelope = (self.envelope - dt * 3.0).max(0.0);
        let beat = bass > 0.2 && bass > self.average * 1.3 && self.since > 0.25;
        // A slow running level, so a loud passage is not one long beat.
        self.average += (bass - self.average) * (dt * 2.0).min(1.0);
        if beat {
            self.since = 0.0;
            self.envelope = 1.0;
        }
        beat
    }
}

/// A colour from hue (turns), saturation and value, all 0 to 1.
fn hsv(hue: f32, saturation: f32, value: f32) -> [f32; 3] {
    let h = hue.rem_euclid(1.0) * 6.0;
    let sector = h as u32;
    let f = h - sector as f32;
    let (p, q, t) = (
        value * (1.0 - saturation),
        value * (1.0 - saturation * f),
        value * (1.0 - saturation * (1.0 - f)),
    );
    match sector {
        0 => [value, t, p],
        1 => [q, value, p],
        2 => [p, value, t],
        3 => [p, q, value],
        4 => [t, p, value],
        _ => [value, p, q],
    }
}

/// Run `fill` over horizontal bands of `out`, a picture `width` wide, one
/// band per core. `fill` is given each band's first row.
fn in_bands<T: Send>(out: &mut [T], width: usize, fill: impl Fn(usize, &mut [T]) + Sync) {
    let width = width.max(1);
    let rows = out.len() / width;
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .clamp(1, 8);
    if threads == 1 || rows < 64 {
        fill(0, out);
        return;
    }
    let per = rows.div_ceil(threads);
    std::thread::scope(|scope| {
        for (i, band) in out.chunks_mut(per * width).enumerate() {
            let fill = &fill;
            scope.spawn(move || fill(i * per, band));
        }
    });
}

/// The colour at fractional position `(x, y)` of `picture`, blended from its
/// four neighbours; black outside it.
fn sample(picture: &[[f32; 3]], w: usize, h: usize, x: f32, y: f32) -> [f32; 3] {
    if !(x >= 0.0 && y >= 0.0 && x <= (w - 1) as f32 && y <= (h - 1) as f32) {
        return [0.0; 3];
    }
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let (a, b) = (picture[y0 * w + x0], picture[y0 * w + x1]);
    let (c, d) = (picture[y1 * w + x0], picture[y1 * w + x1]);
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = lerp(lerp(a[i], b[i], fx), lerp(c[i], d[i], fx), fy);
    }
    out
}

pub struct Visualiser {
    width: usize,
    height: usize,
    /// The picture, and the one being drawn from it: RGB, 0 to 1.
    front: Vec<[f32; 3]>,
    back: Vec<[f32; 3]>,
    time: f32,
    preset: usize,
    /// The preset being blended away from, and how far the blend has got.
    from: Option<(usize, f32)>,
    preset_age: f32,
    held: bool,
    beat: Beat,
    /// Text shown briefly over the picture, and for how much longer.
    caption: Option<(String, f32)>,
    /// Picks the next preset.
    rng: u64,
    /// Feedback level, in 1024ths, to screen brightness: a gentle lift in
    /// the darks so trails glow rather than vanish, without turning them to
    /// grey haze.
    tone: Vec<u32>,
}

impl Visualiser {
    /// A visualiser for a window `width` x `height` pixels.
    pub fn new(width: u32, height: u32) -> Visualiser {
        let (w, h) = Visualiser::internal_size(width, height);
        Visualiser {
            width: w,
            height: h,
            front: vec![[0.0; 3]; w * h],
            back: vec![[0.0; 3]; w * h],
            time: 0.0,
            preset: 0,
            from: None,
            preset_age: 0.0,
            held: false,
            beat: Beat::default(),
            caption: None,
            rng: 0x9E37_79B9_7F4A_7C15,
            tone: (0..1024)
                .map(|i| ((i as f32 / 1023.0).powf(0.85) * 255.0 + 0.5) as u32)
                .collect(),
        }
    }

    /// The feedback's size for a window: about a third of it across, within
    /// limits, in the window's shape.
    pub fn internal_size(width: u32, height: u32) -> (usize, usize) {
        let (ww, wh) = (width.max(1) as f32, height.max(1) as f32);
        let w = ((ww / DOWNSCALE) as usize).clamp(MIN_WIDTH, MAX_WIDTH);
        let h = ((w as f32 * wh / ww).round() as usize).clamp(MIN_HEIGHT, MAX_HEIGHT);
        (w, h)
    }

    /// Follow the window's size. The picture starts again if its own size
    /// changes, which is only noticeable for a moment.
    pub fn resize(&mut self, width: u32, height: u32) {
        let (w, h) = Visualiser::internal_size(width, height);
        if (w, h) != (self.width, self.height) {
            self.width = w;
            self.height = h;
            self.front = vec![[0.0; 3]; w * h];
            self.back = vec![[0.0; 3]; w * h];
        }
    }

    pub fn preset_name(&self) -> &'static str {
        PRESETS[self.preset].name
    }

    /// Switch to the preset called `name`, if there is one.
    pub fn set_preset_named(&mut self, name: &str) -> bool {
        match PRESETS.iter().position(|p| p.name == name) {
            Some(i) => {
                self.preset = i;
                self.from = None;
                self.preset_age = 0.0;
                true
            }
            None => false,
        }
    }

    fn change_to(&mut self, next: usize) {
        if next == self.preset {
            return;
        }
        self.from = Some((self.preset, 0.0));
        self.preset = next;
        self.preset_age = 0.0;
        self.show_caption(PRESETS[next].name.to_string(), 2.5);
    }

    /// Blend into another preset, chosen at random.
    pub fn next_preset(&mut self) {
        // xorshift: plenty for choosing a picture.
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        let skip = 1 + (self.rng % (PRESETS.len() as u64 - 1)) as usize;
        self.change_to((self.preset + skip) % PRESETS.len());
    }

    /// Blend back into the preset before this one in the list.
    pub fn previous_preset(&mut self) {
        self.change_to((self.preset + PRESETS.len() - 1) % PRESETS.len());
    }

    /// Stay on this preset, or go back to changing by itself. Returns
    /// whether it is now held.
    pub fn toggle_hold(&mut self) -> bool {
        self.held = !self.held;
        let text = if self.held {
            format!("{} (held)", self.preset_name())
        } else {
            format!("{} (changing)", self.preset_name())
        };
        self.show_caption(text, 2.0);
        self.held
    }

    /// Show `text` over the picture for `secs`.
    pub fn show_caption(&mut self, text: String, secs: f32) {
        self.caption = Some((text, secs));
    }

    /// The preset in effect now, part-way through a blend or not.
    fn current(&self) -> Preset {
        match self.from {
            Some((from, t)) => blend(&PRESETS[from], &PRESETS[self.preset], t),
            None => PRESETS[self.preset].clone(),
        }
    }

    /// Move the picture on by `dt`, hearing `audio`.
    pub fn advance(&mut self, audio: &Audio, dt: Duration) {
        // A stall must not fling the picture across the screen.
        let dt = dt.as_secs_f32().clamp(0.0, 0.1);
        self.time += dt;
        if let Some((_, left)) = self.caption.as_mut() {
            *left -= dt;
            if *left <= 0.0 {
                self.caption = None;
            }
        }

        let low = (audio.bands.len() / 6).max(1).min(audio.bands.len());
        let bass = if low == 0 {
            0.0
        } else {
            audio.bands[..low].iter().sum::<f32>() / low as f32
        };
        let beat = self.beat.hear(bass, dt);

        self.preset_age += dt;
        if !self.held
            && self.from.is_none()
            && self.preset_age > PRESET_SECS
            && (beat || self.preset_age > PRESET_SECS + PRESET_GRACE_SECS)
        {
            self.next_preset();
        }
        if let Some((_, t)) = self.from.as_mut() {
            *t += dt / BLEND_SECS;
            if *t >= 1.0 {
                self.from = None;
            }
        }

        let preset = self.current();
        self.warp(&preset, dt);
        // During a blend, both presets' waves are drawn, one fading out.
        match self.from {
            Some((from, t)) => {
                self.draw_wave(&PRESETS[from], 1.0 - t, audio);
                self.draw_wave(&PRESETS[self.preset], t, audio);
            }
            None => self.draw_wave(&preset, 1.0, audio),
        }
    }

    /// Draw the last picture back over itself, zoomed, turned and warped.
    fn warp(&mut self, p: &Preset, dt: f32) {
        let (w, h) = (self.width, self.height);
        let aspect = w as f32 / h as f32;
        let frames = dt * 60.0;
        let kick = self.beat.envelope;
        let zoom = (p.zoom + p.beat_zoom * kick).max(0.5).powf(frames);
        let (sin, cos) = ((p.rotation + p.beat_turn * kick) * frames).sin_cos();
        let decay = p.decay.clamp(0.0, 1.0).powf(frames);
        let t = self.time;
        let (drift_x, drift_y) = (
            p.drift * 0.004 * frames * (t * 0.23).sin(),
            p.drift * 0.004 * frames * (t * 0.17).cos(),
        );

        // Where each grid point takes its colour from, in feedback pixels.
        let mut grid = vec![(0.0f32, 0.0f32); (GRID_X + 1) * (GRID_Y + 1)];
        for gy in 0..=GRID_Y {
            for gx in 0..=GRID_X {
                // Centred and the same scale both ways.
                let x = (gx as f32 / GRID_X as f32 * 2.0 - 1.0) * aspect;
                let y = gy as f32 / GRID_Y as f32 * 2.0 - 1.0;
                let r = (x * x + y * y).sqrt();
                let z = zoom.powf(1.0 + p.radial * (r - 0.5));
                let (zx, zy) = (x / z, y / z);
                let (mut sx, mut sy) = (zx * cos + zy * sin, zy * cos - zx * sin);
                sx += p.warp * frames * (sy * p.warp_scale + t * p.warp_speed).sin();
                sy += p.warp * frames * (sx * p.warp_scale * 1.3 + t * p.warp_speed * 0.9).cos();
                sx -= drift_x;
                sy -= drift_y;
                if p.mirror {
                    sx = sx.abs();
                }
                grid[gy * (GRID_X + 1) + gx] = (
                    (sx / aspect + 1.0) * 0.5 * (w - 1) as f32,
                    (sy + 1.0) * 0.5 * (h - 1) as f32,
                );
            }
        }

        let front = &self.front;
        let grid = &grid;
        in_bands(&mut self.back, w, |first_row, band| {
            for (r, row) in band.chunks_mut(w).enumerate() {
                let gyf = (first_row + r) as f32 / (h - 1).max(1) as f32 * GRID_Y as f32;
                let gy = (gyf as usize).min(GRID_Y - 1);
                let fy = gyf - gy as f32;
                for (x, out) in row.iter_mut().enumerate() {
                    let gxf = x as f32 / (w - 1).max(1) as f32 * GRID_X as f32;
                    let gx = (gxf as usize).min(GRID_X - 1);
                    let fx = gxf - gx as f32;
                    let at = |gx: usize, gy: usize| grid[gy * (GRID_X + 1) + gx];
                    let (a, b, c, d) = (
                        at(gx, gy),
                        at(gx + 1, gy),
                        at(gx, gy + 1),
                        at(gx + 1, gy + 1),
                    );
                    let sx = lerp(lerp(a.0, b.0, fx), lerp(c.0, d.0, fx), fy);
                    let sy = lerp(lerp(a.1, b.1, fx), lerp(c.1, d.1, fx), fy);
                    let colour = sample(front, w, h, sx, sy);
                    *out = [colour[0] * decay, colour[1] * decay, colour[2] * decay];
                }
            }
        });
        std::mem::swap(&mut self.front, &mut self.back);
    }

    /// Add `colour` at feedback position `(x, y)`, shared between the four
    /// pixels round it by how near each is. The trace stays smooth, and a
    /// line crossing a pixel adds about one lot of colour to it rather than
    /// several, so it glows instead of burning out to white.
    fn plot(&mut self, x: f32, y: f32, colour: [f32; 3]) {
        let (w, h) = (self.width as i32, self.height as i32);
        let (fx, fy) = (x - 0.5, y - 0.5);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        for (dx, dy, share) in [
            (0, 0, (1.0 - tx) * (1.0 - ty)),
            (1, 0, tx * (1.0 - ty)),
            (0, 1, (1.0 - tx) * ty),
            (1, 1, tx * ty),
        ] {
            let (px, py) = (x0 as i32 + dx, y0 as i32 + dy);
            if px < 0 || py < 0 || px >= w || py >= h {
                continue;
            }
            let pixel = &mut self.front[(py * w + px) as usize];
            for i in 0..3 {
                pixel[i] = (pixel[i] + colour[i] * share).min(1.0);
            }
        }
    }

    fn line(&mut self, from: (f32, f32), to: (f32, f32), colour: [f32; 3]) {
        let steps = (to.0 - from.0)
            .abs()
            .max((to.1 - from.1).abs())
            .ceil()
            .max(1.0) as usize;
        // Very long jumps are a wrap-around, not a line worth drawing.
        if steps > self.width * 2 {
            return;
        }
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            self.plot(lerp(from.0, to.0, t), lerp(from.1, to.1, t), colour);
        }
    }

    /// Draw the music over the picture in `p`'s style, at `weight`.
    fn draw_wave(&mut self, p: &Preset, weight: f32, audio: &Audio) {
        // Silence draws nothing, so a paused picture fades away.
        let loudest = audio.wave.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        if loudest < 1e-4 || weight <= 0.0 || audio.wave.len() < 2 {
            return;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        let aspect = w / h;
        let to_pixel = |x: f32, y: f32| ((x / aspect + 1.0) * 0.5 * w, (1.0 - y) * 0.5 * h);
        let brightness = (0.7 + 0.5 * self.beat.envelope) * weight;
        let hue = self.time * p.hue_speed;
        let colour = |along: f32| {
            let [r, g, b] = hsv(hue + along * 0.35, 0.9, 1.0);
            [r * brightness, g * brightness, b * brightness]
        };
        let wave = audio.wave;
        let n = wave.len();
        let point = |i: usize| wave[i.min(n - 1)].clamp(-1.0, 1.0);

        match p.wave {
            Wave::Line | Wave::MirrorLine => {
                let mirrors: &[f32] = if p.wave == Wave::MirrorLine {
                    &[1.0, -1.0]
                } else {
                    &[1.0]
                };
                for &side in mirrors {
                    let mut last = None;
                    for i in 0..n {
                        let x = (i as f32 / (n - 1) as f32 * 2.0 - 1.0) * aspect * 0.92;
                        let y = point(i) * p.wave_size * side
                            + if side < 0.0 {
                                -0.35
                            } else if mirrors.len() > 1 {
                                0.35
                            } else {
                                0.0
                            };
                        let here = to_pixel(x, y);
                        if let Some(prev) = last {
                            self.line(prev, here, colour(i as f32 / n as f32));
                        }
                        last = Some(here);
                    }
                }
            }
            Wave::Circle => {
                let mut last = None;
                for i in 0..=n {
                    let angle = i as f32 / n as f32 * std::f32::consts::TAU;
                    let r = 0.35 + point(i % n) * p.wave_size * 0.5;
                    let here = to_pixel(r * angle.cos(), r * angle.sin());
                    if let Some(prev) = last {
                        self.line(prev, here, colour(i as f32 / n as f32));
                    }
                    last = Some(here);
                }
            }
            Wave::Dots => {
                let lag = n / 4;
                for i in (0..n).step_by(2) {
                    let x = point(i) * p.wave_size * 1.4;
                    let y = point((i + lag) % n) * p.wave_size * 1.4;
                    let (px, py) = to_pixel(x, y);
                    // A lone dot has no neighbours along a line to add to it.
                    let [r, g, b] = colour(i as f32 / n as f32);
                    self.plot(px, py, [r * 1.8, g * 1.8, b * 1.8]);
                }
            }
            Wave::Spokes => {
                let bands = audio.bands;
                if bands.is_empty() {
                    return;
                }
                let count = bands.len();
                // Round the whole circle, low notes at the top.
                for i in 0..count * 2 {
                    let level =
                        bands[if i < count { i } else { 2 * count - 1 - i }].clamp(0.0, 1.0);
                    let angle = std::f32::consts::FRAC_PI_2
                        + i as f32 / (count * 2) as f32 * std::f32::consts::TAU;
                    let (inner, outer) = (0.15, 0.15 + level * p.wave_size);
                    let from = to_pixel(inner * angle.cos(), inner * angle.sin());
                    let to = to_pixel(outer * angle.cos(), outer * angle.sin());
                    self.line(from, to, colour(i as f32 / (count * 2) as f32));
                }
            }
        }
    }

    /// Smooth the picture up to fill `surface`, with any caption over it.
    pub fn draw(&self, surface: &mut Surface) {
        let (sw, sh) = (surface.width as usize, surface.height as usize);
        if sw == 0 || sh == 0 || surface.pixels.len() < sw * sh {
            return;
        }
        let (w, h) = (self.width, self.height);
        let tone = &self.tone;
        let bytes: Vec<[u32; 3]> = self
            .front
            .iter()
            .map(|c| c.map(|v| tone[(v.clamp(0.0, 1.0) * 1023.0) as usize]))
            .collect();
        // Where each window column and row takes its colour from, as two
        // neighbours and a weight in 256ths.
        let spread = |out: usize, from: usize| -> Vec<(usize, usize, u32)> {
            (0..out)
                .map(|i| {
                    let f = ((i as f32 + 0.5) * from as f32 / out as f32 - 0.5)
                        .clamp(0.0, (from - 1) as f32);
                    let a = f as usize;
                    (a, (a + 1).min(from - 1), ((f - a as f32) * 256.0) as u32)
                })
                .collect()
        };
        let columns = spread(sw, w);
        let rows = spread(sh, h);
        let (bytes, columns, rows) = (&bytes, &columns, &rows);
        in_bands(&mut surface.pixels[..sw * sh], sw, |first_row, band| {
            for (r, out) in band.chunks_mut(sw).enumerate() {
                let (y0, y1, wy) = rows[first_row + r];
                let (top, bottom) = (&bytes[y0 * w..y0 * w + w], &bytes[y1 * w..y1 * w + w]);
                for (x, pixel) in out.iter_mut().enumerate() {
                    let (x0, x1, wx) = columns[x];
                    let mut rgb = [0u32; 3];
                    for (i, channel) in rgb.iter_mut().enumerate() {
                        let upper = top[x0][i] * (256 - wx) + top[x1][i] * wx;
                        let lower = bottom[x0][i] * (256 - wx) + bottom[x1][i] * wx;
                        *channel = (upper * (256 - wy) + lower * wy) >> 16;
                    }
                    *pixel = 0xFF00_0000 | (rgb[0] << 16) | (rgb[1] << 8) | rgb[2];
                }
            }
        });

        if let Some((text, left)) = &self.caption {
            let font = TextFont::embedded();
            let px = (sh as f32 / 28.0).clamp(14.0, 42.0);
            // Fades out over its last half second.
            let level = (left.min(0.5) / 0.5 * 255.0) as u32;
            let ink = 0xFF00_0000 | (level << 16) | (level << 8) | level;
            let whole = PxRect::new(0, 0, sw as i32, sh as i32);
            let x = px;
            let baseline = sh as f32 - px;
            font.draw(surface, text, px, x, baseline, ink, whole);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: Duration = Duration::from_millis(16);

    fn tone(n: usize, amplitude: f32) -> Vec<f32> {
        (0..n)
            .map(|i| (i as f32 * 0.07).sin() * amplitude)
            .collect()
    }

    fn brightness(v: &Visualiser) -> f32 {
        v.front.iter().map(|c| c[0] + c[1] + c[2]).sum::<f32>() / (v.front.len() * 3) as f32
    }

    #[test]
    fn the_feedback_is_about_a_third_of_the_window_within_limits() {
        assert_eq!(Visualiser::internal_size(2560, 1440), (640, 360));
        assert_eq!(Visualiser::internal_size(960, 540), (320, 180));
        assert_eq!(
            Visualiser::internal_size(100, 100),
            (160, 160),
            "never too small to see"
        );
        assert_eq!(
            Visualiser::internal_size(4000, 4000),
            (640, 480),
            "nor too big to draw"
        );
        assert_eq!(
            Visualiser::internal_size(0, 0),
            (160, 160),
            "a zero-sized window is survivable"
        );
    }

    #[test]
    fn the_music_draws_the_picture_and_silence_draws_nothing() {
        let wave = tone(576, 0.8);
        let bands = [0.5f32; 19];
        let mut heard = Visualiser::new(480, 270);
        let mut silent = Visualiser::new(480, 270);
        for _ in 0..10 {
            heard.advance(
                &Audio {
                    wave: &wave,
                    bands: &bands,
                },
                DT,
            );
            silent.advance(
                &Audio {
                    wave: &[0.0; 576],
                    bands: &[0.0; 19],
                },
                DT,
            );
        }
        assert!(
            brightness(&heard) > 0.001,
            "nothing drawn: {}",
            brightness(&heard)
        );
        assert_eq!(brightness(&silent), 0.0);
    }

    #[test]
    fn trails_fade_once_the_music_stops() {
        let wave = tone(576, 0.9);
        let bands = [0.4f32; 19];
        let mut v = Visualiser::new(480, 270);
        v.set_preset_named("Nebula"); // the longest trails of all
        for _ in 0..30 {
            v.advance(
                &Audio {
                    wave: &wave,
                    bands: &bands,
                },
                DT,
            );
        }
        let lit = brightness(&v);
        for _ in 0..300 {
            v.advance(
                &Audio {
                    wave: &[0.0; 576],
                    bands: &[0.0; 19],
                },
                DT,
            );
        }
        assert!(
            brightness(&v) < lit * 0.05,
            "still {} of {lit}",
            brightness(&v)
        );
    }

    #[test]
    fn every_preset_stays_in_range_under_loud_music() {
        let wave = tone(576, 1.0);
        let bands = [1.0f32; 38];
        for preset in PRESETS {
            let mut v = Visualiser::new(480, 270);
            assert!(v.set_preset_named(preset.name));
            for frame in 0..90 {
                // Beats every so often, to exercise the kicks.
                let level = if frame % 20 == 0 { 1.0 } else { 0.1 };
                let bands: Vec<f32> = bands.iter().map(|b| b * level).collect();
                v.advance(
                    &Audio {
                        wave: &wave,
                        bands: &bands,
                    },
                    DT,
                );
            }
            for c in &v.front {
                for &x in c {
                    assert!(
                        x.is_finite() && (0.0..=1.0).contains(&x),
                        "{}: {x}",
                        preset.name
                    );
                }
            }
        }
    }

    #[test]
    fn presets_have_different_names() {
        let mut names: Vec<_> = PRESETS.iter().map(|p| p.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), PRESETS.len());
    }

    #[test]
    fn a_blend_passes_through_the_middle() {
        let (a, b) = (&PRESETS[0], &PRESETS[4]);
        let half = blend(a, b, 0.5);
        assert!((half.zoom - (a.zoom + b.zoom) / 2.0).abs() < 1e-6);
        assert_eq!(blend(a, b, 0.0), *a);
        assert_eq!(blend(a, b, 1.0), *b);
        assert_eq!(blend(a, b, 0.3).wave, a.wave, "the shape switches halfway");
        assert_eq!(blend(a, b, 0.7).wave, b.wave);
    }

    #[test]
    fn presets_change_by_themselves_unless_held() {
        let wave = tone(576, 0.5);
        let run = |held: bool| {
            let mut v = Visualiser::new(320, 180);
            if held {
                v.toggle_hold();
            }
            let first = v.preset_name();
            for _ in 0..(40.0 / 0.05) as usize {
                v.advance(
                    &Audio {
                        wave: &wave,
                        bands: &[0.3; 19],
                    },
                    Duration::from_millis(50),
                );
            }
            v.preset_name() != first
        };
        assert!(run(false), "should have moved on within 40 seconds");
        assert!(!run(true), "held, it should stay");
    }

    #[test]
    fn next_and_previous_move_between_presets() {
        let mut v = Visualiser::new(320, 180);
        let start = v.preset_name();
        v.next_preset();
        assert_ne!(v.preset_name(), start);
        let mut v = Visualiser::new(320, 180);
        v.previous_preset();
        assert_eq!(v.preset_name(), PRESETS[PRESETS.len() - 1].name);
        assert!(v.caption.is_some(), "a change announces the new name");
    }

    #[test]
    fn a_beat_is_a_jump_in_the_bass_not_a_loud_passage() {
        let mut beat = Beat::default();
        let dt = 1.0 / 60.0;
        for _ in 0..120 {
            beat.hear(0.1, dt);
        }
        assert!(beat.hear(0.8, dt), "a sudden jump is a beat");
        assert!(!beat.hear(0.8, dt), "not twice in a row");
        for _ in 0..600 {
            beat.hear(0.8, dt);
        }
        assert!(!beat.hear(0.8, dt), "steady and loud is no longer a beat");
        let mut quiet = Beat::default();
        assert!(!quiet.hear(0.15, dt), "too quiet to count");
    }

    #[test]
    fn it_fills_windows_of_any_shape() {
        let wave = tone(576, 0.8);
        let mut v = Visualiser::new(480, 270);
        for _ in 0..5 {
            v.advance(
                &Audio {
                    wave: &wave,
                    bands: &[0.5; 19],
                },
                DT,
            );
        }
        v.show_caption("Tunnel".into(), 1.0);
        for (w, h) in [(1u32, 1u32), (3, 7), (641, 359), (1920, 1080)] {
            let mut pixels = vec![0u32; (w * h) as usize];
            let mut surface = Surface {
                pixels: &mut pixels,
                width: w,
                height: h,
            };
            v.draw(&mut surface);
            assert!(pixels.iter().all(|p| p >> 24 == 0xFF), "{w}x{h} left gaps");
        }
    }

    #[test]
    fn resizing_changes_the_feedback_only_when_it_must() {
        let mut v = Visualiser::new(960, 540);
        let wave = tone(576, 0.8);
        v.advance(
            &Audio {
                wave: &wave,
                bands: &[0.5; 19],
            },
            DT,
        );
        let lit = brightness(&v);
        v.resize(962, 541); // still 320 across
        assert_eq!(brightness(&v), lit, "kept the picture");
        v.resize(1920, 1080);
        assert_eq!((v.width, v.height), (640, 360));
    }

    #[test]
    fn colours_go_round_the_wheel() {
        assert_eq!(hsv(0.0, 1.0, 1.0), [1.0, 0.0, 0.0]);
        let green = hsv(1.0 / 3.0, 1.0, 1.0);
        assert!(green[1] > 0.99 && green[0] < 0.01);
        assert_eq!(
            hsv(1.0, 1.0, 1.0),
            hsv(0.0, 1.0, 1.0),
            "a full turn comes back"
        );
        assert_eq!(hsv(0.5, 0.0, 0.7), [0.7, 0.7, 0.7], "no saturation is grey");
    }
}
