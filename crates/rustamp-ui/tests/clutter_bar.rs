//! The clutterbar — the column of letters left of the display — lights a
//! letter while its option is on. These tests use the real base skin, so a
//! wrong sprite coordinate shows up as the wrong pixels rather than passing.

use std::path::{Path, PathBuf};

use rustamp_skin::{sprites, Skin, Sprite};
use rustamp_ui::canvas::{Canvas, Rect};
use rustamp_ui::draw;
use rustamp_ui::layout::{main as L, WINDOW_H, WINDOW_W};
use rustamp_ui::view::MainView;

fn base_skin() -> Skin {
    let path: PathBuf =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/skins/base-2.91.wsz");
    Skin::load(&path).expect("the base skin should load")
}

fn render(skin: &Skin, view: &MainView) -> Canvas {
    let mut canvas = Canvas::new(WINDOW_W, WINDOW_H);
    draw::main_window(&mut canvas, skin, view);
    canvas
}

/// Every pixel that differs between two renders.
fn differences(a: &Canvas, b: &Canvas) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for y in 0..WINDOW_H {
        for x in 0..WINDOW_W {
            if a.pixel(x, y) != b.pixel(x, y) {
                out.push((x, y));
            }
        }
    }
    out
}

fn inside(rect: Rect, (x, y): (u32, u32)) -> bool {
    rect.contains(x as i32, y as i32)
}

/// The pixels of `sprite` exactly as the skin stores them.
fn sprite_pixels(skin: &Skin, sprite: Sprite) -> Canvas {
    let mut canvas = Canvas::new(sprite.w, sprite.h);
    canvas.blit(skin, sprite, 0, 0);
    canvas
}

fn assert_region_shows(canvas: &Canvas, rect: Rect, expected: &Canvas) {
    for y in 0..rect.h {
        for x in 0..rect.w {
            assert_eq!(
                canvas.pixel(rect.x as u32 + x, rect.y as u32 + y),
                expected.pixel(x, y),
                "pixel ({x}, {y}) of {rect:?}"
            );
        }
    }
}

#[test]
fn double_size_lights_the_d_and_nothing_else() {
    let skin = base_skin();
    let off = render(&skin, &MainView::default());
    let on = render(
        &skin,
        &MainView {
            double_size: true,
            ..Default::default()
        },
    );

    let changed = differences(&off, &on);
    assert!(!changed.is_empty(), "the D looked the same lit and unlit");
    for p in &changed {
        assert!(inside(L::CLUTTER_D, *p), "{p:?} changed, outside the D");
    }
    assert_region_shows(
        &on,
        L::CLUTTER_D,
        &sprite_pixels(&skin, sprites::CLUTTER_D_DOWN),
    );
}

#[test]
fn always_on_top_lights_the_a_and_nothing_else() {
    let skin = base_skin();
    let off = render(&skin, &MainView::default());
    let on = render(
        &skin,
        &MainView {
            always_on_top: true,
            ..Default::default()
        },
    );

    let changed = differences(&off, &on);
    assert!(!changed.is_empty(), "the A looked the same lit and unlit");
    for p in &changed {
        assert!(inside(L::CLUTTER_A, *p), "{p:?} changed, outside the A");
    }
    assert_region_shows(
        &on,
        L::CLUTTER_A,
        &sprite_pixels(&skin, sprites::CLUTTER_A_DOWN),
    );
}

#[test]
fn each_lit_letter_is_the_same_size_as_the_space_it_fills() {
    for (sprite, rect) in [
        (sprites::CLUTTER_O_DOWN, L::CLUTTER_O),
        (sprites::CLUTTER_A_DOWN, L::CLUTTER_A),
        (sprites::CLUTTER_I_DOWN, L::CLUTTER_I),
        (sprites::CLUTTER_D_DOWN, L::CLUTTER_D),
        (sprites::CLUTTER_V_DOWN, L::CLUTTER_V),
    ] {
        assert_eq!((sprite.w, sprite.h), (rect.w, rect.h), "{rect:?}");
    }
}
