//! Desktop notifications.

use gpui_kit::{App, SystemNotification};

/// Tell the desktop a slot's time is up. macOS shows these only for the packaged app, not for
/// one started with `cargo run`.
pub fn time_up(title: &str, cx: &App) {
    cx.show_system_notification(SystemNotification {
        tag: "time-up".into(),
        title: "Time is up".into(),
        body: title.to_string().into(),
        actions: Vec::new(),
    });
}
