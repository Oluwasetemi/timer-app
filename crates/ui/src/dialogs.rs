//! The dialogs: a time slot, an agenda's name, connecting a phone, the shortcuts, and about.

use std::{cell::Cell, time::Duration};

use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, Focusable as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Task, Window,
    assets::IconName,
    canvas,
    component::{
        Selectable as _, Sizable as _, StyledExt as _, WindowExt as _,
        alert::Alert,
        button::{Button, ButtonGroup, ButtonVariant, ButtonVariants as _},
        checkbox::Checkbox,
        dialog::{Confirm, DialogButtonProps, DialogFooter},
        form::{field, v_form},
        h_flex,
        input::{Input, InputState},
        kbd::Kbd,
        label::Label,
        v_flex,
    },
    div, fill, point, px, size, white,
};
use qrcode::{Color, QrCode};
use timer_core::{Direction, SlotPlan, slot::MAX_SECS};

use crate::{
    actions::{self, CONTEXT},
    clock::FlipClock,
    state::TimerState,
    theme,
};

/// A footer with a way out and one thing to do. Both work from the keyboard too: Escape and
/// Enter.
fn footer(confirm: impl Into<SharedString>) -> DialogFooter {
    DialogFooter::new()
        .child(
            Button::new("dialog-cancel")
                .ghost()
                .label("Cancel")
                .on_click(|_, window, cx| window.close_dialog(cx)),
        )
        .child(
            Button::new("dialog-confirm")
                .primary()
                .label(confirm)
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(Confirm { secondary: false }), cx)
                }),
        )
}

fn problem(text: Option<SharedString>) -> Option<Alert> {
    text.map(|text| Alert::error("problem", text).small())
}

// A time slot

pub struct SlotForm {
    state: Entity<TimerState>,
    editing: Option<u64>,
    title: Entity<InputState>,
    hours: Entity<InputState>,
    minutes: Entity<InputState>,
    seconds: Entity<InputState>,
    direction: Direction,
    keep: bool,
    problem: Option<SharedString>,
}

impl SlotForm {
    fn new(
        state: Entity<TimerState>,
        editing: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let plan = editing.and_then(|id| state.read(cx).session().slot(id).map(|s| s.plan.clone()));
        let secs = plan.as_ref().map_or(0, |p| p.duration_secs);
        let part = |n: u32| match n {
            0 => String::new(),
            n => n.to_string(),
        };
        let mut input = |placeholder: &'static str, value: String| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx).placeholder(placeholder);
                input.set_value(value, window, cx);
                input
            })
        };
        Self {
            title: input(
                "Opening remarks",
                plan.as_ref().map(|p| p.title.clone()).unwrap_or_default(),
            ),
            hours: input("0", part(secs / 3600)),
            minutes: input("0", part(secs / 60 % 60)),
            seconds: input("0", part(secs % 60)),
            direction: plan.map(|p| p.direction).unwrap_or_default(),
            state,
            editing,
            keep: false,
            problem: None,
        }
    }

    fn plan(&self, cx: &App) -> Result<SlotPlan, &'static str> {
        let title = self.title.read(cx).value().trim().to_string();
        if title.is_empty() {
            return Err("Give the slot a title.");
        }
        let secs = duration(
            &self.hours.read(cx).value(),
            &self.minutes.read(cx).value(),
            &self.seconds.read(cx).value(),
        )?;
        Ok(SlotPlan::new(title, secs, self.direction))
    }

    /// Returns whether the dialog can close.
    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        match self.plan(cx) {
            Ok(plan) => {
                let (editing, keep) = (self.editing, self.keep);
                self.state.update(cx, |state, cx| {
                    if keep {
                        state.add_preset(plan.clone(), cx);
                    }
                    state.edit_session(cx, |s| match editing {
                        Some(id) => s.edit(id, plan),
                        None => {
                            let id = s.add(plan);
                            // Show the new slot, unless that would hide one that is running.
                            if !s.is_running() {
                                s.selected = Some(id);
                            }
                        }
                    });
                });
                true
            }
            Err(text) => {
                self.problem = Some(text.into());
                cx.notify();
                false
            }
        }
    }
}

/// Read the three duration fields. Blank means zero, and 90 minutes is as good as 1 h 30 min.
pub fn duration(hours: &str, minutes: &str, seconds: &str) -> Result<u32, &'static str> {
    let part = |text: &str| match text.trim() {
        "" => Ok(0),
        text => text
            .parse::<u32>()
            .map_err(|_| "Use whole numbers for the length."),
    };
    let secs =
        u64::from(part(hours)?) * 3600 + u64::from(part(minutes)?) * 60 + u64::from(part(seconds)?);
    match secs {
        0 => Err("Set a length longer than zero."),
        n if n > u64::from(MAX_SECS) => Err("A slot can be at most 99 h 59 min 59 s long."),
        n => Ok(n as u32),
    }
}

impl Render for SlotForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::tokens(cx);
        let part = |input: &Entity<InputState>, name: &'static str, unit: &'static str| {
            div().flex_1().child(
                Input::new(input)
                    .aria_label(name)
                    .suffix(Label::new(unit).text_color(t.quiet)),
            )
        };
        let down = self.direction == Direction::Down;
        let direction = ButtonGroup::new("direction")
            .outline()
            .child(
                Button::new("count-down")
                    .icon(IconName::ArrowDown)
                    .label("Down to zero")
                    .selected(down),
            )
            .child(
                Button::new("count-up")
                    .icon(IconName::ArrowUp)
                    .label("Up from zero")
                    .selected(!down),
            )
            .on_click(cx.listener(|this, picked: &Vec<usize>, _, cx| {
                this.direction = if picked.contains(&1) {
                    Direction::Up
                } else {
                    Direction::Down
                };
                cx.notify();
            }));
        let keep = Checkbox::new("keep")
            .label("Save as a preset")
            .checked(self.keep)
            .on_change(cx.listener(|this, keep: &bool, _, cx| {
                this.keep = *keep;
                cx.notify();
            }));
        v_flex()
            .gap_4()
            .child(
                v_form()
                    .child(
                        field()
                            .label("Title")
                            .child(Input::new(&self.title).aria_label("Title")),
                    )
                    .child(
                        field().label("Length").child(
                            h_flex()
                                .w_full()
                                .gap_2()
                                .child(part(&self.hours, "Hours", "h"))
                                .child(part(&self.minutes, "Minutes", "min"))
                                .child(part(&self.seconds, "Seconds", "s")),
                        ),
                    )
                    .child(field().label("Count").child(direction))
                    .child(field().child(keep)),
            )
            .children(problem(self.problem.clone()))
    }
}

/// Create a slot, or edit the one with `editing`'s id.
pub fn slot(state: Entity<TimerState>, editing: Option<u64>, window: &mut Window, cx: &mut App) {
    let form = cx.new(|cx| SlotForm::new(state, editing, window, cx));
    let first = Cell::new(true);
    let (title, confirm) = match editing {
        Some(_) => ("Edit time slot", "Save changes"),
        None => ("New time slot", "Add time slot"),
    };
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            let title = form.read(cx).title.clone();
            title.focus_handle(cx).focus(window, cx);
        }
        let submitting = form.clone();
        dialog
            .title(title)
            .w(px(420.))
            .child(form.clone())
            .footer(footer(confirm))
            .on_ok(move |_, _, cx| submitting.update(cx, |form, cx| form.submit(cx)))
    });
}

// An agenda's name

struct AgendaForm {
    state: Entity<TimerState>,
    name: Entity<InputState>,
    /// The name already warned about, so confirming it again goes ahead.
    replacing: Option<String>,
    problem: Option<SharedString>,
}

impl AgendaForm {
    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        let name = self.name.read(cx).value().trim().to_string();
        let taken = self.state.read(cx).agendas().iter().any(|a| a.name == name);
        let problem = if name.is_empty() {
            "Give the agenda a name.".into()
        } else if taken && self.replacing.as_ref() != Some(&name) {
            let text = format!("“{name}” already exists. Save again to replace it.");
            self.replacing = Some(name);
            text.into()
        } else {
            self.state
                .update(cx, |state, cx| state.save_agenda(name, cx));
            return true;
        };
        self.problem = Some(problem);
        cx.notify();
        false
    }
}

impl Render for AgendaForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::tokens(cx);
        v_flex()
            .gap_3()
            .child(
                div()
                    .text_color(t.quiet)
                    .child("Keeps these slots under Presets to use again."),
            )
            .child(Input::new(&self.name).aria_label("Agenda name"))
            .children(problem(self.problem.clone()))
    }
}

pub fn save_agenda(state: Entity<TimerState>, window: &mut Window, cx: &mut App) {
    let name = cx.new(|cx| InputState::new(window, cx).placeholder("Friday meetup"));
    let form = cx.new(|_| AgendaForm {
        state,
        name: name.clone(),
        replacing: None,
        problem: None,
    });
    let first = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            name.focus_handle(cx).focus(window, cx);
        }
        let submitting = form.clone();
        dialog
            .title("Save as an agenda")
            .w(px(400.))
            .child(form.clone())
            .footer(footer("Save agenda"))
            .on_ok(move |_, _, cx| submitting.update(cx, |form, cx| form.submit(cx)))
    });
}

// Connecting a phone

struct ConnectPanel {
    state: Entity<TimerState>,
    _refresh: Task<()>,
}

impl ConnectPanel {
    fn new(state: Entity<TimerState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Self {
            state,
            // Phones pair on another thread; look again now and then while this is open.
            _refresh: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }),
        }
    }
}

impl Render for ConnectPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::tokens(cx);
        let state = self.state.clone();
        let Some(share) = self.state.read(cx).share() else {
            return v_flex()
                .items_start()
                .gap_4()
                .child(div().text_color(t.quiet).child(
                    "Phones and screens on the same Wi-Fi can open this timer in a browser. \
                     Anyone with the address can watch. Controlling it also needs a code.",
                ))
                .child(
                    Button::new("start-sharing")
                        .primary()
                        .icon(IconName::Wifi)
                        .label("Turn on")
                        .on_click(move |_, _, cx| {
                            state.update(cx, |state, cx| state.start_sharing(cx))
                        }),
                )
                .into_any_element();
        };

        let url = share.url();
        let paired = match share.paired() {
            0 => "No phone has paired yet.".to_string(),
            1 => "1 phone can control this timer.".to_string(),
            n => format!("{n} phones can control this timer."),
        };
        let copy = url.clone();
        h_flex()
            .items_start()
            .gap_5()
            .children(qr(&url))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .items_start()
                    .gap_4()
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(div().text_color(t.quiet).child("Scan, or open"))
                            .child(
                                h_flex()
                                    .gap_1()
                                    .child(div().font_semibold().child(url))
                                    .child(
                                        Button::new("copy-address")
                                            .ghost()
                                            .icon(IconName::Copy)
                                            .accessibility_label("Copy the address")
                                            .tooltip("Copy the address")
                                            .on_click(move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    copy.clone(),
                                                ))
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_color(t.quiet)
                                    .child("To control the timer, enter"),
                            )
                            .child(
                                div()
                                    .text_size(px(30.))
                                    .font_semibold()
                                    // Two groups of three are easier to carry across a room.
                                    .child(format!(
                                        "{} {}",
                                        &share.code()[..3],
                                        &share.code()[3..]
                                    )),
                            ),
                    )
                    .child(div().text_sm().text_color(t.quiet).child(paired))
                    .child(
                        Button::new("stop-sharing")
                            .outline()
                            .label("Turn off")
                            .on_click(move |_, _, cx| {
                                state.update(cx, |state, cx| state.stop_sharing(cx))
                            }),
                    ),
            )
            .into_any_element()
    }
}

/// The address as a QR code, always dark on white so every camera can read it. It leaves out the
/// pairing code: an audience may scan it.
fn qr(text: &str) -> Option<impl IntoElement> {
    let code = QrCode::new(text).ok()?;
    let width = code.width();
    let dark: Vec<bool> = code
        .to_colors()
        .into_iter()
        .map(|c| c == Color::Dark)
        .collect();
    let ink = theme::dark().flap;
    Some(
        div()
            .size(px(176.))
            .flex_shrink_0()
            .p_3()
            .bg(white())
            .rounded(px(6.))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let side = bounds.size.width / width as f32;
                        for (ix, _) in dark.iter().enumerate().filter(|(_, dark)| **dark) {
                            let at = point(side * (ix % width) as f32, side * (ix / width) as f32);
                            // A hair over, so no seams show between modules.
                            let module = size(side + px(0.3), side + px(0.3));
                            window.paint_quad(fill(
                                gpui_kit::Bounds::new(bounds.origin + at, module),
                                ink,
                            ));
                        }
                    },
                )
                .size_full(),
            ),
    )
}

pub fn connect(state: Entity<TimerState>, window: &mut Window, cx: &mut App) {
    let panel = cx.new(|cx| ConnectPanel::new(state, cx));
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title("Connect a phone")
            .w(px(520.))
            .child(panel.clone())
    });
}

// Shortcuts

pub fn shortcuts(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, window, cx| {
        let t = theme::tokens(cx);
        let mut groups = actions::shortcuts().into_iter().map(|(heading, rows)| {
            v_flex()
                .gap_1()
                .pb_4()
                .child(div().font_semibold().child(heading))
                .children(rows.into_iter().map(|(label, action)| {
                    h_flex()
                        .justify_between()
                        .gap_4()
                        .min_h(px(26.))
                        .child(div().text_color(t.quiet).child(label))
                        .children(Kbd::binding_for_action(
                            action.as_ref(),
                            Some(CONTEXT),
                            window,
                        ))
                }))
        });
        let left: Vec<_> = groups.by_ref().take(2).collect();
        let right: Vec<_> = groups.collect();
        dialog.title("Keyboard shortcuts").w(px(680.)).child(
            h_flex()
                .items_start()
                .gap_8()
                .child(v_flex().flex_1().children(left))
                .child(v_flex().flex_1().children(right)),
        )
    });
}

// About

const AUTHOR: &str = "Oluwasetemi Ojo";
const EMAIL: &str = "setemiojo@gmail.com";
const PUBLISHER: &str = "Code Factory";
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

pub fn about(window: &mut Window, cx: &mut App) {
    let t = theme::tokens(cx);
    // The app's own clock, as on its icon.
    let clock = cx.new(|cx| {
        let mut clock = FlipClock::new(t);
        clock.show("05".into(), t, cx);
        clock
    });
    window.open_dialog(cx, move |dialog, _, _| {
        let line = |text: SharedString| div().text_color(t.quiet).child(text);
        dialog.w(px(420.)).child(
            v_flex()
                .items_center()
                .gap_4()
                .pt_2()
                .child(
                    div()
                        .w(px(64. * FlipClock::aspect_ratio("05")))
                        .h(px(64.))
                        .child(clock.clone()),
                )
                .child(
                    v_flex()
                        .items_center()
                        .gap_1()
                        .child(div().text_xl().font_semibold().child("Timer App"))
                        .child(line(format!("Version {}", env!("CARGO_PKG_VERSION")).into())),
                )
                .child(
                    div()
                        .text_center()
                        .child("A timer for talks and meetings that keeps counting when time runs over."),
                )
                .child(
                    v_flex()
                        .items_center()
                        .gap_1()
                        .child(format!("Made by {AUTHOR}"))
                        .child(
                            Button::new("about-email")
                                .link()
                                .label(EMAIL)
                                .on_click(|_, _, cx| cx.open_url(&format!("mailto:{EMAIL}"))),
                        )
                        .child(line(format!("© 2026 {PUBLISHER}").into())),
                )
                .child(
                    div()
                        .text_sm()
                        .text_center()
                        .text_color(t.quiet)
                        .child("Built with GPUI, gpui-component and Lucide icons. Released under the MIT licence."),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .pb_2()
                        .child(
                            Button::new("about-source")
                                .outline()
                                .icon(IconName::Github)
                                .label("Source code")
                                .on_click(|_, _, cx| cx.open_url(REPOSITORY)),
                        )
                        .child(
                            Button::new("about-updates")
                                .outline()
                                .icon(IconName::RefreshCw)
                                .label("Check for updates")
                                .on_click(|_, window, cx| {
                                    window.close_dialog(cx);
                                    window.dispatch_action(Box::new(actions::CheckForUpdates), cx);
                                }),
                        ),
                ),
        )
    });
}

// Are you sure?

pub fn confirm(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    action: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
    on_ok: impl Fn(&mut App) + Clone + 'static,
) {
    let (title, description, action) = (title.into(), description.into(), action.into());
    window.open_alert_dialog(cx, move |alert, _, _| {
        let on_ok = on_ok.clone();
        alert
            .title(title.clone())
            .description(description.clone())
            .button_props(
                DialogButtonProps::default()
                    .ok_text(action.clone())
                    .ok_variant(ButtonVariant::Primary)
                    .cancel_text("Cancel")
                    .show_cancel(true)
                    .on_ok(move |_, _, cx| {
                        on_ok(cx);
                        true
                    }),
            )
    });
}

#[cfg(test)]
mod tests {
    use super::duration;

    #[test]
    fn reads_lengths() {
        assert_eq!(duration("1", "30", ""), Ok(5400));
        assert_eq!(duration("", "90", " 5 "), Ok(5405));
        assert!(duration("", "", "").is_err());
        assert!(duration("", "-5", "").is_err());
        assert!(duration("", "1.5", "").is_err());
        assert!(duration("4294967295", "4294967295", "1").is_err());
    }
}
