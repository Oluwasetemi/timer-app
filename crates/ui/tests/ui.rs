//! The main window, driven the way a person drives it.

use std::{
    io::{Read as _, Write as _},
    net::{Ipv4Addr, TcpStream},
};

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, MouseButton, TestAppContext, Window,
    WindowBounds, WindowOptions,
    component::WindowExt as _,
    px, size,
    test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _},
};
use timer_core::{
    Command, Direction, Phase, SlotPlan, now,
    store::{Saved, Store},
};
use timer_ui::{TimerState, Workspace, actions};

struct Harness {
    window: AnyWindowHandle,
    workspace: Entity<Workspace>,
    state: Entity<TimerState>,
}

async fn open(cx: &mut TestAppContext, saved: Saved) -> Harness {
    cx.update(timer_ui::init);
    let store = Store::in_memory();
    store.save(&saved).expect("saved");
    let state = cx.update(|cx| cx.new(|cx| TimerState::new(store, cx)));
    state.update(cx, |state, cx| {
        state.edit_session(cx, |s| *s = saved.session)
    });
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1180.), px(740.)),
        ))),
        ..Default::default()
    };
    let shown = state.clone();
    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Workspace::new(shown, window, cx))
            })
        })
        .await
        .expect("a window");
    Harness {
        window,
        workspace,
        state,
    }
}

impl Harness {
    /// Do something in the window, then let it settle and draw.
    fn act(&self, cx: &mut TestAppContext, act: impl FnOnce(&mut Window, &mut App)) {
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            act(window, cx);
        })
        .expect("the window is open");
        cx.run_until_parked();
        cx.update_window(self.window, |_, window, cx| window.render_frame(cx))
            .expect("the window is open");
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        self.act(cx, |window, cx| window.press(key, cx));
    }

    fn click(&self, cx: &mut TestAppContext, id: &'static str) {
        self.act(cx, |window, cx| window.click(id, cx));
    }

    fn click_label(&self, cx: &mut TestAppContext, label: &str) {
        self.act(cx, |window, cx| {
            let at = window.find_by_label(label).bounds().center();
            window.pointer_move(at, None, cx);
            window.pointer_down(at, MouseButton::Left, cx);
            window.pointer_up(at, MouseButton::Left, cx);
        });
    }

    fn type_text(&self, cx: &mut TestAppContext, text: &str) {
        self.act(cx, |window, cx| window.input(text, cx));
    }

    fn has_dialog(&self, cx: &mut TestAppContext) -> bool {
        cx.update_window(self.window, |_, window, cx| window.has_active_dialog(cx))
            .expect("the window is open")
    }

    fn phase(&self, cx: &mut TestAppContext, ix: usize) -> Phase {
        self.state
            .read_with(cx, |state, _| state.session().slots[ix].phase)
    }

    fn titles(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.state.read_with(cx, |state, _| {
            let slots = &state.session().slots;
            slots.iter().map(|s| s.plan.title.clone()).collect()
        })
    }
}

fn two_slots() -> Saved {
    let mut saved = Saved::default();
    let first = saved
        .session
        .add(SlotPlan::new("Welcome", 300, Direction::Down));
    saved
        .session
        .add(SlotPlan::new("Talk", 1200, Direction::Down));
    saved.session.selected = Some(first);
    saved
}

#[gpui_kit::test]
async fn space_starts_pauses_and_continues(cx: &mut TestAppContext) {
    let h = open(cx, two_slots()).await;
    h.press(cx, "space");
    assert!(matches!(h.phase(cx, 0), Phase::Running { .. }));
    h.press(cx, "space");
    assert!(matches!(h.phase(cx, 0), Phase::Paused { .. }));
    h.press(cx, "space");
    assert!(matches!(h.phase(cx, 0), Phase::Running { .. }));
}

#[gpui_kit::test]
async fn space_still_works_after_clicking_a_button(cx: &mut TestAppContext) {
    let h = open(cx, two_slots()).await;
    h.click(cx, "toggle-timer");
    assert!(matches!(h.phase(cx, 0), Phase::Running { .. }));
    h.click(cx, "stop-timer");
    assert!(matches!(h.phase(cx, 0), Phase::Stopped { .. }));
    h.press(cx, "space");
    assert!(
        matches!(h.phase(cx, 0), Phase::Running { .. }),
        "space should restart the slot, not press Stop again"
    );
}

#[gpui_kit::test]
async fn reset_returns_a_slot_to_its_start(cx: &mut TestAppContext) {
    let h = open(cx, two_slots()).await;
    h.press(cx, "space");
    h.click(cx, "reset-timer");
    assert_eq!(h.phase(cx, 0), Phase::Ready);
}

#[gpui_kit::test]
async fn a_new_slot_counts_down_unless_told_otherwise(cx: &mut TestAppContext) {
    let h = open(cx, Saved::default()).await;
    h.click(cx, "first-slot");
    assert!(h.has_dialog(cx));
    h.type_text(cx, "Opening remarks");
    h.press(cx, "tab");
    h.press(cx, "tab");
    h.type_text(cx, "5");
    h.press(cx, "enter");
    assert!(!h.has_dialog(cx));
    h.state.read_with(cx, |state, _| {
        let plan = &state.session().slots[0].plan;
        assert_eq!(plan.title, "Opening remarks");
        assert_eq!(plan.duration_secs, 300);
        assert_eq!(plan.direction, Direction::Down);
        assert!(
            state.session().slots[0].phase == Phase::Ready,
            "typing a space started it"
        );
    });
}

#[gpui_kit::test]
async fn an_incomplete_slot_keeps_the_dialog_open(cx: &mut TestAppContext) {
    let h = open(cx, Saved::default()).await;
    h.press(cx, "secondary-n");
    h.press(cx, "enter");
    assert!(h.has_dialog(cx));
    h.type_text(cx, "Untimed");
    h.press(cx, "enter");
    assert!(h.has_dialog(cx), "a slot needs a length");
    assert!(h.titles(cx).is_empty());
    h.press(cx, "escape");
    assert!(!h.has_dialog(cx));
}

#[gpui_kit::test]
async fn the_direction_can_be_switched(cx: &mut TestAppContext) {
    let h = open(cx, two_slots()).await;
    h.click(cx, "flip-direction");
    h.state.read_with(cx, |state, _| {
        assert_eq!(state.session().slots[0].plan.direction, Direction::Up)
    });
}

#[gpui_kit::test]
async fn deleting_a_started_slot_asks_first(cx: &mut TestAppContext) {
    let h = open(cx, two_slots()).await;
    h.press(cx, "secondary-backspace");
    assert_eq!(h.titles(cx), ["Talk"], "one that never ran goes at once");

    h.press(cx, "down");
    h.press(cx, "space");
    h.press(cx, "secondary-backspace");
    assert!(h.has_dialog(cx));
    assert_eq!(h.titles(cx), ["Talk"]);
    h.press(cx, "enter");
    assert!(h.titles(cx).is_empty());
}

#[gpui_kit::test]
async fn presets_add_slots(cx: &mut TestAppContext) {
    let h = open(cx, Saved::default()).await;
    h.click_label(cx, "Add Talk, 20 min");
    h.click_label(cx, "Add Q&A, 5 min");
    assert_eq!(h.titles(cx), ["Talk", "Q&A"]);
}

#[gpui_kit::test]
async fn slots_are_saved_and_reused_as_an_agenda(cx: &mut TestAppContext) {
    let h = open(cx, two_slots()).await;
    h.click(cx, "save-agenda");
    h.type_text(cx, "Friday");
    h.press(cx, "enter");
    assert!(!h.has_dialog(cx));
    h.click_label(cx, "Add Friday, 2 slots");
    assert_eq!(h.titles(cx), ["Welcome", "Talk", "Welcome", "Talk"]);

    // The same name again is only replaced once confirmed.
    h.press(cx, "secondary-s");
    h.type_text(cx, "Friday");
    h.press(cx, "enter");
    assert!(h.has_dialog(cx));
    h.press(cx, "enter");
    assert!(!h.has_dialog(cx));
    h.state.read_with(cx, |state, _| {
        assert_eq!(state.agendas().len(), 1);
        assert_eq!(state.agendas()[0].slots.len(), 4);
    });
}

#[gpui_kit::test]
async fn slots_are_selected_and_moved_from_the_keyboard(cx: &mut TestAppContext) {
    let h = open(cx, two_slots()).await;
    h.press(cx, "down");
    h.press(cx, "alt-up");
    assert_eq!(h.titles(cx), ["Talk", "Welcome"]);
    h.press(cx, "space");
    assert!(
        matches!(h.phase(cx, 0), Phase::Running { .. }),
        "the moved slot is still the selected one"
    );
}

#[gpui_kit::test]
async fn chapters_are_copied(cx: &mut TestAppContext) {
    let h = open(cx, two_slots()).await;
    h.press(cx, "secondary-shift-c");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("0:00 Welcome\n5:00 Talk\n"));
}

#[gpui_kit::test]
async fn full_screen_controls_what_it_shows(cx: &mut TestAppContext) {
    let mut saved = two_slots();
    let talk = saved.session.slots[1].id;
    saved.session.apply(talk, Command::Toggle, now());
    let h = open(cx, saved).await;
    // The first slot is selected, but the second is the one running and so the one on screen.
    h.press(cx, "secondary-shift-f");
    h.workspace
        .read_with(cx, |w, _| assert!(w.is_full_screen()));
    h.press(cx, "space");
    assert!(matches!(h.phase(cx, 1), Phase::Paused { .. }));
    assert_eq!(h.phase(cx, 0), Phase::Ready);
    h.press(cx, "escape");
    h.workspace
        .read_with(cx, |w, _| assert!(!w.is_full_screen()));
}

#[gpui_kit::test]
async fn the_projector_opens_once_and_closes(cx: &mut TestAppContext) {
    let h = open(cx, two_slots()).await;
    h.press(cx, "secondary-shift-p");
    assert_eq!(cx.windows().len(), 2);
    h.press(cx, "secondary-shift-p");
    assert_eq!(cx.windows().len(), 1);
    h.press(cx, "secondary-shift-p");
    assert_eq!(cx.windows().len(), 2);
}

/// Send a request to the shared page and return the whole reply.
fn request(url: &str, path: &str, token: &str, body: &str) -> String {
    let host = url.trim_start_matches("http://");
    let mut stream = TcpStream::connect(host).expect("the page is being served");
    write!(
        stream,
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .expect("sent");
    let mut reply = String::new();
    stream.read_to_string(&mut reply).expect("a reply");
    reply
}

#[gpui_kit::test]
async fn a_paired_phone_controls_the_slot_on_screen(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let h = open(cx, two_slots()).await;
    let (url, code) = h.state.update(cx, |state, cx| {
        state.start_sharing_on(Ipv4Addr::LOCALHOST.into(), 0, cx);
        let share = state.share().expect("sharing");
        (share.url(), share.code().to_string())
    });
    let reply = request(&url, "/pair", "", &format!(r#"{{"code":"{code}"}}"#));
    let token = reply
        .split_once(r#""token":""#)
        .and_then(|(_, rest)| rest.split_once('"'))
        .expect("a token")
        .0;
    let reply = request(&url, "/command", token, r#"{"command":"toggle"}"#);
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    cx.run_until_parked();
    assert!(matches!(h.phase(cx, 0), Phase::Running { .. }));

    h.state.update(cx, |state, cx| state.stop_sharing(cx));
    h.state
        .read_with(cx, |state, _| assert!(state.share().is_none()));
}

#[gpui_kit::test]
async fn every_listed_shortcut_has_a_key(cx: &mut TestAppContext) {
    let h = open(cx, Saved::default()).await;
    h.act(cx, |window, _| {
        for (_, rows) in actions::shortcuts() {
            for (label, action) in rows {
                assert!(
                    gpui_kit::component::kbd::Kbd::binding_for_action(
                        action.as_ref(),
                        Some(actions::CONTEXT),
                        window,
                    )
                    .is_some(),
                    "{label} has no key"
                );
            }
        }
    });
}
