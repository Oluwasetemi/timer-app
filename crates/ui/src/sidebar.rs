//! The left pane: the current slots, and the presets to add more from.

use gpui_kit::{
    App, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Window,
    assets::IconName,
    component::{
        Selectable as _, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        label::Label,
        sidebar::{
            Sidebar as KitSidebar, SidebarCollapsible, SidebarGroup, SidebarMenu, SidebarMenuItem,
        },
    },
    prelude::FluentBuilder as _,
    px, relative,
};
use timer_core::{Command, Phase, Slot, now, slot::length};

use crate::{
    actions::{ClearSlots, Connect, DeleteSlot, EditSlot, MoveSlotDown, MoveSlotUp, NewSlot},
    stage::{face, phase_word},
    state::TimerState,
    theme,
};

pub struct Sidebar {
    state: Entity<TimerState>,
}

impl Sidebar {
    pub fn new(state: Entity<TimerState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Self { state }
    }

    fn slot_item(&self, slot: &Slot, selected: bool) -> SidebarMenuItem {
        let id = slot.id;
        let is_ready = slot.phase == Phase::Ready;
        // A length before it starts, the clock while it runs, and how it ended after.
        let status = match slot.phase {
            Phase::Ready => length(slot.plan.duration_secs),
            Phase::Running { .. } | Phase::Paused { .. } => face(slot),
            // How far over it ran, if it did, says more than "Stopped".
            Phase::Stopped { .. } if slot.overtime_secs(now()) > 0 => face(slot),
            Phase::Stopped { .. } => phase_word(slot).to_string(),
        };
        let spoken = format!("{}, {}, {status}", slot.plan.title, phase_word(slot));
        let icon = match slot.phase {
            Phase::Ready => IconName::Circle,
            Phase::Running { .. } => IconName::Play,
            Phase::Paused { .. } => IconName::Pause,
            // Ran its full length.
            Phase::Stopped { .. } if slot.time_up_at.is_some() => IconName::Check,
            Phase::Stopped { .. } => IconName::Square,
        };
        let (state, menu_state) = (self.state.clone(), self.state.clone());
        SidebarMenuItem::new(slot.plan.title.clone())
            .id(("slot", id))
            .icon(icon)
            .accessibility_label(spoken)
            .active(selected)
            .suffix(move |_, _| {
                h_flex()
                    .gap_0p5()
                    .child(Label::new(status.clone()).text_sm())
                    .when(selected, |this| {
                        this.child(
                            Button::new("edit-slot")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Pencil)
                                .accessibility_label("Edit this slot")
                                .tooltip_with_action("Edit", &EditSlot, None)
                                .on_click(dispatch(EditSlot)),
                        )
                        .child(
                            Button::new("delete-slot")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Trash)
                                .accessibility_label("Delete this slot")
                                .tooltip_with_action("Delete", &DeleteSlot, None)
                                .on_click(dispatch(DeleteSlot)),
                        )
                    })
            })
            .context_menu(move |menu, _, cx| {
                // The menu's actions work on the selected slot, so select the one clicked.
                select(&menu_state, id, cx);
                menu.menu("Edit…", Box::new(EditSlot))
                    .menu("Move up", Box::new(MoveSlotUp))
                    .menu("Move down", Box::new(MoveSlotDown))
                    .separator()
                    .menu("Delete", Box::new(DeleteSlot))
            })
            .on_click(move |event, _, cx| {
                select(&state, id, cx);
                if event.click_count() == 2 && is_ready {
                    state.update(cx, |state, cx| state.apply(id, Command::Toggle, cx));
                }
            })
    }

    /// Something that adds slots when clicked, and can be taken off the list.
    fn preset_item(
        &self,
        key: (&'static str, usize),
        icon: IconName,
        title: String,
        detail: String,
        add: fn(&mut TimerState, usize, &mut Context<TimerState>),
        remove: fn(&mut TimerState, usize, &mut Context<TimerState>),
    ) -> SidebarMenuItem {
        let ix = key.1;
        let (adding, removing) = (self.state.clone(), self.state.clone());
        let remove_label = format!("Remove {title} from presets");
        SidebarMenuItem::new(title.clone())
            .id(key)
            .icon(icon)
            .accessibility_label(format!("Add {title}, {detail}"))
            .suffix(move |_, cx| {
                let removing = removing.clone();
                let quiet = theme::tokens(cx).quiet;
                h_flex()
                    .gap_0p5()
                    .child(Label::new(detail.clone()).text_sm().text_color(quiet))
                    .child(
                        Button::new("remove")
                            .ghost()
                            .xsmall()
                            .icon(IconName::X)
                            .text_color(quiet)
                            .accessibility_label(remove_label.clone())
                            .tooltip("Remove from presets")
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                removing.update(cx, |state, cx| remove(state, ix, cx))
                            }),
                    )
            })
            .on_click(move |_, _, cx| adding.update(cx, |state, cx| add(state, ix, cx)))
    }
}

fn select(state: &Entity<TimerState>, id: u64, cx: &mut App) {
    state.update(cx, |state, cx| {
        state.edit_session(cx, |s| s.selected = Some(id))
    });
}

/// A click handler that runs an action, stopping there so the row behind is not clicked too.
fn dispatch(
    action: impl gpui_kit::Action + Clone,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window, cx| {
        cx.stop_propagation();
        window.dispatch_action(Box::new(action.clone()), cx)
    }
}

impl Render for Sidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let session = state.session();
        let sharing = state.share().is_some();
        let slots: Vec<_> = session
            .slots
            .iter()
            .map(|slot| self.slot_item(slot, session.selected == Some(slot.id)))
            .collect();
        let has_slots = !slots.is_empty();
        let presets = state.presets().iter().enumerate().map(|(ix, plan)| {
            self.preset_item(
                ("preset", ix),
                IconName::Plus,
                plan.title.clone(),
                length(plan.duration_secs),
                |state, ix, cx| state.use_preset(ix, cx),
                |state, ix, cx| state.remove_preset(ix, cx),
            )
        });
        let agendas = state.agendas().iter().enumerate().map(|(ix, agenda)| {
            let count = match agenda.slots.len() {
                1 => "1 slot".to_string(),
                n => format!("{n} slots"),
            };
            self.preset_item(
                ("agenda", ix),
                IconName::ListPlus,
                agenda.name.clone(),
                count,
                |state, ix, cx| state.use_agenda(ix, cx),
                |state, ix, cx| state.remove_agenda(ix, cx),
            )
        });
        let mut presets: Vec<_> = presets.chain(agendas).collect();
        if presets.is_empty() {
            presets.push(SidebarMenuItem::new("No presets saved").disable(true));
        }
        let slots = if has_slots {
            slots
        } else {
            vec![SidebarMenuItem::new("No time slots yet").disable(true)]
        };

        KitSidebar::new("sidebar")
            .collapsible(SidebarCollapsible::None)
            .w(relative(1.))
            .border_0()
            .header(
                h_flex()
                    .w_full()
                    .px_2()
                    .justify_between()
                    .child(Label::new("Timer App").text_size(px(17.)).font_semibold())
                    .child(
                        Button::new("new-slot")
                            .primary()
                            .small()
                            .icon(IconName::Plus)
                            .accessibility_label("New time slot")
                            .tooltip_with_action("New time slot", &NewSlot, None)
                            .on_click(dispatch(NewSlot)),
                    ),
            )
            .child(
                SidebarGroup::new("Current")
                    .suffix(move |_, _| {
                        h_flex()
                            .gap_1()
                            .when(has_slots, |this| {
                                this.child(
                                    Button::new("clear-slots")
                                        .ghost()
                                        .xsmall()
                                        .label("Clear")
                                        .tooltip("Remove every slot")
                                        .on_click(dispatch(ClearSlots)),
                                )
                            })
                            .child(
                                Button::new("connect")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Wifi)
                                    .label(if sharing { "Sharing" } else { "Connect" })
                                    .selected(sharing)
                                    .tooltip_with_action(
                                        "Control this from a phone",
                                        &Connect,
                                        None,
                                    )
                                    .on_click(dispatch(Connect)),
                            )
                    })
                    .child(SidebarMenu::new().children(slots)),
            )
            .child(SidebarGroup::new("Presets").child(SidebarMenu::new().children(presets)))
    }
}
