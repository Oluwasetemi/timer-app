//! Updates from the latest GitHub release: checked on launch and from the menu, downloaded only
//! when asked, with its progress shown, and restarted into only when asked and no timer is
//! running or paused.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use cargo_packager_updater::{
    Config, Update, UpdaterBuilder, WindowsConfig, WindowsUpdateInstallMode, semver::Version,
};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _,
    Render, Styled as _, Window,
    component::{
        ActiveTheme as _, StyledExt as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        notification::Notification,
        progress::Progress,
        v_flex,
    },
    div,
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
    if BUSY.load(Ordering::SeqCst) {
        if asked {
            say(
                window,
                Notification::info("The update is already downloading or ready to restart."),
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

/// The notice offering an update, and the one following its download.
struct Offer;

fn offer(window: AnyWindowHandle, state: Entity<TimerState>, update: Arc<Update>, cx: &mut App) {
    let text = format!(
        "Timer App {} is available. You have {VERSION}.",
        update.version
    );
    let note = Notification::info(text)
        .id::<Offer>()
        .action(move |_, _, _| {
            let (state, update) = (state.clone(), update.clone());
            Button::new("install-update")
                .primary()
                .label("Download update")
                .on_click(move |_, window, cx| {
                    window.remove_notification::<Offer>(cx);
                    download(window.window_handle(), state.clone(), update.clone(), cx);
                })
        });
    say(window, note, cx);
}

/// Set from the first download until the app restarts, so a second check does not start another.
static BUSY: AtomicBool = AtomicBool::new(false);

/// On Windows installing runs the setup and quits at once, so it waits for Restart. Elsewhere the
/// new version replaces the old one on disk straight away, and opens whenever the app next starts.
const INSTALL_ON_RESTART: bool = cfg!(windows);

enum Stage {
    Downloading {
        received: u64,
        total: Option<u64>,
    },
    /// Downloaded and checked. On Windows it holds the setup, still to be run.
    Ready(Option<Vec<u8>>),
    Failed(String),
}

/// The download's notice: its progress, then a way to restart.
struct Download {
    update: Arc<Update>,
    state: Entity<TimerState>,
    stage: Stage,
}

fn download(window: AnyWindowHandle, state: Entity<TimerState>, update: Arc<Update>, cx: &mut App) {
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let view = cx.new(|_| Download {
        update: update.clone(),
        state,
        stage: Stage::Downloading {
            received: 0,
            total: None,
        },
    });
    show(window, &view, cx);
    // Written by the download's thread, read here a few times a second.
    let received = Arc::new(AtomicU64::new(0));
    let total = Arc::new(AtomicU64::new(0));
    let fetched = cx.background_spawn({
        let (received, total) = (received.clone(), total.clone());
        async move {
            let bytes = update.download_extended(
                |chunk, length| {
                    received.fetch_add(chunk as u64, Ordering::Relaxed);
                    total.store(length.unwrap_or(0), Ordering::Relaxed);
                },
                || {},
            )?;
            if INSTALL_ON_RESTART {
                Ok(Some(bytes))
            } else {
                update.install(bytes).map(|()| None)
            }
        }
    });
    let ticking = cx.spawn({
        let view = view.downgrade();
        async move |cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let stage = Stage::Downloading {
                    received: received.load(Ordering::Relaxed),
                    total: Some(total.load(Ordering::Relaxed)).filter(|&t| t > 0),
                };
                let shown = view.update(cx, |view, cx| {
                    view.stage = stage;
                    cx.notify();
                });
                if shown.is_err() {
                    break;
                }
            }
        }
    });
    cx.spawn(async move |cx| {
        let fetched: cargo_packager_updater::Result<Option<Vec<u8>>> = fetched.await;
        drop(ticking);
        cx.update(|cx| {
            view.update(cx, |view, cx| {
                view.stage = match fetched {
                    Ok(setup) => Stage::Ready(setup),
                    Err(err) => {
                        BUSY.store(false, Ordering::SeqCst);
                        Stage::Failed(err.to_string())
                    }
                };
                cx.notify();
            });
            // Shown again, in case it was closed while downloading.
            show(window, &view, cx);
        })
    })
    .detach();
}

fn show(window: AnyWindowHandle, view: &Entity<Download>, cx: &mut App) {
    let view = view.clone();
    window
        .update(cx, |_, window, cx| {
            window.remove_notification::<Download>(cx);
            window.push_notification(
                Notification::new()
                    .id::<Download>()
                    .autohide(false)
                    .content(move |_, _, _| view.clone().into_any_element()),
                cx,
            );
        })
        .ok();
}

impl Download {
    fn restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Restarting would cut a talk short, and a paused one is still under way.
        let mid_talk = self
            .state
            .read(cx)
            .session()
            .slots
            .iter()
            .any(|slot| matches!(slot.phase, Phase::Running { .. } | Phase::Paused { .. }));
        if mid_talk {
            window.push_notification(
                Notification::warning("Stop the timer first: restarting closes Timer App."),
                cx,
            );
            return;
        }
        let Stage::Ready(setup) = &mut self.stage else {
            return;
        };
        let Some(setup) = setup.take() else {
            cx.restart();
            return;
        };
        // Runs the setup and quits; the setup opens the new version when it is done.
        let update = self.update.clone();
        let installed = cx.background_spawn(async move { update.install(setup) });
        cx.spawn_in(window, async move |view, cx| {
            if let Err(err) = installed.await {
                view.update(cx, |view, cx| {
                    BUSY.store(false, Ordering::SeqCst);
                    view.stage = Stage::Failed(err.to_string());
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1_000_000.)
}

impl Render for Download {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let version = &self.update.version;
        let quiet = cx.theme().muted_foreground;
        let body = v_flex().gap_2().w_full();
        match &self.stage {
            Stage::Downloading { received, total } => {
                let (value, amount) = match total {
                    Some(total) => (
                        *received as f32 / *total as f32 * 100.,
                        format!("{} of {} MB", megabytes(*received), megabytes(*total)),
                    ),
                    None => (0., format!("{} MB", megabytes(*received))),
                };
                body.child(
                    div()
                        .font_semibold()
                        .child(format!("Downloading Timer App {version}")),
                )
                .child(
                    Progress::new("update-progress")
                        .value(value)
                        .loading(total.is_none())
                        .accessibility_label("Update download"),
                )
                .child(div().text_sm().text_color(quiet).child(amount))
            }
            Stage::Ready(_) => body
                .child(
                    div()
                        .font_semibold()
                        .child(format!("Timer App {version} is ready")),
                )
                .child(div().text_color(quiet).child(if INSTALL_ON_RESTART {
                    "Restart to install it. Your timers are kept."
                } else {
                    "Restart to use it, or it opens next time. Your timers are kept."
                }))
                .child(
                    h_flex().justify_end().child(
                        Button::new("restart-to-update")
                            .primary()
                            .label("Restart")
                            .on_click(cx.listener(|this, _, window, cx| this.restart(window, cx))),
                    ),
                ),
            Stage::Failed(err) => body
                .child(
                    div()
                        .font_semibold()
                        .child("The update could not be installed"),
                )
                .child(
                    div()
                        .text_color(quiet)
                        .child(format!("{err}. Try again from Check for Updates.")),
                ),
        }
    }
}

fn say(window: AnyWindowHandle, note: Notification, cx: &mut App) {
    window
        .update(cx, |_, window, cx| window.push_notification(note, cx))
        .ok();
}
