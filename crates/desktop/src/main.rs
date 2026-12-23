//! Timer App: menus, the window, and quitting.

// No console window beside the app in Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui_kit::{
    App, AppContext as _, Bounds, Menu, MenuItem, OsAction, QuitMode, WindowBounds, WindowOptions,
    component::{TitleBar, input},
    px, size,
};
use timer_core::store::Store;
use timer_ui::{TimerState, Workspace, actions as timer};

mod update;

gpui_kit::actions!(timer_app, [Quit]);

const APP_NAME: &str = "Timer App";

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            timer_ui::init(cx);
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.bind_keys([timer::key("secondary-q", Quit, None, cx)]);
            cx.set_menus(menus());
            open_main_window(cx);
            cx.activate(true);
        });
}

fn menus() -> Vec<Menu> {
    vec![
        Menu::new(APP_NAME).items([
            MenuItem::action("About Timer App", timer::ShowAbout),
            MenuItem::action("Check for Updates…", timer::CheckForUpdates),
            MenuItem::separator(),
            MenuItem::action("Connect a Phone…", timer::Connect),
            MenuItem::separator(),
            MenuItem::action("Quit Timer App", Quit),
        ]),
        Menu::new("Slot").items([
            MenuItem::action("New Time Slot…", timer::NewSlot),
            MenuItem::action("Edit…", timer::EditSlot),
            MenuItem::action("Delete", timer::DeleteSlot),
            MenuItem::separator(),
            MenuItem::action("Move Up", timer::MoveSlotUp),
            MenuItem::action("Move Down", timer::MoveSlotDown),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", input::Undo, OsAction::Undo),
            MenuItem::os_action("Redo", input::Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", input::Cut, OsAction::Cut),
            MenuItem::os_action("Copy", input::Copy, OsAction::Copy),
            MenuItem::os_action("Paste", input::Paste, OsAction::Paste),
            MenuItem::os_action("Select All", input::SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("Timer").items([
            MenuItem::action("Start or Pause", timer::ToggleTimer),
            MenuItem::action("Stop", timer::StopTimer),
            MenuItem::action("Reset", timer::ResetTimer),
            MenuItem::action("Restart", timer::RestartTimer),
            MenuItem::action("Start Next Slot", timer::NextSlot),
            MenuItem::separator(),
            MenuItem::action("Switch Direction", timer::FlipDirection),
        ]),
        Menu::new("Agenda").items([
            MenuItem::action("Save as an Agenda…", timer::SaveAgenda),
            MenuItem::separator(),
            MenuItem::action("Copy Chapters", timer::CopyChapters),
            MenuItem::action("Save Chapters as Text…", timer::ExportChaptersText),
            MenuItem::action("Save Chapters as WebVTT…", timer::ExportChaptersWebVtt),
            MenuItem::separator(),
            MenuItem::action("Clear All Slots…", timer::ClearSlots),
        ]),
        Menu::new("View").items([
            MenuItem::action("Full Screen Timer", timer::ToggleFullScreen),
            MenuItem::action("Projector Window", timer::ToggleProjection),
            MenuItem::action("Light or Dark", timer::ToggleTheme),
            MenuItem::separator(),
            MenuItem::action("Keyboard Shortcuts", timer::ShowShortcuts),
        ]),
    ]
}

fn open_main_window(cx: &mut App) {
    let state = cx.new(|cx| TimerState::new(Store::open(), cx));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1180.), px(740.)),
            cx,
        ))),
        window_min_size: Some(size(px(940.), px(600.))),
        app_id: Some("com.oluwasetemi.timer-app".into()),
        ..TitleBar::window_options()
    };
    let window = gpui_kit::open_window(options, cx, {
        let state = state.clone();
        move |window, cx| {
            window.set_window_title(APP_NAME);
            // `cx.activate` brings the app forward on macOS but does nothing on Windows, where the
            // window opened behind whatever was in front. Asking the window itself works on both.
            window.activate_window();
            // The projector shows this window's timer, so it goes when this window does.
            window.on_window_should_close(cx, |_, cx| {
                cx.quit();
                true
            });
            cx.new(|cx| Workspace::new(state, window, cx))
        }
    });
    cx.spawn(async move |cx| match window.await {
        // Updates are offered in the window, so they wait for it.
        Ok((window, _)) => cx.update(|cx| {
            cx.on_action({
                let state = state.clone();
                move |_: &timer::CheckForUpdates, cx| update::check(window, state.clone(), true, cx)
            });
            update::check(window, state, false, cx);
        }),
        // Without a window (usually no usable graphics driver) the app would run unseen forever.
        Err(err) => {
            eprintln!("{APP_NAME} could not open its window: {err:#}");
            std::process::exit(1);
        }
    })
    .detach();
}
