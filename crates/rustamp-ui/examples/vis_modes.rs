//! Render every visualiser mode and style into one PPM contact sheet, so the
//! look can be checked without running the player.
//!
//!     cargo run -p rustamp-ui --example vis_modes -- assets/skins/base-2.91.wsz out/

use std::io::Write;
use std::path::Path;

use rustamp_skin::Skin;
use rustamp_ui::canvas::{Canvas, Rect};
use rustamp_ui::draw;
use rustamp_ui::view::{
    BarStyle, ScopeStyle, SpectrumPalette, VisFrame, VisKind, VisStyle,
};

const W: u32 = 76;
const H: u32 = 16;
/// Space around each tile in the contact sheet.
const PAD: u32 = 4;

/// A plausible spectrum: loud at the bottom end, tailing off upwards.
fn bars(count: usize) -> (Vec<f32>, Vec<f32>) {
    let bars: Vec<f32> = (0..count)
        .map(|i| {
            let t = i as f32 / count as f32;
            ((1.0 - t).powf(1.4) * 0.85 + 0.08 + (i % 3) as f32 * 0.05).min(1.0)
        })
        .collect();
    let peaks = bars.iter().map(|b| (b + 0.12).min(1.0)).collect();
    (bars, peaks)
}

/// A couple of cycles of a decaying sine, which shows up scope styles well.
fn wave() -> Vec<f32> {
    (0..576)
        .map(|i| {
            let t = i as f32 / 576.0;
            (t * std::f32::consts::TAU * 3.0).sin() * (1.0 - t * 0.6)
        })
        .collect()
}

fn tile(skin: &Skin, kind: VisKind, style: VisStyle) -> Canvas {
    let count = style.bars.bar_count(W);
    let (bar_values, peak_values) = bars(count);
    let frame = VisFrame {
        kind,
        style,
        bars: bar_values,
        peaks: peak_values,
        wave: wave(),
        level_left: 0.82,
        level_right: 0.55,
        peak_left: 0.93,
        peak_right: 0.71,
    };
    let mut canvas = Canvas::new(W, H);
    canvas.clear(0xFF00_0000);
    draw::visualizer(&mut canvas, skin, &frame, Rect::new(0, 0, W, H));
    canvas
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let skin_path = args
        .next()
        .unwrap_or_else(|| "assets/skins/base-2.91.wsz".to_string());
    let out_dir = args.next().unwrap_or_else(|| "target/shots".to_string());
    let skin = Skin::load(Path::new(&skin_path))
        .unwrap_or_else(|e| panic!("could not load {skin_path}: {e}"));

    let classic = VisStyle::classic();
    let variants: Vec<(&str, VisKind, VisStyle)> = vec![
        ("analyzer wide normal", VisKind::Spectrum, classic),
        (
            "analyzer wide fire",
            VisKind::Spectrum,
            VisStyle {
                palette: SpectrumPalette::Fire,
                ..classic
            },
        ),
        (
            "analyzer wide lines",
            VisKind::Spectrum,
            VisStyle {
                palette: SpectrumPalette::Lines,
                ..classic
            },
        ),
        (
            "analyzer thin normal",
            VisKind::Spectrum,
            VisStyle {
                bars: BarStyle::Thin,
                ..classic
            },
        ),
        (
            "analyzer thin fire",
            VisKind::Spectrum,
            VisStyle {
                bars: BarStyle::Thin,
                palette: SpectrumPalette::Fire,
                ..classic
            },
        ),
        (
            "analyzer no peaks",
            VisKind::Spectrum,
            VisStyle {
                peaks: false,
                ..classic
            },
        ),
        (
            "scope dot",
            VisKind::Oscilloscope,
            VisStyle {
                scope: ScopeStyle::Dot,
                ..classic
            },
        ),
        ("scope line", VisKind::Oscilloscope, classic),
        (
            "scope solid",
            VisKind::Oscilloscope,
            VisStyle {
                scope: ScopeStyle::Solid,
                ..classic
            },
        ),
        ("vu meter", VisKind::VuMeter, classic),
    ];

    let columns = 2u32;
    let rows = (variants.len() as u32).div_ceil(columns);
    let sheet_w = columns * (W + PAD) + PAD;
    let sheet_h = rows * (H + PAD) + PAD;
    let mut sheet = Canvas::new(sheet_w, sheet_h);
    sheet.clear(0xFF30_3030);

    for (i, (name, kind, style)) in variants.iter().enumerate() {
        let canvas = tile(&skin, *kind, *style);
        let cx = (i as u32 % columns) * (W + PAD) + PAD;
        let cy = (i as u32 / columns) * (H + PAD) + PAD;
        for y in 0..H {
            for x in 0..W {
                let px = canvas.pixel(x, y);
                sheet.pixels[((cy + y) * sheet_w + cx + x) as usize] = px;
            }
        }
        println!("{:>2}. {name}", i + 1);
    }

    std::fs::create_dir_all(&out_dir)?;
    let path = format!("{out_dir}/vis-modes.ppm");
    let mut out = Vec::new();
    write!(out, "P6\n{sheet_w} {sheet_h}\n255\n")?;
    for px in &sheet.pixels {
        out.push((px >> 16) as u8);
        out.push((px >> 8) as u8);
        out.push(*px as u8);
    }
    std::fs::write(&path, out)?;
    println!("wrote {path}");
    Ok(())
}
