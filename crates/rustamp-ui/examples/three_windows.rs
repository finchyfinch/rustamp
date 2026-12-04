//! Diagnostic: open three SkinWindows and fill each with a solid colour.
//!
//! If any window stays black, the problem is in the window/surface plumbing
//! rather than in the renderer.
//!
//!     cargo run -p rustamp-ui --example three_windows

use rustamp_ui::canvas::Rect;
use rustamp_ui::window::{SkinWindow, Windowing};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::WindowId;

#[derive(Default)]
struct Demo {
    windowing: Windowing,
    windows: Vec<(SkinWindow, u32)>,
    frames: u32,
}

impl ApplicationHandler for Demo {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if !self.windows.is_empty() {
            return;
        }
        for (i, colour) in [0xFFFF_0000u32, 0xFF00_FF00, 0xFF00_00FF]
            .into_iter()
            .enumerate()
        {
            match self.windowing.create(
                event_loop,
                &format!("window {i}"),
                275,
                116,
                Some((200, 120 + (i as i32) * 130)),
                false,
            ) {
                Ok(w) => {
                    println!("created window {i}: id {:?}", w.id());
                    self.windows.push((w, colour));
                }
                Err(e) => println!("window {i} FAILED: {e}"),
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => {
                if !self.windows.iter().any(|(w, _)| w.id() == id) {
                    println!("redraw for an unknown window {id:?}");
                }
                for (window, colour) in self.windows.iter_mut() {
                    if window.id() != id {
                        continue;
                    }
                    window.canvas.clear(*colour);
                    // A white stripe makes it obvious the canvas is ours.
                    window
                        .canvas
                        .fill_rect(Rect::new(10, 10, 60, 20), 0xFFFF_FFFF);
                    window.present();
                    let size = window.window().inner_size();
                    println!(
                        "presented {:?}: logical {:?} scale {} inner {}x{}",
                        id,
                        window.logical_size(),
                        window.scale(),
                        size.width,
                        size.height
                    );
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.frames += 1;
        // Redraw a few times, then quit so this can run unattended.
        if self.frames == 1 {
            println!("windows alive: {}", self.windows.len());
            for (w, _) in &self.windows {
                let s = w.window().inner_size();
                println!(
                    "  {:?} visible-request done, inner {}x{}, outer {:?}",
                    w.id(),
                    s.width,
                    s.height,
                    w.window().outer_position()
                );
            }
        }
        if self.frames > 60 {
            event_loop.exit();
            return;
        }
        // Draw and present every window directly from the loop, rather than
        // going through request_redraw / RedrawRequested.
        for (window, colour) in self.windows.iter_mut() {
            window.canvas.clear(*colour);
            window
                .canvas
                .fill_rect(Rect::new(10, 10, 60, 20), 0xFFFF_FFFF);
            window.present();
            println!("presented {:?}", window.id());
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(
            std::time::Instant::now() + std::time::Duration::from_millis(50),
        ));
    }
}

fn main() {
    let event_loop = EventLoop::new().expect("event loop");
    let mut demo = Demo::default();
    let _ = event_loop.run_app(&mut demo);
}
