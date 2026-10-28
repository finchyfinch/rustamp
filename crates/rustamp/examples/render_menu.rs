//! Render the options menu to a PPM, so its text can be checked without
//! clicking through the running player.
//!
//!     cargo run -p rustamp --example render_menu -- assets/skins/base-2.91.wsz target/shots

#[allow(dead_code)]
#[path = "../src/config.rs"]
mod config;
#[allow(dead_code)]
#[path = "../src/menu.rs"]
mod menu;

use std::io::Write;
use std::path::Path;

use menu::{Item, Menu, MenuId};
use rustamp_skin::Skin;
use rustamp_ui::canvas::Canvas;

fn options_menu() -> Menu {
    Menu::new(
        MenuId::Options,
        vec![
            Item::submenu("Playback", MenuId::Playback),
            Item::separator(),
            Item::new("Open files...", menu::Action::OpenFiles),
            Item::new("Open folder...", menu::Action::OpenFolder),
            Item::separator(),
            Item::submenu("Playback device", MenuId::PlaybackDevice),
            Item::submenu("Media folders", MenuId::MediaFolders),
            Item::submenu("Skins", MenuId::Skins),
            Item::submenu("Visualization", MenuId::Visualization),
            Item::separator(),
            Item::new("Equalizer", menu::Action::ToggleEqualizer).checked(true),
            Item::new("Playlist editor", menu::Action::TogglePlaylist),
            Item::new("Always on top", menu::Action::ToggleAlwaysOnTop),
            Item::new("Show tray icon", menu::Action::ToggleTray).checked(true),
            // Greyed out, to show the disabled rendering.
            Item::new("Minimise to tray", menu::Action::ToggleMinimizeToTray).enabled(false),
            Item::separator(),
            Item::new("About RustAmp", menu::Action::About),
            Item::new("Exit", menu::Action::Exit),
        ],
    )
}

fn write_ppm(path: &str, canvas: &Canvas) -> std::io::Result<()> {
    let mut out = Vec::new();
    write!(out, "P6\n{} {}\n255\n", canvas.width, canvas.height)?;
    for px in &canvas.pixels {
        out.push((px >> 16) as u8);
        out.push((px >> 8) as u8);
        out.push(*px as u8);
    }
    std::fs::write(path, out)
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let skin_path = args
        .next()
        .unwrap_or_else(|| "assets/skins/base-2.91.wsz".to_string());
    let out_dir = args.next().unwrap_or_else(|| "target/shots".to_string());
    std::fs::create_dir_all(&out_dir)?;

    let skin = Skin::load(Path::new(&skin_path))
        .unwrap_or_else(|e| panic!("could not load {skin_path}: {e}"));
    let stem = Path::new(&skin_path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "skin".into());

    let m = options_menu();
    let (w, h) = m.size();
    // Render twice: nothing hovered, and with a row highlighted.
    for (name, hovered) in [("menu", None), ("menu-hover", Some(6usize))] {
        let mut canvas = Canvas::new(w, h);
        m.draw(&mut canvas, &skin, hovered);
        write_ppm(&format!("{out_dir}/{stem}-{name}.ppm"), &canvas)?;
    }
    println!("wrote {out_dir}/{stem}-menu.ppm ({w}x{h})");
    Ok(())
}
