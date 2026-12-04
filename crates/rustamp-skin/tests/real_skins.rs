//! Load the real `.wsz` files shipped in `assets/skins` and check that the
//! sheets come out at the sizes the sprite atlas assumes. These archives
//! between them exercise RLE8-compressed sheets, 4- and 8-bit palettes, and
//! skins that simply omit the optional sheets.

use std::path::{Path, PathBuf};

use rustamp_skin::{Sheet, Skin};

fn skins_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/skins")
}

fn load(name: &str) -> Skin {
    let path = skins_dir().join(name);
    Skin::load(&path).unwrap_or_else(|e| panic!("failed to load {}: {e}", path.display()))
}

#[test]
fn base_skin_sheets_match_the_sprite_atlas() {
    let skin = load("base-2.91.wsz");
    // Every sprite in the atlas is addressed inside these bounds.
    for (sheet, w, h) in [
        (Sheet::Main, 275, 116),
        (Sheet::Cbuttons, 136, 36),
        (Sheet::Titlebar, 344, 87),
        (Sheet::Shufrep, 92, 85),
        (Sheet::Posbar, 307, 10),
        (Sheet::Volume, 68, 433),
        (Sheet::Balance, 68, 433),
        (Sheet::Monoster, 58, 24),
        (Sheet::Playpaus, 42, 9),
        (Sheet::Numbers, 99, 13),
        (Sheet::Text, 155, 74),
        (Sheet::Eqmain, 275, 315),
        (Sheet::EqEx, 275, 82),
        (Sheet::Pledit, 280, 186),
    ] {
        let img = skin
            .sheet(sheet)
            .unwrap_or_else(|| panic!("base skin is missing {sheet:?}"));
        assert_eq!(
            (img.width, img.height),
            (w, h),
            "{sheet:?} decoded at the wrong size"
        );
    }
}

#[test]
fn rle_compressed_sheets_decode_to_real_pixels() {
    // BALANCE, TEXT and GEN in the base skin are BI_RLE8; a decoder that
    // silently gave up would leave them fully transparent.
    let skin = load("base-2.91.wsz");
    for sheet in [Sheet::Balance, Sheet::Text, Sheet::Gen] {
        let img = skin.sheet(sheet).expect("sheet present");
        let opaque = img.pixels.iter().filter(|p| *p >> 24 == 0xFF).count();
        assert!(
            opaque > img.pixels.len() / 2,
            "{sheet:?} decoded mostly empty ({opaque}/{} opaque)",
            img.pixels.len()
        );
    }
}

#[test]
fn base_skin_declares_the_stock_playlist_and_vis_colours() {
    let skin = load("base-2.91.wsz");
    assert_eq!(skin.playlist.normal, rustamp_skin::Rgb(0x00, 0xFF, 0x00));
    assert_eq!(skin.playlist.current, rustamp_skin::Rgb(0xFF, 0xFF, 0xFF));
    assert_eq!(
        skin.playlist.selected_bg,
        rustamp_skin::Rgb(0x00, 0x00, 0xC6)
    );
    assert_eq!(skin.vis.spectrum(0), rustamp_skin::Rgb(239, 49, 16));
}

#[test]
fn third_party_skins_load_and_get_completed_from_the_base() {
    let base = load("base-2.91.wsz");
    for name in [
        "Green-Dimension-V2.wsz",
        "TopazAmp1-2.wsz",
        "XMMS-Turquoise.wsz",
    ] {
        let mut skin = load(name);
        skin.complete_from(&base);
        for sheet in [
            Sheet::Main,
            Sheet::Cbuttons,
            Sheet::Titlebar,
            Sheet::Text,
            Sheet::Numbers,
            Sheet::Eqmain,
            Sheet::Pledit,
        ] {
            assert!(skin.has_sheet(sheet), "{name} still lacks {sheet:?}");
        }
        let main = skin.sheet(Sheet::Main).unwrap();
        assert!(
            main.width >= 275 && main.height >= 116,
            "{name}: MAIN.BMP is {}x{}, too small to cover the window",
            main.width,
            main.height
        );
    }
}

#[test]
fn a_non_skin_archive_is_rejected_rather_than_loaded_empty() {
    // A zip with one irrelevant file: valid archive, no skin bitmaps.
    let mut buf = Vec::new();
    {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        w.start_file::<_, ()>("readme.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut w, b"not a skin").unwrap();
        w.finish().unwrap();
    }
    assert!(Skin::from_archive(&buf, "junk".into()).is_err());
}
