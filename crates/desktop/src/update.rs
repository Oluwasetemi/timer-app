//! Updates from the latest GitHub release: checked on launch and from the menu, installed only
//! when asked, and never while a timer is running or paused.

use std::{sync::Arc, time::Duration};

use cargo_packager_updater::{
    Config, Update, UpdaterBuilder, WindowsConfig, WindowsUpdateInstallMode, semver::Version,
};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Entity, Window,
    component::{
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        notification::Notification,
    },
};
use timer_core::Phase;
use timer_ui::TimerState;

/// The release workflow attaches this to every release, so it always describes the newest one.
/// `TIMER_APP_UPDATE_ENDPOINT`, read at build time, points a test build somewhere else; whatever
/// it finds must still carry a valid signature.
const ENDPOINT: &str = match option_env!("TIMER_APP_UPDATE_ENDPOINT") {
    Some(endpoint) => endpoint,
    None => "https://github.com/Oluwasetemi/timer-app/releases/latest/download/latest.json",
};

/// Updates are signed in CI with the matching private key; anything else is refused.
const PUBLIC_KEY: &str = include_str!("../update-key.pub");

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Only installed release builds update themselves. `TIMER_APP_NO_UPDATES` turns it off.
fn enabled() -> bool {
    !cfg!(debug_assertions) && std::env::var_os("TIMER_APP_NO_UPDATES").is_none()
}

/// Look for a newer release. `asked` is a check from the menu, which always says what it found;
/// the one on launch speaks only when there is an update.
pub fn check(window: AnyWindowHandle, state: Entity<TimerState>, asked: bool, cx: &mut App) {
    if !enabled() {
        if asked {
            say(
                window,
                Notification::info("This copy of Timer App does not update itself."),
                cx,
            );
        }
        return;
    }
    let found = cx.background_spawn(async { find() });
    cx.spawn(async move |cx| {
        let found = found.await;
        cx.update(|cx| match found {
            Ok(Some(update)) => offer(window, state, Arc::new(update), cx),
            Ok(None) if asked => say(
                window,
                Notification::success(format!("Timer App {VERSION} is the latest version.")),
                cx,
            ),
            Err(err) if asked => say(
                window,
                Notification::error(format!("Could not check for updates: {err}.")).autohide(false),
                cx,
            ),
            _ => {}
        })
    })
    .detach();
}

fn find() -> cargo_packager_updater::Result<Option<Update>> {
    let config = Config {
        endpoints: vec![ENDPOINT.parse().expect("the endpoint is a valid URL")],
        pubkey: PUBLIC_KEY.trim().into(),
        // A progress bar and no questions; the setup reopens the app when it is done.
        windows: Some(WindowsConfig {
            installer_args: None,
            install_mode: Some(WindowsUpdateInstallMode::Passive),
        }),
    };
    let current: Version = VERSION.parse().expect("the crate version is semver");
    UpdaterBuilder::new(current, config)
        .timeout(Duration::from_secs(60))
        .build()?
        .check()
}

fn offer(window: AnyWindowHandle, state: Entity<TimerState>, update: Arc<Update>, cx: &mut App) {
    let text = format!(
        "Timer App {} is available. You have {VERSION}.",
        update.version
    );
    let note = Notification::info(text).action(move |_, _, _| {
        let (state, update) = (state.clone(), update.clone());
        Button::new("install-update")
            .primary()
            .label("Install and restart")
            .on_click(move |_, window, cx| install(&state, update.clone(), window, cx))
    });
    say(window, note, cx);
}

fn install(state: &Entity<TimerState>, update: Arc<Update>, window: &mut Window, cx: &mut App) {
    // Restarting would cut a talk short, and a paused one is still under way.
    let mid_talk = state
        .read(cx)
        .session()
        .slots
        .iter()
        .any(|slot| matches!(slot.phase, Phase::Running { .. } | Phase::Paused { .. }));
    if mid_talk {
        window.push_notification(
            Notification::warning("Stop the timer first: updating restarts Timer App."),
            cx,
        );
        return;
    }
    window.push_notification(
        Notification::info(format!(
            "Downloading Timer App {}. It restarts when it is ready.",
            update.version
        )),
        cx,
    );
    let handle = window.window_handle();
    // On Windows this starts the setup and quits; the setup opens the new version.
    let installed = cx.background_spawn(async move { update.download_and_install() });
    cx.spawn(async move |cx| {
        let installed = installed.await;
        cx.update(|cx| match installed {
            Ok(()) => cx.restart(),
            Err(err) => say(
                handle,
                Notification::error(format!("The update could not be installed: {err}."))
                    .autohide(false),
                cx,
            ),
        })
    })
    .detach();
}

fn say(window: AnyWindowHandle, note: Notification, cx: &mut App) {
    window
        .update(cx, |_, window, cx| window.push_notification(note, cx))
        .ok();
}
