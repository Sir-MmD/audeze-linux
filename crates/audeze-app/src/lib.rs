//! Audeze Linux: the interface in `ui/`, driven by `maxwell-core`.

mod autostart;
mod controller;
mod date;
pub mod install;
pub mod instance;
mod journal;
mod online;
mod settings;
mod tray;

pub mod ui {
    slint::include_modules!();
}

pub use controller::{Controller, Options};

/// Shows the window, unless it should start hidden, and returns once the user quits.
pub fn run(options: Options) -> Result<(), slint::PlatformError> {
    let hidden = options.hidden;
    let controller = Controller::start(options)?;
    // Slint has no place for this until the first window exists.
    slint::set_xdg_app_id("audeze-app")?;
    if !hidden {
        controller.show();
    }
    slint::run_event_loop_until_quit()
}
