//! The centre pane: the clock, the slot's name, how far it has got, and what can be done to it.

use gpui_kit::{
    Action, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, Window,
    assets::IconName,
    component::{
        Sizable as _, StyledExt as _,
        button::{Button, ButtonCustomVariant, ButtonVariants as _},
        empty::{Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyTitle},
        h_flex,
        label::Label,
        progress::Progress,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px, relative, transparent_black,
};
use timer_core::{
    Direction, Phase, Slot, now,
    slot::{WARNINGS, clock, length},
};

use crate::{
    actions::{FlipDirection, NewSlot, ResetTimer, RestartTimer, StopTimer, ToggleTimer},
    clock::FlipClock,
    state::{TimerState, direction_word},
    theme::{self, Tokens},
};

pub struct Stage {
    state: Entity<TimerState>,
    clock: Entity<FlipClock>,
}

impl Stage {
    pub fn new(state: Entity<TimerState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        let tokens = theme::tokens(cx);
        Self {
            state,
            clock: cx.new(|_| FlipClock::new(tokens)),
        }
    }
}

/// The time on a slot's clock face.
pub fn face(slot: &Slot) -> String {
    clock(slot.display_secs(now()), slot.plan.duration_secs >= 3600)
}

/// What the main button does next.
pub fn next_step(phase: Phase) -> (&'static str, IconName) {
    match phase {
        Phase::Ready => ("Start", IconName::Play),
        Phase::Running { .. } => ("Pause", IconName::Pause),
        Phase::Paused { .. } => ("Continue", IconName::Play),
        Phase::Stopped { .. } | Phase::Finished { .. } => ("Restart", IconName::RotateCcw),
    }
}

pub fn phase_word(phase: Phase) -> &'static str {
    match phase {
        Phase::Ready => "Ready",
        Phase::Running { .. } => "Running",
        Phase::Paused { .. } => "Paused",
        Phase::Stopped { .. } => "Stopped",
        Phase::Finished { .. } => "Time is up",
    }
}

/// How much of the slot has gone, notched where the warnings land.
pub fn track(slot: &Slot, tokens: Tokens, height: f32) -> impl IntoElement {
    div()
        .relative()
        .w_full()
        .child(
            Progress::new("track")
                .with_size(px(height))
                .color(tokens.ink)
                .value(slot.progress(now()) * 100.)
                .accessibility_label("Time gone"),
        )
        .children(WARNINGS.map(|(percent, _)| {
            div()
                .absolute()
                .top_0()
                .h_full()
                .w(px(2.))
                .left(relative(percent as f32 / 100.))
                .bg(tokens.housing)
        }))
}

/// A button that takes its colours from the housing, so it stays legible when that turns red.
pub fn housing_button(
    id: &'static str,
    label: &'static str,
    filled: bool,
    tokens: Tokens,
    action: impl Action + Clone,
    cx: &App,
) -> Button {
    let colors = ButtonCustomVariant::new(cx);
    let (colors, background, border) = if filled {
        let colors = colors
            .foreground(tokens.on_button)
            .hover(tokens.button.opacity(0.88))
            .active(tokens.button.opacity(0.78));
        (colors, tokens.button, tokens.button)
    } else {
        let colors = colors
            .foreground(tokens.ink)
            .hover(tokens.ink.opacity(0.1))
            .active(tokens.ink.opacity(0.18));
        (colors, transparent_black(), tokens.line)
    };
    Button::new(id)
        .custom(colors)
        .label(label)
        .h(px(40.))
        .px_3p5()
        .border_1()
        .bg(background)
        .border_color(border)
        .on_click(move |_, window, cx| window.dispatch_action(Box::new(action.clone()), cx))
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let slot = self.state.read(cx).session().selected().cloned();
        let alarm = slot.as_ref().is_some_and(|s| s.is_alarm(now()));
        let tokens = theme::tokens(cx).alarmed(alarm);
        let text = slot.as_ref().map_or_else(|| "00:00".into(), face);
        let ratio = FlipClock::aspect_ratio(&text);
        self.clock
            .update(cx, |clock, cx| clock.show(text, tokens, cx));

        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_8()
            .p_8()
            .bg(tokens.housing)
            .text_color(tokens.ink)
            .child(
                div()
                    .w_full()
                    .max_w(px(900.))
                    .min_h(px(60.))
                    .aspect_ratio(ratio)
                    .when(slot.is_none(), |this| this.opacity(0.35))
                    .child(self.clock.clone()),
            )
            .map(|this| match slot {
                Some(slot) => this.child(details(&slot, tokens, cx)),
                None => this.child(
                    Empty::new()
                        .flex_none()
                        .header(
                            EmptyHeader::new()
                                .title(EmptyTitle::new().child("No time slots yet"))
                                .description(
                                    EmptyDescription::new()
                                        .text_color(tokens.quiet)
                                        .child("Add one, or pick a preset, to begin."),
                                ),
                        )
                        .content(
                            EmptyContent::new().child(
                                housing_button(
                                    "first-slot",
                                    "New time slot",
                                    true,
                                    tokens,
                                    NewSlot,
                                    cx,
                                )
                                .icon(IconName::Plus),
                            ),
                        ),
                ),
            })
    }
}

fn details(slot: &Slot, tokens: Tokens, cx: &App) -> impl IntoElement {
    let (label, icon) = next_step(slot.phase);
    let in_progress = matches!(slot.phase, Phase::Running { .. } | Phase::Paused { .. });
    let ready = slot.phase == Phase::Ready;
    let arrow = match slot.plan.direction {
        Direction::Down => IconName::ArrowDown,
        Direction::Up => IconName::ArrowUp,
    };
    let direction = format!(
        "{} {}",
        direction_word(slot.plan.direction),
        length(slot.plan.duration_secs)
    );
    v_flex()
        .w_full()
        .max_w(px(560.))
        .items_center()
        .gap_5()
        .child(
            v_flex()
                .w_full()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .text_size(px(26.))
                        .line_height(relative(1.2))
                        .font_semibold()
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(slot.plan.title.clone()),
                )
                .child(Label::new(phase_word(slot.phase)).text_color(tokens.quiet)),
        )
        .child(track(slot, tokens, 6.))
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .justify_center()
                .gap_2()
                .child(
                    housing_button("toggle-timer", label, true, tokens, ToggleTimer, cx).icon(icon),
                )
                .when(in_progress, |this| {
                    this.child(housing_button(
                        "stop-timer",
                        "Stop",
                        false,
                        tokens,
                        StopTimer,
                        cx,
                    ))
                })
                .when(!ready, |this| {
                    this.child(housing_button(
                        "reset-timer",
                        "Reset",
                        false,
                        tokens,
                        ResetTimer,
                        cx,
                    ))
                })
                .when(in_progress, |this| {
                    this.child(housing_button(
                        "restart-timer",
                        "Restart",
                        false,
                        tokens,
                        RestartTimer,
                        cx,
                    ))
                }),
        )
        .child(
            // Says which way it counts, and turns it round.
            Button::new("flip-direction")
                .ghost()
                .small()
                .icon(arrow)
                .label(direction)
                .text_color(tokens.quiet)
                .tooltip_with_action("Count the other way", &FlipDirection, None)
                .on_click(|_, window, cx| window.dispatch_action(Box::new(FlipDirection), cx)),
        )
}
