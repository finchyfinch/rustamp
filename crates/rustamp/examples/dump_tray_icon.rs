//! Write the generated tray icon to PPM files, so the artwork can be checked
//! without hunting for it in a notification area.
//!
//! Each size is composited over a light and a dark background, because a tray
//! icon has to read on either kind of panel.
//!
//!     cargo run -p rustamp --example dump_tray_icon -- target/shots

// Only the icon generator is used here, so the rest of the module is dead
// code in this compilation unit; it is exercised by the player itself.
#[allow(dead_code)]
#[path = "../src/tray.rs"]
mod tray;

use std::io::Write;

fn main() -> std::io::Result<()> {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/shots".into());
    std::fs::create_dir_all(&out)?;

    for size in [16u32, 22, 32, 64, 128] {
        let rgba = tray::icon_rgba(size);
        for (name, bg) in [("light", [235u8, 235, 235]), ("dark", [32u8, 32, 32])] {
            let mut buf = Vec::new();
            write!(buf, "P6\n{size} {size}\n255\n")?;
            for px in rgba.as_chunks::<4>().0 {
                let a = px[3] as u32;
                for channel in 0..3 {
                    let v = (px[channel] as u32 * a + bg[channel] as u32 * (255 - a)) / 255;
                    buf.push(v as u8);
                }
            }
            std::fs::write(format!("{out}/tray-{size}-{name}.ppm"), buf)?;
        }
    }
    println!("wrote tray icon renders to {out}");
    Ok(())
}
