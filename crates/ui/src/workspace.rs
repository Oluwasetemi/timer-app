//! The main window: three panes over a bar of shortcuts, or the audience's view when full screen.

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Subscription,
    Window, WindowAppearance,
    assets::IconName,
    component::{
        Sizable as _, TitleBar, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        kbd::Kbd,
        notification::Notification,
        resizable::{ResizablePanel, h_resizable, resizable_panel},
        status_bar::StatusBar,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use timer_core::Command;

use crate::{
    actions::*,
    agenda::AgendaPane,
    dialogs, projection,
    projection::Screen,
    sidebar::Sidebar,
    stage::Stage,
    state::{ChapterFile, Notice, TimerState},
    theme,
};

pub struct Workspace {
    state: Entity<TimerState>,
    sidebar: Entity<Sidebar>,
    stage: Entity<Stage>,
    agenda: Entity<AgendaPane>,
    screen: Entity<Screen>,
    focus_handle: FocusHandle,
    /// Showing the audience's view in this window.
    full_screen: bool,
    /// The system has finished entering full screen, so leaving it now means the user did.
    entered: bool,
    projector: Option<AnyWindowHandle>,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(state: Entity<TimerState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        let dark = state
            .read(cx)
            .dark()
            .unwrap_or_else(|| is_dark(window.appearance()));
        theme::apply(dark, cx);

        for notice in state.update(cx, |state, _| state.take_pending()) {
            window.defer(cx, move |window, cx| show(&notice, window, cx));
        }
        let subscriptions = vec![
            cx.subscribe_in(&state, window, |_, _, notice: &Notice, window, cx| {
                show(notice, window, cx)
            }),
            // Follow the system until the user picks a side.
            cx.observe_window_appearance(window, |this, window, cx| {
                if this.state.read(cx).dark().is_none() {
                    theme::apply(is_dark(window.appearance()), cx);
                }
            }),
            cx.observe_window_bounds(window, |this, window, cx| {
                if !this.full_screen {
                    return;
                }
                if window.is_fullscreen() {
                    this.entered = true;
                } else if this.entered {
                    this.full_screen = false;
                    this.entered = false;
                    cx.notify();
                }
            }),
        ];
        Self {
            sidebar: cx.new(|cx| Sidebar::new(state.clone(), cx)),
            stage: cx.new(|cx| Stage::new(state.clone(), cx)),
            agenda: cx.new(|cx| AgendaPane::new(state.clone(), cx)),
            screen: cx.new(|cx| Screen::new(state.clone(), cx)),
            state,
            focus_handle,
            full_screen: false,
            entered: false,
            projector: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn state(&self) -> &Entity<TimerState> {
        &self.state
    }

    pub fn is_full_screen(&self) -> bool {
        self.full_screen
    }

    fn selected(&self, cx: &App) -> Option<u64> {
        self.state.read(cx).session().selected().map(|s| s.id)
    }

    /// Full screen shows what is on air, so that is what the keys act on there.
    fn apply(&mut self, command: Command, cx: &mut Context<Self>) {
        let on_air = self.full_screen;
        self.state.update(cx, |state, cx| {
            if on_air {
                state.apply_on_air(command, cx)
            } else {
                state.apply_to_selected(command, cx)
            }
        });
    }

    fn toggle_timer(&mut self, _: &ToggleTimer, window: &mut Window, cx: &mut Context<Self>) {
        // Space presses a button reached with Tab, as it does everywhere else.
        if !self.focus_handle.is_focused(window) && window.last_input_was_keyboard() {
            return cx.propagate();
        }
        self.apply(Command::Toggle, cx);
    }

    fn set_full_screen(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.full_screen == on {
            return;
        }
        self.full_screen = on;
        self.entered = on && window.is_fullscreen();
        if window.is_fullscreen() != on {
            window.toggle_fullscreen();
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn toggle_projection(
        &mut self,
        _: &ToggleProjection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(projector) = self.projector.take() {
            let closed = projector.update(cx, |_, window, _| window.remove_window());
            if closed.is_ok() {
                return;
            }
        }
        let this = cx.weak_entity();
        projection::open(self.state.clone(), window, cx, move |handle, cx| {
            let _ = this.update(cx, |this, _| this.projector = Some(handle));
        });
    }

    fn delete_slot(&mut self, _: &DeleteSlot, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slot) = self.state.read(cx).session().selected().cloned() else {
            return;
        };
        let state = self.state.clone();
        let id = slot.id;
        let delete = move |cx: &mut App| {
            state.update(cx, |state, cx| state.edit_session(cx, |s| s.remove(id)));
        };
        if slot.started_at.is_none() {
            return delete(cx);
        }
        dialogs::confirm(
            format!("Delete “{}”?", slot.plan.title),
            "It has already started, so its time will also leave the agenda and the chapters.",
            "Delete",
            window,
            cx,
            delete,
        );
    }

    fn clear_slots(&mut self, _: &ClearSlots, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.read(cx).session().slots.is_empty() {
            return;
        }
        let state = self.state.clone();
        dialogs::confirm(
            "Clear every time slot?",
            "Only the presets and agendas you have saved will stay.",
            "Clear all",
            window,
            cx,
            move |cx| state.update(cx, |state, cx| state.edit_session(cx, |s| s.clear())),
        );
    }

    fn shift(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(id) = self.selected(cx) {
            self.state
                .update(cx, |state, cx| state.edit_session(cx, |s| s.shift(id, by)));
        }
    }

    fn select(&mut self, by: isize, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, cx| state.edit_session(cx, |s| s.select_by(by)));
    }

    fn panes(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::tokens(cx);
        let hint = |label: &'static str, action: &dyn gpui_kit::Action, window: &Window| {
            h_flex()
                .gap_1p5()
                .children(Kbd::binding_for_action(action, Some(CONTEXT), window))
                .child(label)
        };
        v_flex()
            .size_full()
            .bg(t.sheet)
            .text_color(t.ink)
            .child(
                TitleBar::new().child(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_1()
                        .pr_2()
                        .child(
                            Button::new("full-screen")
                                .ghost()
                                .small()
                                .icon(IconName::Maximize)
                                .label("Full screen")
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(ToggleFullScreen), cx)
                                }),
                        )
                        .child(
                            Button::new("projector")
                                .ghost()
                                .small()
                                .icon(IconName::Projector)
                                .label("Projector")
                                .tooltip_with_action(
                                    "Show the clock in its own window",
                                    &ToggleProjection,
                                    Some(CONTEXT),
                                )
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(ToggleProjection), cx)
                                }),
                        ),
                ),
            )
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("panes")
                        .child(side_pane().child(self.sidebar.clone()))
                        .child(resizable_panel().child(self.stage.clone()))
                        .child(side_pane().child(self.agenda.clone())),
                ),
            )
            .child(
                StatusBar::new()
                    .px_4()
                    .left(
                        h_flex()
                            .gap_5()
                            .child(hint("Start or pause", &ToggleTimer, window))
                            .child(hint("New time slot", &NewSlot, window))
                            .child(hint("Next slot", &NextSlot, window)),
                    )
                    .right(
                        Button::new("shortcuts")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Keyboard)
                            .label("Keyboard shortcuts")
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(ShowShortcuts), cx)
                            }),
                    )
                    .right(
                        Button::new("about")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Info)
                            .label("About")
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(ShowAbout), cx)
                            }),
                    )
                    .right(
                        Button::new("theme")
                            .ghost()
                            .xsmall()
                            .icon(IconName::SunMoon)
                            .accessibility_label("Switch between light and dark")
                            .tooltip_with_action("Light or dark", &ToggleTheme, Some(CONTEXT))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(ToggleTheme), cx)
                            }),
                    ),
            )
    }
}

fn side_pane() -> ResizablePanel {
    resizable_panel()
        .size(px(272.))
        .size_range(px(232.)..px(400.))
}

fn is_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

fn show(notice: &Notice, window: &mut Window, cx: &mut App) {
    let note = if notice.is_error {
        // Stays until read: it may say why something was lost.
        Notification::error(notice.text.clone()).autohide(false)
    } else {
        Notification::success(notice.text.clone())
    };
    window.push_notification(note, cx);
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("workspace")
            .size_full()
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            // Clicking a button must not leave the shortcuts pointing at it.
            .capture_any_mouse_up(cx.listener(|this, _, window, cx| {
                this.focus_handle.focus(window, cx);
            }))
            .on_action(cx.listener(Self::toggle_timer))
            .on_action(cx.listener(|this, _: &StopTimer, _, cx| this.apply(Command::Stop, cx)))
            .on_action(cx.listener(|this, _: &ResetTimer, _, cx| this.apply(Command::Reset, cx)))
            .on_action(
                cx.listener(|this, _: &RestartTimer, _, cx| this.apply(Command::Restart, cx)),
            )
            .on_action(cx.listener(|this, _: &NextSlot, _, cx| {
                this.state
                    .update(cx, |state, cx| state.apply_on_air(Command::Next, cx))
            }))
            .on_action(cx.listener(|this, _: &FlipDirection, _, cx| {
                if let Some(id) = this.selected(cx) {
                    this.state
                        .update(cx, |state, cx| state.flip_direction(id, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &NewSlot, window, cx| {
                dialogs::slot(this.state.clone(), None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &EditSlot, window, cx| {
                if let Some(id) = this.selected(cx) {
                    dialogs::slot(this.state.clone(), Some(id), window, cx)
                }
            }))
            .on_action(cx.listener(Self::delete_slot))
            .on_action(cx.listener(Self::clear_slots))
            .on_action(cx.listener(|this, _: &MoveSlotUp, _, cx| this.shift(-1, cx)))
            .on_action(cx.listener(|this, _: &MoveSlotDown, _, cx| this.shift(1, cx)))
            .on_action(cx.listener(|this, _: &SelectPreviousSlot, _, cx| this.select(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectNextSlot, _, cx| this.select(1, cx)))
            .on_action(cx.listener(|this, _: &SaveAgenda, window, cx| {
                if !this.state.read(cx).session().slots.is_empty() {
                    dialogs::save_agenda(this.state.clone(), window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &CopyChapters, _, cx| {
                this.state.update(cx, |state, cx| state.copy_chapters(cx))
            }))
            .on_action(cx.listener(|this, _: &ExportChaptersText, _, cx| {
                this.state
                    .update(cx, |state, cx| state.export_chapters(ChapterFile::Text, cx))
            }))
            .on_action(cx.listener(|this, _: &ExportChaptersWebVtt, _, cx| {
                this.state.update(cx, |state, cx| {
                    state.export_chapters(ChapterFile::WebVtt, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &ToggleFullScreen, window, cx| {
                this.set_full_screen(!this.full_screen, window, cx)
            }))
            .on_action(cx.listener(|this, _: &LeaveFullScreen, window, cx| {
                this.set_full_screen(false, window, cx)
            }))
            .on_action(cx.listener(Self::toggle_projection))
            .on_action(cx.listener(|this, _: &Connect, window, cx| {
                dialogs::connect(this.state.clone(), window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleTheme, _, cx| {
                let dark = !gpui_kit::component::Theme::global(cx).is_dark();
                theme::apply(dark, cx);
                this.state.update(cx, |state, cx| state.set_dark(dark, cx));
            }))
            .on_action(|_: &ShowShortcuts, window, cx| dialogs::shortcuts(window, cx))
            .on_action(|_: &ShowAbout, window, cx| dialogs::about(window, cx))
            .map(|this| {
                if self.full_screen {
                    this.child(self.screen.clone())
                } else {
                    this.child(self.panes(window, cx))
                }
            })
    }
}
