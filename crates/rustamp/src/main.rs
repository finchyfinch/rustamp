//! RustAmp: a cross-platform Winamp 2 in Rust.

// Release builds are GUI applications, so double-clicking the executable does
// not flash up a console window. Debug builds keep the console, which is where
// the diagnostics go while developing.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod app;
mod config;
mod info;
mod instance;
mod media;
mod menu;
mod shell;
mod tray;

use winit::event_loop::{ControlFlow, EventLoop};

/// Attach to the console that launched us, if there is one.
///
/// A GUI-subsystem process starts with no standard handles, so running it from
/// a terminal would otherwise print nothing at all. Attaching to the parent's
/// console restores that without ever creating a window of our own.
#[cfg(target_os = "windows")]
fn attach_parent_console() {
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    // Fails when there is no parent console — the normal double-click case.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_parent_console() {}

fn main() {
    attach_parent_console();

    // One RustAmp at a time: if one is already running, it takes whatever
    // this copy was started with — files from Explorer, say — and this copy
    // is done.
    let request = instance::Request::from_args(std::env::args_os().skip(1));
    let instance = match instance::claim(&config::Paths::discover().config_dir, &request) {
        instance::Startup::Forwarded => return,
        instance::Startup::Primary(instance) => Some(instance),
        instance::Startup::Alone => None,
    };

    let event_loop = match EventLoop::new() {
        Ok(loop_) => loop_,
        Err(e) => {
            eprintln!("rustamp: could not start the event loop: {e}");
            std::process::exit(1);
        }
    };
    event_loop.set_control_flow(ControlFlow::Wait);

    let mut app = app::App::new();
    // Files on the command line are opened once the windows exist.
    app.start_with(request, instance);

    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("rustamp: {e}");
        std::process::exit(1);
    }
}
