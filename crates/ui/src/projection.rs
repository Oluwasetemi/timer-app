//! What the audience sees: one clock, one name, as large as the screen allows. Used both for the
//! main window in full screen and for a separate window on a projector.

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, TaskExt as _,
    Window, WindowBounds, WindowOptions,
    component::{StyledExt as _, v_flex},
    div, px, relative, size,
};
use timer_core::{Command, Phase, Slot, now};

use crate::{
    actions::{
        CONTEXT, LeaveFullScreen, NextSlot, ResetTimer, RestartTimer, StopTimer, ToggleProjection,
        ToggleTimer,
    },
    clock::FlipClock,
    stage::{face, housing_button, phase_word, track},
    state::TimerState,
    theme,
};

/// The audience's view of whatever is on air.
pub struct Screen {
    state: Entity<TimerState>,
    clock: Entity<FlipClock>,
}

impl Screen {
    pub fn new(state: Entity<TimerState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Self {
            state,
            clock: cx.new(|_| FlipClock::new(theme::dark())),
        }
    }
}

impl Render for Screen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let slot = self.state.read(cx).session().on_air().cloned();
        let alarm = slot.as_ref().is_some_and(|s| s.is_alarm(now()));
        let tokens = theme::dark().alarmed(alarm);
        let text = slot.as_ref().map_or_else(|| "00:00".into(), face);
        self.clock
            .update(cx, |clock, cx| clock.show(text, tokens, cx));

        let view = window.viewport_size();
        let unit = f32::from(view.width.min(view.height * 1.6)) / 100.;
        let title = slot
            .as_ref()
            .map_or("No time slot yet".to_string(), |s| s.plan.title.clone());
        let status = slot.as_ref().and_then(audience_status);

        div()
            .id("screen")
            .group("screen")
            .relative()
            .size_full()
            .bg(tokens.housing)
            .text_color(tokens.ink)
            .child(
                v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap(px(unit * 3.))
                    .p(px(unit * 5.))
                    .child(div().w_full().h(relative(0.58)).child(self.clock.clone()))
                    .child(
                        v_flex()
                            .w_full()
                            .text_center()
                            .gap(px(unit * 0.8))
                            .child(
                                div()
                                    .w_full()
                                    .text_size(px(unit * 4.6))
                                    .line_height(relative(1.15))
                                    .font_semibold()
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .child(title),
                            )
                            .child(
                                // Keeps its place when empty, so pausing moves nothing.
                                div()
                                    .h(px(unit * 3.2))
                                    .text_size(px(unit * 2.6))
                                    .line_height(relative(1.2))
                                    .text_color(tokens.quiet)
                                    .children(status),
                            ),
                    )
                    .children(
                        slot.map(|slot| div().w(relative(0.7)).child(track(&slot, tokens, unit))),
                    ),
            )
            .child(
                // Out of the audience's way until the pointer is over the window.
                div()
                    .absolute()
                    .top(px(16.))
                    .right(px(16.))
                    .invisible()
                    .group_hover("screen", |s| s.visible())
                    .child(housing_button(
                        "leave-screen",
                        "Close",
                        false,
                        tokens,
                        LeaveFullScreen,
                        cx,
                    )),
            )
    }
}

/// Running needs no caption, the clock is moving, until it runs into overtime.
fn audience_status(slot: &Slot) -> Option<&'static str> {
    match slot.phase {
        Phase::Ready => None,
        Phase::Running { .. } if !slot.is_time_up(now()) => None,
        _ => Some(phase_word(slot)),
    }
}

/// The projector window.
pub struct Projection {
    state: Entity<TimerState>,
    screen: Entity<Screen>,
    focus_handle: FocusHandle,
}

impl Projection {
    pub fn new(state: Entity<TimerState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        Self {
            screen: cx.new(|cx| Screen::new(state.clone(), cx)),
            state,
            focus_handle,
        }
    }

    fn apply(&mut self, command: Command, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, cx| state.apply_on_air(command, cx));
    }
}

impl Focusable for Projection {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Projection {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &ToggleTimer, _, cx| this.apply(Command::Toggle, cx)))
            .on_action(cx.listener(|this, _: &StopTimer, _, cx| this.apply(Command::Stop, cx)))
            .on_action(cx.listener(|this, _: &ResetTimer, _, cx| this.apply(Command::Reset, cx)))
            .on_action(
                cx.listener(|this, _: &RestartTimer, _, cx| this.apply(Command::Restart, cx)),
            )
            .on_action(cx.listener(|this, _: &NextSlot, _, cx| this.apply(Command::Next, cx)))
            .on_action(|_: &LeaveFullScreen, window, _| window.remove_window())
            .on_action(|_: &ToggleProjection, window, _| window.remove_window())
            .child(self.screen.clone())
    }
}

/// Open the projector window: full screen on another display if there is one, otherwise an
/// ordinary window, since covering the only screen would hide the controls.
pub fn open(
    state: Entity<TimerState>,
    from: &Window,
    cx: &mut App,
    opened: impl FnOnce(AnyWindowHandle, &mut App) + 'static,
) {
    let here = from.display(cx).map(|d| d.id());
    let other = cx.displays().into_iter().find(|d| Some(d.id()) != here);
    let window_bounds = match &other {
        Some(display) => WindowBounds::Fullscreen(display.bounds()),
        None => WindowBounds::Windowed(Bounds::centered(None, size(px(960.), px(600.)), cx)),
    };
    let options = WindowOptions {
        window_bounds: Some(window_bounds),
        display_id: other.map(|d| d.id()),
        window_min_size: Some(size(px(480.), px(320.))),
        titlebar: Some(gpui_kit::TitlebarOptions {
            title: Some("Timer App projector".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let task = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| Projection::new(state, window, cx))
    });
    cx.spawn(async move |cx| {
        let (handle, _) = task.await?;
        cx.update(|cx| opened(handle, cx));
        gpui_kit::Result::<()>::Ok(())
    })
    .detach_and_log_err(cx);
}
