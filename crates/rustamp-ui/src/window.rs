//! A borderless, pixel-scaled window.
//!
//! Each of the player's windows is undecorated — the skin draws its own title
//! bar — and is sized to a whole-number multiple of the classic layout. On a
//! 200% display the main window is 550x232 physical pixels showing a 275x116
//! image at 2x, so it stays the same apparent size as the original while
//! remaining perfectly crisp.
//!
//! On top of that sits Winamp's *Double Size* mode, a zoom the user chooses:
//! the same 275x116 image drawn at twice the display's scale, for screens
//! where the original size is simply too small to use.

use std::num::NonZeroU32;
use std::sync::Arc;

use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes, WindowId, WindowLevel};

use crate::canvas::{Canvas, Rect};
use crate::text::Surface;

/// How much to magnify the skin. Fractional display scales are rounded to the
/// nearest whole number, because a 1.5x nearest-neighbour blit would make
/// every other pixel row twice as tall.
pub fn scale_for(scale_factor: f64) -> u32 {
    // Round half up, and never go below 1.
    (scale_factor + 0.5).floor().max(1.0).min(8.0) as u32
}

/// The largest zoom the user can ask for on top of the display scale.
pub const MAX_ZOOM: u32 = 4;

/// The whole-number scale a window draws at, given the display's scale
/// factor and the user's zoom.
///
/// The zoom multiplies the display factor *before* rounding, so Double Size
/// is twice the original's apparent size rather than twice whatever the
/// rounding happened to give. On a 150% display that is 3x — exactly twice
/// the 1.5x the original would have been — where doubling the rounded 2x
/// would jump to 4x.
pub fn effective_scale(scale_factor: f64, zoom: u32) -> u32 {
    scale_for(scale_factor * zoom.clamp(1, MAX_ZOOM) as f64)
}

pub struct SkinWindow {
    window: Arc<Window>,
    surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
    pub canvas: Canvas,
    /// The display's scale factor, as last reported.
    scale_factor: f64,
    /// The user's zoom on top of it.
    zoom: u32,
    scale: u32,
    /// Logical (skin-space) size.
    logical: (u32, u32),
}

#[derive(Debug)]
pub enum WindowError {
    Create(String),
    Surface(String),
}

impl std::fmt::Display for WindowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WindowError::Create(e) => write!(f, "could not create a window: {e}"),
            WindowError::Surface(e) => write!(f, "could not create a drawing surface: {e}"),
        }
    }
}

impl std::error::Error for WindowError {}

/// Creates the player's windows, all sharing one drawing context.
///
/// softbuffer wants a single `Context` per display connection; giving each
/// window its own leaves every surface but the most recent one presenting
/// nothing, so the extra windows come up black. The context borrows the first
/// window created, which is why the main window is created first and lives for
/// the whole session.
#[derive(Default)]
pub struct Windowing {
    context: Option<softbuffer::Context<Arc<Window>>>,
    icon: Option<winit::window::Icon>,
    /// Zoom applied to every window created from here on.
    zoom: u32,
}

impl Windowing {
    pub fn new() -> Windowing {
        Windowing {
            context: None,
            icon: None,
            zoom: 1,
        }
    }

    /// Set the zoom new windows are created at. Windows that already exist
    /// are changed with [`SkinWindow::set_zoom`].
    pub fn set_zoom(&mut self, zoom: u32) {
        self.zoom = zoom.clamp(1, MAX_ZOOM);
    }

    /// Set the icon every window created from here on will carry.
    ///
    /// This is what the taskbar, Alt-Tab and the window list show; the skin
    /// draws the title bar itself, so there is nowhere in the window for it.
    /// Bad pixel data is ignored rather than fatal — a missing icon is a
    /// cosmetic problem, not a reason to fail to start.
    pub fn set_icon(&mut self, rgba: Vec<u8>, width: u32, height: u32) {
        self.icon = winit::window::Icon::from_rgba(rgba, width, height).ok();
    }

    /// Create an undecorated window `width` x `height` skin pixels in size.
    pub fn create(
        &mut self,
        event_loop: &ActiveEventLoop,
        title: &str,
        width: u32,
        height: u32,
        position: Option<(i32, i32)>,
        always_on_top: bool,
    ) -> Result<SkinWindow, WindowError> {
        let mut attributes = WindowAttributes::default()
            .with_title(title)
            .with_decorations(false)
            .with_resizable(false)
            .with_inner_size(PhysicalSize::new(width, height));
        if let Some((x, y)) = position {
            attributes = attributes.with_position(PhysicalPosition::new(x, y));
        }
        if always_on_top {
            attributes = attributes.with_window_level(WindowLevel::AlwaysOnTop);
        }
        if let Some(icon) = self.icon.clone() {
            attributes = attributes.with_window_icon(Some(icon.clone()));
            // winit's `window_icon` only sets the small icon on Windows, which
            // is the title bar's. The taskbar button and Alt-Tab use the big
            // one, so it has to be set separately.
            #[cfg(target_os = "windows")]
            {
                use winit::platform::windows::WindowAttributesExtWindows;
                attributes = attributes.with_taskbar_icon(Some(icon));
            }
        }

        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .map_err(|e| WindowError::Create(e.to_string()))?,
        );
        if self.context.is_none() {
            self.context = Some(
                softbuffer::Context::new(window.clone())
                    .map_err(|e| WindowError::Surface(e.to_string()))?,
            );
        }
        let context = self.context.as_ref().expect("just created");
        let surface = softbuffer::Surface::new(context, window.clone())
            .map_err(|e| WindowError::Surface(e.to_string()))?;

        let scale_factor = window.scale_factor();
        let zoom = self.zoom.max(1);
        let mut this = SkinWindow {
            window,
            surface,
            canvas: Canvas::new(width, height),
            scale_factor,
            zoom,
            scale: effective_scale(scale_factor, zoom),
            logical: (width, height),
        };
        this.apply_size();
        Ok(this)
    }
}

impl Windowing {
    /// Create an ordinary, resizable window `width` x `height` physical
    /// pixels in size, drawn at full size — for the visualiser, which is not
    /// a skin and has no fixed shape.
    pub fn create_free(
        &mut self,
        event_loop: &ActiveEventLoop,
        title: &str,
        width: u32,
        height: u32,
        position: Option<(i32, i32)>,
    ) -> Result<FreeWindow, WindowError> {
        let mut attributes = WindowAttributes::default()
            .with_title(title)
            .with_inner_size(PhysicalSize::new(width, height))
            .with_min_inner_size(PhysicalSize::new(200, 120));
        if let Some((x, y)) = position {
            attributes = attributes.with_position(PhysicalPosition::new(x, y));
        }
        if let Some(icon) = self.icon.clone() {
            attributes = attributes.with_window_icon(Some(icon.clone()));
            #[cfg(target_os = "windows")]
            {
                use winit::platform::windows::WindowAttributesExtWindows;
                attributes = attributes.with_taskbar_icon(Some(icon));
            }
        }
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .map_err(|e| WindowError::Create(e.to_string()))?,
        );
        if self.context.is_none() {
            self.context = Some(
                softbuffer::Context::new(window.clone())
                    .map_err(|e| WindowError::Surface(e.to_string()))?,
            );
        }
        let context = self.context.as_ref().expect("just created");
        let surface = softbuffer::Surface::new(context, window.clone())
            .map_err(|e| WindowError::Surface(e.to_string()))?;
        Ok(FreeWindow { window, surface })
    }
}

/// A plain resizable window, drawn at whatever size it is.
pub struct FreeWindow {
    window: Arc<Window>,
    surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
}

impl FreeWindow {
    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub fn window(&self) -> &Arc<Window> {
        &self.window
    }

    /// The drawable size, in physical pixels.
    pub fn size(&self) -> (u32, u32) {
        let size = self.window.inner_size();
        (size.width, size.height)
    }

    pub fn is_fullscreen(&self) -> bool {
        self.window.fullscreen().is_some()
    }

    /// Fill the screen the window is on, or go back to a window.
    pub fn toggle_fullscreen(&self) {
        let fullscreen = if self.is_fullscreen() {
            None
        } else {
            Some(winit::window::Fullscreen::Borderless(None))
        };
        self.window.set_fullscreen(fullscreen);
    }

    /// Position and size to remember between runs; `None` in full screen,
    /// where they mean nothing.
    pub fn placement(&self) -> Option<(i32, i32, u32, u32)> {
        if self.is_fullscreen() {
            return None;
        }
        let position = self.window.outer_position().ok()?;
        let (width, height) = self.size();
        Some((position.x, position.y, width, height))
    }

    pub fn set_visible(&self, visible: bool) {
        self.window.set_visible(visible);
    }

    /// Draw the whole window with `draw`, and show it.
    pub fn present_with(&mut self, draw: impl FnOnce(&mut Surface)) {
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return;
        };
        if self.surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buffer) = self.surface.buffer_mut() else {
            return;
        };
        draw(&mut Surface {
            pixels: &mut buffer[..],
            width: size.width,
            height: size.height,
        });
        let _ = buffer.present();
    }
}

impl SkinWindow {
    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub fn window(&self) -> &Arc<Window> {
        &self.window
    }

    pub fn scale(&self) -> u32 {
        self.scale
    }

    pub fn logical_size(&self) -> (u32, u32) {
        self.logical
    }

    /// Change the skin-space size, e.g. when the playlist is resized or a
    /// window is collapsed to its title bar.
    pub fn set_logical_size(&mut self, width: u32, height: u32) {
        if self.logical == (width, height) {
            return;
        }
        self.logical = (width, height);
        self.canvas.resize(width, height);
        self.apply_size();
    }

    /// React to the window moving to a display with a different scale.
    pub fn set_scale_factor(&mut self, scale_factor: f64) {
        self.scale_factor = scale_factor;
        self.rescale();
    }

    /// Change the user's zoom, e.g. for Double Size.
    pub fn set_zoom(&mut self, zoom: u32) {
        self.zoom = zoom.clamp(1, MAX_ZOOM);
        self.rescale();
    }

    fn rescale(&mut self) {
        let scale = effective_scale(self.scale_factor, self.zoom);
        if scale == self.scale {
            return;
        }
        self.scale = scale;
        self.apply_size();
    }

    /// The size the window should be on screen, in physical pixels.
    pub fn physical_size(&self) -> PhysicalSize<u32> {
        PhysicalSize::new(self.logical.0 * self.scale, self.logical.1 * self.scale)
    }

    fn apply_size(&mut self) {
        // The request may be refused by the window manager; the next redraw
        // uses whatever size we actually got.
        let _ = self.window.request_inner_size(self.physical_size());
    }

    /// The window's position and skin-space size, for snapping.
    pub fn frame(&self) -> Rect {
        let position = self
            .window
            .outer_position()
            .unwrap_or(PhysicalPosition::new(0, 0));
        Rect::new(
            position.x,
            position.y,
            self.logical.0 * self.scale,
            self.logical.1 * self.scale,
        )
    }

    pub fn set_position(&self, x: i32, y: i32) {
        self.window.set_outer_position(PhysicalPosition::new(x, y));
    }

    /// Convert a physical cursor position to skin-space coordinates.
    pub fn to_skin_space(&self, position: PhysicalPosition<f64>) -> (i32, i32) {
        let scale = self.scale.max(1) as f64;
        ((position.x / scale) as i32, (position.y / scale) as i32)
    }

    pub fn set_visible(&self, visible: bool) {
        self.window.set_visible(visible);
    }

    pub fn minimize(&self) {
        self.window.set_minimized(true);
    }

    /// Scale the canvas into the window surface and show it.
    ///
    /// Call this directly from the event loop. Deliberately there is no
    /// `request_redraw` wrapper: on Windows a paint request is a low-priority
    /// message, and re-issuing one every loop iteration across several windows
    /// starves all but one of them, so the rest never repaint at all.
    pub fn present(&mut self) {
        self.present_with(|_, _| {});
    }

    /// [`present`](Self::present), first handing the scaled-up surface to
    /// `overlay` along with the scale it was drawn at, for anything that
    /// should be drawn at the screen's own resolution rather than magnified:
    /// text in a real font.
    pub fn present_with(&mut self, overlay: impl FnOnce(&mut Surface, u32)) {
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return; // a minimised window can report a zero-sized surface
        };
        if self.surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buffer) = self.surface.buffer_mut() else {
            return;
        };
        // The window manager may have given us a size that is not exactly
        // logical * scale; draw at the largest whole scale that fits so the
        // image stays crisp rather than stretching.
        let fit = (size.width / self.logical.0.max(1))
            .min(size.height / self.logical.1.max(1))
            .max(1);
        let scale = if fit == self.scale && size.width == self.logical.0 * self.scale {
            self.canvas.scale_into(&mut buffer, self.scale);
            self.scale
        } else {
            buffer.fill(0xFF00_0000);
            blit_scaled(&self.canvas, &mut buffer, size.width, size.height, fit);
            fit
        };
        overlay(
            &mut Surface {
                pixels: &mut buffer[..],
                width: size.width,
                height: size.height,
            },
            scale,
        );
        let _ = buffer.present();
    }
}

/// Draw `canvas` at `scale` into a surface of `dst_w` x `dst_h`, clipping
/// anything that does not fit.
fn blit_scaled(canvas: &Canvas, dst: &mut [u32], dst_w: u32, dst_h: u32, scale: u32) {
    let scale = scale.max(1);
    for y in 0..canvas.height {
        for sy in 0..scale {
            let dy = y * scale + sy;
            if dy >= dst_h {
                return;
            }
            let row = (dy * dst_w) as usize;
            for x in 0..canvas.width {
                let px = canvas.pixels[(y * canvas.width + x) as usize];
                for sx in 0..scale {
                    let dx = x * scale + sx;
                    if dx >= dst_w {
                        break;
                    }
                    dst[row + dx as usize] = px;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_scale_rounds_fractional_display_scales() {
        assert_eq!(scale_for(1.0), 1);
        assert_eq!(scale_for(1.25), 1);
        assert_eq!(scale_for(1.5), 2, "half rounds up");
        assert_eq!(scale_for(1.75), 2);
        assert_eq!(scale_for(2.0), 2);
        assert_eq!(scale_for(2.5), 3);
        assert_eq!(scale_for(3.0), 3);
    }

    #[test]
    fn scale_never_drops_below_one() {
        assert_eq!(scale_for(0.0), 1);
        assert_eq!(scale_for(0.5), 1);
        assert_eq!(scale_for(-2.0), 1);
    }

    #[test]
    fn scale_is_capped_so_a_bogus_factor_cannot_allocate_wildly() {
        assert_eq!(scale_for(1000.0), 8);
    }

    #[test]
    fn double_size_is_twice_the_originals_apparent_size() {
        assert_eq!(effective_scale(1.0, 2), 2, "a 100% display");
        assert_eq!(effective_scale(1.25, 2), 3, "2.5x rounds half up");
        assert_eq!(effective_scale(1.5, 2), 3, "not 2x doubled to 4x");
        assert_eq!(effective_scale(1.75, 2), 4, "3.5x rounds half up");
        assert_eq!(effective_scale(2.0, 2), 4);
    }

    #[test]
    fn double_size_is_always_bigger_than_normal() {
        for factor in [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5, 3.0] {
            assert!(
                effective_scale(factor, 2) > effective_scale(factor, 1),
                "at {factor}x Double Size did not grow the window"
            );
        }
    }

    #[test]
    fn no_zoom_leaves_the_display_scale_alone() {
        for factor in [1.0, 1.25, 1.5, 2.0, 3.0] {
            assert_eq!(effective_scale(factor, 1), scale_for(factor));
        }
    }

    #[test]
    fn a_nonsense_zoom_is_clamped() {
        assert_eq!(effective_scale(1.0, 0), 1, "zero is treated as no zoom");
        assert_eq!(effective_scale(1.0, 100), MAX_ZOOM);
    }

    #[test]
    fn scaled_blit_replicates_pixels_and_clips_to_the_surface() {
        let mut canvas = Canvas::new(2, 2);
        canvas.pixels[0] = 0xFFFF_0000;
        canvas.pixels[3] = 0xFF00_00FF;
        let (w, h) = (4u32, 4u32);
        let mut dst = vec![0u32; (w * h) as usize];
        blit_scaled(&canvas, &mut dst, w, h, 2);
        assert_eq!(dst[0], 0xFFFF_0000);
        assert_eq!(dst[1], 0xFFFF_0000);
        assert_eq!(dst[(1 * w) as usize], 0xFFFF_0000);
        assert_eq!(dst[(3 * w + 3) as usize], 0xFF00_00FF);
    }

    #[test]
    fn scaled_blit_stops_at_a_surface_smaller_than_the_scaled_canvas() {
        let canvas = Canvas::new(4, 4);
        let mut dst = vec![0u32; 4];
        // Would need 64 pixels at 2x; must not run off the end.
        blit_scaled(&canvas, &mut dst, 2, 2, 2);
    }
}
