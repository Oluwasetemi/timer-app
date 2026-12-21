//! The right pane: what has happened so far, and what to do with it afterwards.

use gpui_kit::{
    Anchor, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window,
    assets::IconName,
    component::{
        Disableable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle},
        h_flex,
        label::Label,
        menu::DropdownMenu as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use timer_core::{
    Millis, Slot, now,
    slot::{clock, length},
};

use crate::{
    actions::{CopyChapters, ExportChaptersText, ExportChaptersWebVtt, SaveAgenda},
    clock::FlipClock,
    stage::phase_word,
    state::TimerState,
    theme,
};

pub struct AgendaPane {
    state: Entity<TimerState>,
    total: Entity<FlipClock>,
}

impl AgendaPane {
    pub fn new(state: Entity<TimerState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        let tokens = theme::tokens(cx);
        Self {
            state,
            total: cx.new(|_| FlipClock::new(tokens)),
        }
    }
}

impl Render for AgendaPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::tokens(cx);
        let session = self.state.read(cx).session();
        let now = now();
        let spent = session.spent_secs(now);
        let planned = session.planned_secs();
        let empty = session.slots.is_empty();
        let started = session.so_far();
        let origin = started.first().and_then(|s| s.started_at).unwrap_or(now);
        let rows: Vec<_> = started
            .iter()
            .map(|slot| {
                let at = (slot.started_at.unwrap_or(origin) - origin).max(0) as u64 / 1000;
                let ran = slot.elapsed_ms(now) / 1000;
                h_flex()
                    .items_start()
                    .gap_3()
                    .py_2()
                    .child(
                        div()
                            .w(px(60.))
                            .flex_shrink_0()
                            .text_color(t.quiet)
                            .child(clock(at, false)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().font_medium().child(slot.plan.title.clone()))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(t.quiet)
                                    .child(ran_for(slot, ran, now)),
                            ),
                    )
            })
            .collect();
        let none_started = rows.is_empty();
        self.total
            .update(cx, |total, cx| total.show(clock(spent, false), t, cx));

        v_flex()
            .size_full()
            .bg(t.sheet)
            .text_color(t.ink)
            .child(
                h_flex()
                    .h(px(48.))
                    .flex_shrink_0()
                    .px_4()
                    .justify_between()
                    .border_b_1()
                    .border_color(t.line)
                    .child(Label::new("Agenda so far").font_semibold())
                    .child(div().w(px(82.)).h(px(26.)).child(self.total.clone())),
            )
            .child(
                v_flex()
                    .id("so-far")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_4()
                    .py_2()
                    .children(rows)
                    .when(none_started, |this| {
                        this.child(
                            Empty::new().header(
                                EmptyHeader::new()
                                    .title(EmptyTitle::new().child("Nothing has started"))
                                    .description(
                                        EmptyDescription::new()
                                            .child("Each slot is listed here once it starts."),
                                    ),
                            ),
                        )
                    }),
            )
            .child(
                v_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .p_4()
                    .border_t_1()
                    .border_color(t.line)
                    .when(!empty, |this| {
                        this.child(
                            div()
                                .text_sm()
                                .text_color(t.quiet)
                                .child(format!("{} planned in all", length(planned as u32))),
                        )
                    })
                    .child(
                        Button::new("save-agenda")
                            .outline()
                            .w_full()
                            .label("Save as an agenda")
                            .disabled(empty)
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(SaveAgenda), cx)
                            }),
                    )
                    .child(
                        Button::new("export-chapters")
                            .ghost()
                            .w_full()
                            .icon(IconName::Download)
                            .label("Export chapters")
                            .disabled(empty)
                            .dropdown_menu_with_anchor(Anchor::BottomLeft, |menu, _, _| {
                                menu.menu("Copy as text", Box::new(CopyChapters))
                                    .menu("Save as text…", Box::new(ExportChaptersText))
                                    .menu("Save as WebVTT…", Box::new(ExportChaptersWebVtt))
                            }),
                    ),
            )
    }
}

/// Such as "Stopped, 06:23 of 05:00, 01:23 over".
fn ran_for(slot: &Slot, ran: u64, now: Millis) -> String {
    let planned = clock(u64::from(slot.plan.duration_secs), false);
    let line = format!("{}, {} of {planned}", phase_word(slot), clock(ran, false));
    match slot.overtime_secs(now) {
        0 => line,
        over => format!("{line}, {} over", clock(over, false)),
    }
}
