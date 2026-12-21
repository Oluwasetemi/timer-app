//! What every window shows, and the only place it changes.

use std::{net::IpAddr, path::PathBuf, time::Duration};

use gpui_kit::{AppContext as _, ClipboardItem, Context, EventEmitter, SharedString, Task};
use timer_core::{
    Command, Direction, Millis, SavedAgenda, Session, Slot, SlotPlan, chapters, now,
    share::{self, Share},
    store::{Saved, Store},
};

use crate::notify;

/// Often enough that a second never appears late.
const TICK: Duration = Duration::from_millis(100);

/// A short message for the main window to show.
#[derive(Clone, Debug)]
pub struct Notice {
    pub text: SharedString,
    pub is_error: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChapterFile {
    Text,
    WebVtt,
}

pub struct TimerState {
    saved: Saved,
    store: Store,
    share: Option<Share>,
    remote: Option<Task<()>>,
    ticker: Option<Task<()>>,
    /// What was last drawn, so a tick redraws only when something would look different.
    drawn: Option<(u64, bool, u64)>,
    /// Problems from before there was a window to show them.
    pending: Vec<Notice>,
    save_failed: bool,
}

impl EventEmitter<Notice> for TimerState {}

impl TimerState {
    pub fn new(store: Store, cx: &mut Context<Self>) -> Self {
        let (mut saved, problem) = store.load();
        // Anything that ran out while the app was closed is in overtime, but not news.
        saved.session.tick(now());
        let mut this = Self {
            saved,
            store,
            share: None,
            remote: None,
            ticker: None,
            drawn: None,
            pending: Vec::new(),
            save_failed: false,
        };
        this.pending.extend(problem.map(|text| Notice {
            text: text.into(),
            is_error: true,
        }));
        this.keep_ticking(cx);
        this
    }

    pub fn session(&self) -> &Session {
        &self.saved.session
    }

    pub fn presets(&self) -> &[SlotPlan] {
        &self.saved.presets
    }

    pub fn agendas(&self) -> &[SavedAgenda] {
        &self.saved.agendas
    }

    pub fn dark(&self) -> Option<bool> {
        self.saved.dark
    }

    pub fn set_dark(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.saved.dark = Some(dark);
        self.changed(cx);
    }

    /// Messages from before the window opened.
    pub fn take_pending(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.pending)
    }

    // Slots

    pub fn edit_session<R>(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Session) -> R,
    ) -> R {
        let result = edit(&mut self.saved.session);
        self.changed(cx);
        result
    }

    pub fn apply(&mut self, id: u64, command: Command, cx: &mut Context<Self>) {
        self.edit_session(cx, |s| s.apply(id, command, now()));
    }

    pub fn apply_to_selected(&mut self, command: Command, cx: &mut Context<Self>) {
        if let Some(id) = self.session().selected().map(|s| s.id) {
            self.apply(id, command, cx);
        }
    }

    /// For the projector and phones, which act on what they are showing.
    pub fn apply_on_air(&mut self, command: Command, cx: &mut Context<Self>) {
        if let Some(id) = self.session().on_air().map(|s| s.id) {
            self.apply(id, command, cx);
        }
    }

    pub fn flip_direction(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(mut plan) = self.session().slot(id).map(|s| s.plan.clone()) {
            plan.direction = plan.direction.flipped();
            self.edit_session(cx, |s| s.edit(id, plan));
        }
    }

    // Presets and agendas

    pub fn add_preset(&mut self, plan: SlotPlan, cx: &mut Context<Self>) {
        if !self.saved.presets.contains(&plan) {
            self.saved.presets.push(plan);
            self.changed(cx);
        }
    }

    /// Add a slot from a preset.
    pub fn use_preset(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(plan) = self.saved.presets.get(ix).cloned() {
            self.edit_session(cx, |s| s.add(plan));
        }
    }

    pub fn remove_preset(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.saved.presets.len() {
            self.saved.presets.remove(ix);
            self.changed(cx);
        }
    }

    /// Save the current slots under `name`, replacing an agenda that already has it.
    pub fn save_agenda(&mut self, name: String, cx: &mut Context<Self>) {
        let slots = self.session().plans();
        let agenda = SavedAgenda { name, slots };
        let text = format!("Saved “{}” to Presets.", agenda.name);
        match self
            .saved
            .agendas
            .iter_mut()
            .find(|a| a.name == agenda.name)
        {
            Some(existing) => *existing = agenda,
            None => self.saved.agendas.push(agenda),
        }
        self.changed(cx);
        self.say(text, cx);
    }

    pub fn remove_agenda(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.saved.agendas.len() {
            self.saved.agendas.remove(ix);
            self.changed(cx);
        }
    }

    /// Add a saved agenda's slots after the current ones.
    pub fn use_agenda(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(agenda) = self.saved.agendas.get(ix).cloned() {
            self.edit_session(cx, |s| {
                for plan in agenda.slots {
                    s.add(plan);
                }
            });
        }
    }

    // Chapters

    pub fn copy_chapters(&mut self, cx: &mut Context<Self>) {
        let (chapters, basis) = chapters::chapters(self.session());
        if chapters.is_empty() {
            return self.complain("Add a time slot first. Chapters are made from them.", cx);
        }
        cx.write_to_clipboard(ClipboardItem::new_string(chapters::to_text(&chapters)));
        self.say(
            match basis {
                chapters::Basis::Recorded => "Copied chapters, timed from when each slot started.",
                chapters::Basis::Planned => {
                    "Copied chapters, timed from the planned lengths. Nothing has started yet."
                }
            },
            cx,
        );
    }

    pub fn export_chapters(&mut self, file: ChapterFile, cx: &mut Context<Self>) {
        let (chapters, _) = chapters::chapters(self.session());
        if chapters.is_empty() {
            return self.complain("Add a time slot first. Chapters are made from them.", cx);
        }
        let (name, contents) = match file {
            ChapterFile::Text => ("chapters.txt", chapters::to_text(&chapters)),
            ChapterFile::WebVtt => ("chapters.vtt", chapters::to_webvtt(&chapters)),
        };
        let folder = timer_core::store::documents_dir();
        let chosen = cx.prompt_for_new_path(&folder, Some(name));
        cx.spawn(async move |this, cx| {
            let result = match chosen.await {
                Ok(Ok(Some(path))) => {
                    cx.background_spawn(async move { write(path, contents) })
                        .await
                }
                Ok(Err(err)) => Err(format!("The save window could not open: {err}.")),
                // Cancelled.
                _ => return,
            };
            let _ = this.update(cx, |this, cx| match result {
                Ok(text) => this.say(text, cx),
                Err(text) => this.complain(text, cx),
            });
        })
        .detach();
    }

    // Wi-Fi

    pub fn share(&self) -> Option<&Share> {
        self.share.as_ref()
    }

    pub fn start_sharing(&mut self, cx: &mut Context<Self>) {
        if self.share.is_some() {
            return;
        }
        match share::local_ip() {
            Some(ip) => self.start_sharing_on(ip, share::PORT, cx),
            None => self.complain(
                "This computer is not on a network. Join one, then try again.",
                cx,
            ),
        }
    }

    /// Share on one address. Tests use the loopback one, which nothing else can reach.
    pub fn start_sharing_on(&mut self, ip: IpAddr, port: u16, cx: &mut Context<Self>) {
        match Share::start(ip, port) {
            Ok((share, commands)) => {
                share.publish(self.session().on_air());
                self.share = Some(share);
                self.remote = Some(cx.spawn(async move |this, cx| {
                    while let Ok(command) = commands.recv().await {
                        let applied = this.update(cx, |this, cx| this.apply_on_air(command, cx));
                        if applied.is_err() {
                            break;
                        }
                    }
                }));
                cx.notify();
            }
            Err(err) => self.complain(format!("Sharing could not start: {err}."), cx),
        }
    }

    pub fn stop_sharing(&mut self, cx: &mut Context<Self>) {
        self.share = None;
        self.remote = None;
        cx.notify();
    }

    // Plumbing

    fn say(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        cx.emit(Notice {
            text: text.into(),
            is_error: false,
        });
    }

    fn complain(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        cx.emit(Notice {
            text: text.into(),
            is_error: true,
        });
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        match self.store.save(&self.saved) {
            Ok(()) => self.save_failed = false,
            // Say so once, not on every change until it is fixed.
            Err(_) if self.save_failed => {}
            Err(err) => {
                self.save_failed = true;
                self.complain(format!("Your changes are not being saved: {err}."), cx);
            }
        }
        if let Some(share) = &self.share {
            share.publish(self.session().on_air());
        }
        self.keep_ticking(cx);
        cx.notify();
    }

    /// Tick while something runs, and not at all otherwise.
    fn keep_ticking(&mut self, cx: &mut Context<Self>) {
        if self.ticker.is_some() || !self.session().is_running() {
            return;
        }
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                match this.update(cx, |this, cx| this.tick(now(), cx)) {
                    Ok(true) => {}
                    _ => break,
                }
            }
        }));
    }

    /// Returns whether anything is still running.
    pub fn tick(&mut self, now: Millis, cx: &mut Context<Self>) -> bool {
        let time_up = self.saved.session.tick(now);
        for title in &time_up {
            notify::time_up(title, cx);
        }
        let running = self.session().is_running();
        if !running {
            self.ticker = None;
        }
        if !time_up.is_empty() {
            self.changed(cx);
            return running;
        }
        let drawn = self
            .session()
            .on_air()
            .map(|s: &Slot| (s.display_secs(now), s.is_alarm(now)))
            .map(|(secs, alarm)| (secs, alarm, self.session().spent_secs(now)));
        if drawn != self.drawn {
            self.drawn = drawn;
            cx.notify();
        }
        running
    }
}

fn write(path: PathBuf, contents: String) -> Result<String, String> {
    match std::fs::write(&path, contents) {
        Ok(()) => Ok(format!("Saved chapters to {}.", path.display())),
        Err(err) => Err(format!(
            "Chapters could not be saved to {}: {err}.",
            path.display()
        )),
    }
}

/// How a direction is described beside a slot's length.
pub fn direction_word(direction: Direction) -> &'static str {
    match direction {
        Direction::Down => "Counts down from",
        Direction::Up => "Counts up to",
    }
}
