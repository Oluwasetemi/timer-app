//! Everything that can be done from the keyboard or a menu, and the keys that do it.

use gpui_kit::{Action, App, KeyBinding, KeyBindingContextPredicate};

gpui_kit::actions!(
    timer,
    [
        ToggleTimer,
        StopTimer,
        ResetTimer,
        RestartTimer,
        NextSlot,
        FlipDirection,
        NewSlot,
        EditSlot,
        DeleteSlot,
        MoveSlotUp,
        MoveSlotDown,
        SelectPreviousSlot,
        SelectNextSlot,
        SaveAgenda,
        ClearSlots,
        CopyChapters,
        ExportChaptersText,
        ExportChaptersWebVtt,
        ToggleFullScreen,
        LeaveFullScreen,
        ToggleProjection,
        Connect,
        ToggleTheme,
        ShowShortcuts,
        ShowAbout,
        CheckForUpdates,
    ]
);

/// The key context of the main window and the projector. Dialogs sit outside it, so typing a
/// title never starts a timer.
pub const CONTEXT: &str = "TimerApp";

/// A binding in which `secondary` means Command on macOS and Control elsewhere. `KeyBinding::new`
/// cannot resolve that, as it does not know the system it is on.
pub fn key(keys: &str, action: impl Action, context: Option<&str>, cx: &App) -> KeyBinding {
    let context = context.map(|c| {
        KeyBindingContextPredicate::parse(c)
            .expect("key contexts are valid")
            .into()
    });
    KeyBinding::load(keys, Box::new(action), context, false, None, cx)
        .expect("built-in shortcuts are valid")
}

pub fn bind_keys(cx: &mut App) {
    let c = Some(CONTEXT);
    let keys = [
        key("space", ToggleTimer, c, cx),
        key("secondary-.", StopTimer, c, cx),
        key("secondary-r", ResetTimer, c, cx),
        key("secondary-shift-r", RestartTimer, c, cx),
        key("secondary-right", NextSlot, c, cx),
        key("secondary-d", FlipDirection, c, cx),
        key("secondary-n", NewSlot, c, cx),
        key("secondary-e", EditSlot, c, cx),
        key("secondary-backspace", DeleteSlot, c, cx),
        key("alt-up", MoveSlotUp, c, cx),
        key("alt-down", MoveSlotDown, c, cx),
        key("up", SelectPreviousSlot, c, cx),
        key("down", SelectNextSlot, c, cx),
        key("secondary-s", SaveAgenda, c, cx),
        key("secondary-shift-c", CopyChapters, c, cx),
        key("secondary-shift-e", ExportChaptersText, c, cx),
        key("secondary-shift-f", ToggleFullScreen, c, cx),
        key("escape", LeaveFullScreen, c, cx),
        key("secondary-shift-p", ToggleProjection, c, cx),
        key("secondary-k", Connect, c, cx),
        key("secondary-shift-l", ToggleTheme, c, cx),
        key("secondary-/", ShowShortcuts, c, cx),
    ];
    cx.bind_keys(keys);
}

type Shortcut = (&'static str, Box<dyn Action>);

/// The shortcuts list, grouped as it is shown.
pub fn shortcuts() -> Vec<(&'static str, Vec<Shortcut>)> {
    vec![
        (
            "Timer",
            vec![
                ("Start, pause or continue", Box::new(ToggleTimer)),
                ("Stop", Box::new(StopTimer)),
                ("Reset to full time", Box::new(ResetTimer)),
                ("Restart", Box::new(RestartTimer)),
                ("Start the next slot", Box::new(NextSlot)),
                ("Switch between down and up", Box::new(FlipDirection)),
            ],
        ),
        (
            "Time slots",
            vec![
                ("New time slot", Box::new(NewSlot)),
                ("Edit", Box::new(EditSlot)),
                ("Delete", Box::new(DeleteSlot)),
                ("Select the one above", Box::new(SelectPreviousSlot)),
                ("Select the one below", Box::new(SelectNextSlot)),
                ("Move up", Box::new(MoveSlotUp)),
                ("Move down", Box::new(MoveSlotDown)),
            ],
        ),
        (
            "Agenda",
            vec![
                ("Save as an agenda", Box::new(SaveAgenda)),
                ("Copy chapters", Box::new(CopyChapters)),
                ("Export chapters", Box::new(ExportChaptersText)),
            ],
        ),
        (
            "Window",
            vec![
                ("Full screen", Box::new(ToggleFullScreen)),
                ("Projector window", Box::new(ToggleProjection)),
                ("Connect a phone", Box::new(Connect)),
                ("Light or dark", Box::new(ToggleTheme)),
                ("This list", Box::new(ShowShortcuts)),
            ],
        ),
    ]
}
