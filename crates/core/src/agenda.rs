//! The list of slots being worked through, and the agendas saved from it.

use serde::{Deserialize, Serialize};

use crate::slot::{Millis, Phase, Slot, SlotPlan};

/// Something to do to a slot. The window, its shortcuts and a phone all send these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Command {
    /// Start, pause, continue or restart: whichever comes next for the slot.
    Toggle,
    Pause,
    Continue,
    Stop,
    /// Back to full time, not running.
    Reset,
    /// Back to full time, running.
    Restart,
    /// End this slot and start the one after it.
    Next,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedAgenda {
    pub name: String,
    pub slots: Vec<SlotPlan>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub slots: Vec<Slot>,
    /// The slot on the stage.
    pub selected: Option<u64>,
    next_id: u64,
}

impl Session {
    pub fn slot(&self, id: u64) -> Option<&Slot> {
        self.slots.iter().find(|s| s.id == id)
    }

    fn slot_mut(&mut self, id: u64) -> Option<&mut Slot> {
        self.slots.iter_mut().find(|s| s.id == id)
    }

    fn index(&self, id: u64) -> Option<usize> {
        self.slots.iter().position(|s| s.id == id)
    }

    pub fn selected(&self) -> Option<&Slot> {
        self.selected.and_then(|id| self.slot(id))
    }

    /// What an audience sees: the running slot, else the selected one. Looking through the list
    /// must not change the projector while something is running.
    pub fn on_air(&self) -> Option<&Slot> {
        self.slots
            .iter()
            .find(|s| s.is_running())
            .or_else(|| self.selected())
    }

    pub fn is_running(&self) -> bool {
        self.slots.iter().any(Slot::is_running)
    }

    /// Add a slot to the end. The first one is selected, ready to start.
    pub fn add(&mut self, plan: SlotPlan) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.slots.push(Slot::new(id, plan));
        if self.selected().is_none() {
            self.selected = Some(id);
        }
        id
    }

    pub fn edit(&mut self, id: u64, plan: SlotPlan) {
        if let Some(slot) = self.slot_mut(id) {
            slot.plan = plan;
        }
    }

    /// Remove a slot, selecting its neighbour if it was on the stage.
    pub fn remove(&mut self, id: u64) {
        let Some(ix) = self.index(id) else { return };
        self.slots.remove(ix);
        if self.selected == Some(id) {
            self.selected = self
                .slots
                .get(ix)
                .or_else(|| self.slots.last())
                .map(|s| s.id);
        }
    }

    pub fn clear(&mut self) {
        self.slots.clear();
        self.selected = None;
    }

    /// Move a slot `by` places, stopping at either end.
    pub fn shift(&mut self, id: u64, by: isize) {
        if let Some(ix) = self.index(id) {
            let to = ix.saturating_add_signed(by).min(self.slots.len() - 1);
            let slot = self.slots.remove(ix);
            self.slots.insert(to, slot);
        }
    }

    /// Select the slot `by` places from the selected one.
    pub fn select_by(&mut self, by: isize) {
        if self.slots.is_empty() {
            return;
        }
        let ix = match self.selected.and_then(|id| self.index(id)) {
            Some(ix) => ix.saturating_add_signed(by).min(self.slots.len() - 1),
            None => 0,
        };
        self.selected = Some(self.slots[ix].id);
    }

    pub fn apply(&mut self, id: u64, command: Command, now: Millis) {
        let Some(slot) = self.slot_mut(id) else {
            return;
        };
        match command {
            Command::Toggle => match slot.phase {
                Phase::Running { .. } => slot.pause(now),
                Phase::Paused { .. } => self.resume(id, now),
                _ => self.start(id, now),
            },
            Command::Pause => slot.pause(now),
            Command::Continue => self.resume(id, now),
            Command::Stop => slot.stop(now),
            Command::Reset => slot.reset(),
            Command::Restart => self.start(id, now),
            Command::Next => {
                let next = self.index(id).and_then(|ix| self.slots.get(ix + 1));
                if let Some(next) = next.map(|s| s.id) {
                    if let Some(slot) = self.slot_mut(id) {
                        slot.stop(now);
                    }
                    self.start(next, now);
                }
            }
        }
    }

    fn start(&mut self, id: u64, now: Millis) {
        self.stop_others(id, now);
        if let Some(slot) = self.slot_mut(id) {
            slot.start(now);
            self.selected = Some(id);
        }
    }

    fn resume(&mut self, id: u64, now: Millis) {
        if matches!(self.slot(id).map(|s| s.phase), Some(Phase::Paused { .. })) {
            self.stop_others(id, now);
            if let Some(slot) = self.slot_mut(id) {
                slot.resume(now);
                self.selected = Some(id);
            }
        }
    }

    /// One slot runs at a time: there is one stage and one speaker.
    fn stop_others(&mut self, id: u64, now: Millis) {
        for slot in &mut self.slots {
            if slot.id != id && slot.is_running() {
                slot.stop(now);
            }
        }
    }

    /// Note any slot whose time just ran out, returning their titles. They keep running.
    pub fn tick(&mut self, now: Millis) -> Vec<String> {
        self.slots
            .iter_mut()
            .filter_map(|s| s.tick(now).then(|| s.plan.title.clone()))
            .collect()
    }

    /// The slots that have been started, in the order they were.
    pub fn so_far(&self) -> Vec<&Slot> {
        let mut slots: Vec<&Slot> = self
            .slots
            .iter()
            .filter(|s| s.started_at.is_some())
            .collect();
        slots.sort_by_key(|s| s.started_at);
        slots
    }

    /// The time spent in slots so far, in seconds.
    pub fn spent_secs(&self, now: Millis) -> u64 {
        self.slots.iter().map(|s| s.elapsed_ms(now)).sum::<u64>() / 1000
    }

    pub fn planned_secs(&self) -> u64 {
        self.slots
            .iter()
            .map(|s| u64::from(s.plan.duration_secs))
            .sum()
    }

    pub fn plans(&self) -> Vec<SlotPlan> {
        self.slots.iter().map(|s| s.plan.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slot::Direction;

    const T0: Millis = 1_700_000_000_000;

    fn session(titles: &[&str]) -> (Session, Vec<u64>) {
        let mut session = Session::default();
        let ids = titles
            .iter()
            .map(|t| session.add(SlotPlan::new(*t, 60, Direction::Down)))
            .collect();
        (session, ids)
    }

    #[test]
    fn toggle_walks_through_start_pause_continue_and_restart() {
        let (mut s, ids) = session(&["A"]);
        s.apply(ids[0], Command::Toggle, T0);
        assert!(s.slots[0].is_running());
        s.apply(ids[0], Command::Toggle, T0 + 5000);
        assert_eq!(s.slots[0].phase, Phase::Paused { banked: 5000 });
        s.apply(ids[0], Command::Toggle, T0 + 9000);
        assert_eq!(s.slots[0].elapsed_ms(T0 + 10_000), 6000);
        s.apply(ids[0], Command::Stop, T0 + 10_000);
        s.apply(ids[0], Command::Toggle, T0 + 20_000);
        assert_eq!(s.slots[0].elapsed_ms(T0 + 20_000), 0);
    }

    #[test]
    fn starting_one_slot_stops_the_running_one() {
        let (mut s, ids) = session(&["A", "B"]);
        s.apply(ids[0], Command::Toggle, T0);
        s.apply(ids[1], Command::Toggle, T0 + 4000);
        assert_eq!(s.slots[0].phase, Phase::Stopped { banked: 4000 });
        assert_eq!(s.slots[0].ended_at, Some(T0 + 4000));
        assert_eq!(s.selected, Some(ids[1]));
    }

    #[test]
    fn next_moves_on_and_stays_put_at_the_end() {
        let (mut s, ids) = session(&["A", "B"]);
        s.apply(ids[0], Command::Toggle, T0);
        s.apply(ids[0], Command::Next, T0 + 1000);
        assert!(s.slots[0].is_stopped() && s.slots[1].is_running());
        s.apply(ids[1], Command::Next, T0 + 2000);
        assert!(s.slots[1].is_running());
    }

    #[test]
    fn browsing_does_not_change_what_is_on_air() {
        let (mut s, ids) = session(&["A", "B"]);
        s.apply(ids[0], Command::Toggle, T0);
        s.select_by(1);
        assert_eq!(s.selected, Some(ids[1]));
        assert_eq!(s.on_air().unwrap().id, ids[0]);
        s.apply(ids[0], Command::Pause, T0);
        assert_eq!(s.on_air().unwrap().id, ids[1]);
    }

    #[test]
    fn so_far_follows_the_order_slots_were_started() {
        let (mut s, ids) = session(&["A", "B", "C"]);
        s.apply(ids[2], Command::Toggle, T0);
        s.apply(ids[0], Command::Toggle, T0 + 1000);
        let titles: Vec<_> = s.so_far().iter().map(|s| s.plan.title.clone()).collect();
        assert_eq!(titles, ["C", "A"]);
        s.apply(ids[2], Command::Reset, T0 + 2000);
        assert_eq!(s.so_far().len(), 1);
    }

    #[test]
    fn moving_and_removing_keep_a_sensible_selection() {
        let (mut s, ids) = session(&["A", "B", "C"]);
        s.shift(ids[0], 5);
        assert_eq!(s.slots.last().unwrap().id, ids[0]);
        s.shift(ids[0], -9);
        assert_eq!(s.slots[0].id, ids[0]);
        s.remove(ids[0]);
        assert_eq!(s.selected, Some(ids[1]));
        s.remove(ids[1]);
        s.remove(ids[2]);
        assert_eq!(s.selected, None);
        s.select_by(1);
    }
}
