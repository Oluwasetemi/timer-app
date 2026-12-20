# Timer App: agent instructions

A native presentation timer in Rust and GPUI, through `gpui-kit` 1.0 (official `gpui` 0.3
and `gpui-component` underneath, Lucide icons from `assets::AllAssets`).

## Layout

```text
crates/core/      no GPUI: everything here is plain data and tested without a window
  slot.rs         one time slot: its plan, phase, clock face, warnings
  agenda.rs       the slots of a session and the commands that act on them
  chapters.rs     chapters as text or WebVTT, from recorded or planned times
  store.rs        one JSON file, written atomically
  share.rs        the page and API that phones use over Wi-Fi
crates/ui/
  state.rs        `TimerState`: the only place anything changes
  actions.rs      every action, its key, and the shortcuts list
  theme.rs        `Tokens`, pushed into the kit's theme by `apply`
  clock.rs        the split-flap clock, painted on a canvas
  workspace.rs    the main window; sidebar, stage and agenda are its panes
  projection.rs   the audience's view, in full screen and on a projector
  dialogs.rs      slot, agenda, connect, shortcuts, confirm
crates/desktop/   main.rs: menus, window, quitting; installer settings in Cargo.toml
```

## Commands

`just dev`, `just check`, `just test`, `just lint`, `just package`.

Set `TIMER_APP_DATA_DIR` to run against a scratch folder instead of your own timers.

## Rules

- Use `gpui-kit` components (`Button`, `Input`, `Sidebar`, `Dialog`, `Form`, `Empty`,
  `Progress`, `StatusBar`…). Paint by hand only what the kit has no component for: the clock and
  the QR code.
- Time is never counted. A running slot stores when it started, and every face is worked out from
  `now()`, so sleep, lag and restarts cannot make it drift.
- Change state through `TimerState`, which saves, redraws, and tells phones.
- The projector and phones act on `on_air()`, the slot they show. The main window acts on the
  selected slot.
- Colours come from `theme::tokens`. Red means a warning or time up, and nothing else. On a
  surface that can turn red, use `stage::housing_button`.
- Bind keys with `actions::key`. `KeyBinding::new` panics on `secondary-`.
- A clamped line needs `.line_clamp(n)` and `.text_ellipsis()`; without the second, GPUI clips
  centred text in the middle.
- `cx.show_system_notification` only works on macOS from the packaged app.
