//! The windows of Timer App: the workspace, the projector and everything drawn in them.

pub mod actions;
pub mod agenda;
pub mod clock;
pub mod dialogs;
pub mod notify;
pub mod projection;
pub mod sidebar;
pub mod stage;
pub mod state;
pub mod theme;
pub mod workspace;

pub use state::TimerState;
pub use workspace::Workspace;

use gpui_kit::App;

/// Set up the toolkit and the shortcuts. Call once, before opening a window.
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    actions::bind_keys(cx);
}
