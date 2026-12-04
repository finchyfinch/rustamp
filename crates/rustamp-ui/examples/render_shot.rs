//! Render the three windows from a skin to PPM files, without opening a
//! window or touching an audio device.
//!
//! This is how the renderer is checked against the reference composites in
//! `reference/screenshots`.
//!
//!     cargo run -p rustamp-ui --example render_shot -- assets/skins/base-2.91.wsz out/
//!
//! Add `--rebrand` to show the base skin the way the player shows its built-in
//! copy, with RUSTAMP in the title bars.

use std::io::Write;
use std::path::Path;
use std::time::Duration;

use rustamp_skin::Skin;
use rustamp_ui::canvas::Canvas;
use rustamp_ui::layout::{PlaylistLayout, WINDOW_H, WINDOW_W};
use rustamp_ui::view::{
    EqView, MainView, PlaylistRow, PlaylistView, Transport, VisFrame, VisKind, BARS,
};
use rustamp_ui::{draw, layout};

fn write_ppm(path: &Path, canvas: &Canvas) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut out = Vec::with_capacity((canvas.width * canvas.height * 3 + 32) as usize);
    write!(out, "P6\n{} {}\n255\n", canvas.width, canvas.height)?;
    for px in &canvas.pixels {
        out.push((px >> 16) as u8);
        out.push((px >> 8) as u8);
        out.push(*px as u8);
    }
    std::fs::write(path, out)
}

fn demo_vis() -> VisFrame {
    let mut vis = VisFrame {
        kind: VisKind::Spectrum,
        ..Default::default()
    };
    // A plausible-looking spectrum so the analyser is visible in the shot.
    vis.bars = (0..BARS)
        .map(|i| (1.0 - i as f32 / BARS as f32).powf(1.6) * 0.9 + 0.05)
        .collect();
    vis.peaks = vis.bars.iter().map(|b| (b + 0.12).min(1.0)).collect();
    vis
}

fn main() -> std::io::Result<()> {
    let rebrand = std::env::args().any(|a| a == "--rebrand");
    let mut args = std::env::args().skip(1).filter(|a| a != "--rebrand");
    let skin_path = args
        .next()
        .unwrap_or_else(|| "assets/skins/base-2.91.wsz".to_string());
    let out_dir = args.next().unwrap_or_else(|| "target/shots".to_string());
    let out_dir = Path::new(&out_dir);

    let mut skin = Skin::load(Path::new(&skin_path))
        .unwrap_or_else(|e| panic!("could not load {skin_path}: {e}"));
    if rebrand {
        rustamp_skin::rebrand::rebrand(&mut skin);
    }
    let stem = Path::new(&skin_path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "skin".into());

    // --- main window
    let main_view = MainView {
        transport: Transport::Playing,
        position: Duration::from_secs(260),
        duration: Some(Duration::from_secs(600)),
        title: "1. DJ Mike Llama - Llama Whippin' Intro".into(),
        kbps: Some(128),
        khz: Some(44),
        stereo: true,
        volume: 0.74,
        balance: 0,
        shuffle: true,
        repeat: false,
        eq_open: true,
        playlist_open: true,
        vis: demo_vis(),
        ..Default::default()
    };
    let mut canvas = Canvas::new(WINDOW_W, WINDOW_H);
    draw::main_window(&mut canvas, &skin, &main_view);
    write_ppm(&out_dir.join(format!("{stem}-main.ppm")), &canvas)?;

    // --- main window, shaded
    let mut shade = Canvas::new(WINDOW_W, layout::SHADE_H);
    draw::main_window_shade(&mut shade, &skin, &main_view);
    write_ppm(&out_dir.join(format!("{stem}-main-shade.ppm")), &shade)?;

    // --- equalizer
    let eq_view = EqView {
        enabled: true,
        preamp_db: 2.0,
        bands_db: [0.0, 3.0, 6.0, 4.0, 0.0, -2.0, -4.0, -1.0, 3.0, 6.0],
        ..Default::default()
    };
    let mut canvas = Canvas::new(WINDOW_W, WINDOW_H);
    draw::eq_window(&mut canvas, &skin, &eq_view);
    write_ppm(&out_dir.join(format!("{stem}-equalizer.ppm")), &canvas)?;

    // --- playlist
    let entries = [
        ("DJ Mike Llama - Llama Whippin' Intro", "0:05"),
        ("Diablo Swing Orchestra - Heroines", "5:22"),
        ("Eclectek - We Are Going To Eclecfunk Your Ass", "3:10"),
        ("Auto-Pilot - Seventeen", "3:34"),
        ("Muha - Thin Ice", "3:39"),
        ("Bracket - Hey Mister", "2:44"),
    ];
    let pl_layout = PlaylistLayout::default();
    let pl_view = PlaylistView {
        active: true,
        name: "Default".into(),
        rows: entries
            .iter()
            .enumerate()
            .map(|(i, (title, duration))| PlaylistRow {
                title: (*title).into(),
                duration: (*duration).into(),
                selected: i == 2,
                playing: i == 0,
            })
            .collect(),
        scroll: 0,
        total_time: "18:34".into(),
        vis: demo_vis(),
        ..Default::default()
    };
    let mut canvas = Canvas::new(pl_layout.width, pl_layout.height);
    draw::playlist_window(&mut canvas, &skin, pl_layout, &pl_view);
    write_ppm(&out_dir.join(format!("{stem}-playlist.ppm")), &canvas)?;

    // --- the three stacked, the way they open by default
    let mut stack = Canvas::new(WINDOW_W, WINDOW_H * 2 + pl_layout.height);
    let mut part = Canvas::new(WINDOW_W, WINDOW_H);
    draw::main_window(&mut part, &skin, &main_view);
    blit_canvas(&mut stack, &part, 0, 0);
    draw::eq_window(&mut part, &skin, &eq_view);
    blit_canvas(&mut stack, &part, 0, WINDOW_H as i32);
    let mut pl = Canvas::new(pl_layout.width, pl_layout.height);
    draw::playlist_window(&mut pl, &skin, pl_layout, &pl_view);
    blit_canvas(&mut stack, &pl, 0, (WINDOW_H * 2) as i32);
    write_ppm(&out_dir.join(format!("{stem}-stack.ppm")), &stack)?;

    println!("wrote {stem} shots to {}", out_dir.display());
    Ok(())
}

fn blit_canvas(dst: &mut Canvas, src: &Canvas, dx: i32, dy: i32) {
    for y in 0..src.height {
        for x in 0..src.width {
            let ty = dy + y as i32;
            let tx = dx + x as i32;
            if ty < 0 || tx < 0 || ty as u32 >= dst.height || tx as u32 >= dst.width {
                continue;
            }
            dst.pixels[(ty as u32 * dst.width + tx as u32) as usize] =
                src.pixels[(y * src.width + x) as usize];
        }
    }
}
