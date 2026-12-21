//! One time slot: a title, a length, a counting direction, and where it has got to.

use serde::{Deserialize, Serialize};

/// Unix milliseconds.
pub type Millis = i64;

/// When the warnings land, as (percent of the slot elapsed, seconds the warning holds).
pub const WARNINGS: [(u64, u64); 3] = [(50, 3), (75, 5), (90, 10)];

/// The longest slot the clock can show: 99:59:59.
pub const MAX_SECS: u32 = 99 * 3600 + 59 * 60 + 59;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// From the full length to zero.
    #[default]
    Down,
    /// From zero to the full length.
    Up,
}

impl Direction {
    pub fn flipped(self) -> Self {
        match self {
            Self::Down => Self::Up,
            Self::Up => Self::Down,
        }
    }
}

/// Where a slot has got to. `banked` is the time it ran before its latest start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "is")]
pub enum Phase {
    #[default]
    Ready,
    Running {
        since: Millis,
        banked: u64,
    },
    Paused {
        banked: u64,
    },
    /// Ended by hand, before its time was up or in overtime. Slots saved as `finished` by
    /// version 0.2, which stopped counting at zero, load as stopped at their full length.
    #[serde(alias = "finished")]
    Stopped {
        banked: u64,
    },
}

/// What is needed to create a slot. Presets and saved agendas are made of these.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotPlan {
    pub title: String,
    pub duration_secs: u32,
    #[serde(default)]
    pub direction: Direction,
}

impl SlotPlan {
    pub fn new(title: impl Into<String>, duration_secs: u32, direction: Direction) -> Self {
        Self {
            title: title.into(),
            duration_secs,
            direction,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub id: u64,
    #[serde(flatten)]
    pub plan: SlotPlan,
    #[serde(default)]
    pub phase: Phase,
    /// When it was first started, kept through pauses. Chapters are timed from this.
    #[serde(default)]
    pub started_at: Option<Millis>,
    #[serde(default)]
    pub ended_at: Option<Millis>,
    /// When its time ran out. It keeps running after that, counting overtime.
    #[serde(default)]
    pub time_up_at: Option<Millis>,
}

impl Slot {
    pub fn new(id: u64, plan: SlotPlan) -> Self {
        Self {
            id,
            plan,
            phase: Phase::Ready,
            started_at: None,
            ended_at: None,
            time_up_at: None,
        }
    }

    pub fn duration_ms(&self) -> u64 {
        u64::from(self.plan.duration_secs) * 1000
    }

    /// How long it has run, overtime included.
    pub fn elapsed_ms(&self, now: Millis) -> u64 {
        match self.phase {
            Phase::Ready => 0,
            // A clock set backwards must not undo time already counted.
            Phase::Running { since, banked } => banked + (now - since).max(0) as u64,
            Phase::Paused { banked } | Phase::Stopped { banked } => banked,
        }
    }

    /// Whether it has run its full length. It may still be running, in overtime.
    pub fn is_time_up(&self, now: Millis) -> bool {
        self.phase != Phase::Ready && self.elapsed_ms(now) >= self.duration_ms()
    }

    /// How long it has run past its length, in whole seconds.
    pub fn overtime_secs(&self, now: Millis) -> u64 {
        match self.phase {
            Phase::Ready => 0,
            _ => self.elapsed_ms(now).saturating_sub(self.duration_ms()) / 1000,
        }
    }

    /// The seconds on the clock face. A countdown rounds up, so it opens on its full length and
    /// reaches zero exactly when time is up. From the first whole second of overtime, either
    /// direction shows the overtime instead, counting up.
    pub fn display_secs(&self, now: Millis) -> u64 {
        let over = self.overtime_secs(now);
        if over > 0 {
            return over;
        }
        let elapsed = self.elapsed_ms(now).min(self.duration_ms());
        match self.plan.direction {
            Direction::Down => (self.duration_ms() - elapsed).div_ceil(1000),
            Direction::Up => elapsed / 1000,
        }
    }

    /// The clock face, such as `04:59`, or `+01:23` in overtime.
    pub fn face(&self, now: Millis) -> String {
        let secs = self.display_secs(now);
        let hours = self.plan.duration_secs >= 3600 || secs >= 3600;
        let sign = if self.overtime_secs(now) > 0 { "+" } else { "" };
        format!("{sign}{}", clock(secs, hours))
    }

    /// How much of the slot has gone, from 0 to 1. Overtime stays at 1.
    pub fn progress(&self, now: Millis) -> f32 {
        match self.duration_ms() {
            _ if self.is_time_up(now) => 1.,
            0 => 0.,
            duration => (self.elapsed_ms(now) as f64 / duration as f64) as f32,
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self.phase, Phase::Running { .. })
    }

    pub fn is_stopped(&self) -> bool {
        matches!(self.phase, Phase::Stopped { .. })
    }

    /// Whether a warning is showing. Every screen works this out from the time alone, so the
    /// window, the projector and a phone turn red together.
    pub fn is_warning(&self, now: Millis) -> bool {
        if !self.is_running() {
            return false;
        }
        let elapsed = self.elapsed_ms(now);
        WARNINGS.iter().any(|(percent, hold)| {
            let at = self.duration_ms() * percent / 100;
            (at..at + hold * 1000).contains(&elapsed)
        })
    }

    /// Red on screen: a warning is showing, or it is running in overtime.
    pub fn is_alarm(&self, now: Millis) -> bool {
        (self.is_running() && self.is_time_up(now)) || self.is_warning(now)
    }

    /// Start from the beginning, whatever came before.
    pub fn start(&mut self, now: Millis) {
        self.phase = Phase::Running {
            since: now,
            banked: 0,
        };
        self.started_at = Some(now);
        self.ended_at = None;
        self.time_up_at = None;
    }

    pub fn pause(&mut self, now: Millis) {
        if self.is_running() {
            self.phase = Phase::Paused {
                banked: self.elapsed_ms(now),
            };
        }
    }

    pub fn resume(&mut self, now: Millis) {
        if let Phase::Paused { banked } = self.phase {
            self.phase = Phase::Running { since: now, banked };
        }
    }

    pub fn stop(&mut self, now: Millis) {
        if matches!(self.phase, Phase::Running { .. } | Phase::Paused { .. }) {
            self.phase = Phase::Stopped {
                banked: self.elapsed_ms(now),
            };
            self.ended_at = Some(now);
        }
    }

    /// Back to not started.
    pub fn reset(&mut self) {
        self.phase = Phase::Ready;
        self.started_at = None;
        self.ended_at = None;
        self.time_up_at = None;
    }

    /// Note when the slot's time ran out, the first time it has. Returns whether it just did.
    /// The slot keeps running, into overtime, until it is stopped.
    pub fn tick(&mut self, now: Millis) -> bool {
        let Phase::Running { since, banked } = self.phase else {
            return false;
        };
        if self.time_up_at.is_some() || !self.is_time_up(now) {
            return false;
        }
        // The true moment, not when it was noticed: the app may have been closed.
        self.time_up_at = Some(since + self.duration_ms().saturating_sub(banked) as Millis);
        true
    }
}

/// `MM:SS`, or `HH:MM:SS` when `with_hours`.
pub fn clock(secs: u64, with_hours: bool) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if with_hours || h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// A length in words: `1 h 5 min`, `45 s`.
pub fn length(secs: u32) -> String {
    let parts: Vec<String> = [
        (secs / 3600, "h"),
        (secs / 60 % 60, "min"),
        (secs % 60, "s"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, unit)| format!("{n} {unit}"))
    .collect();
    if parts.is_empty() {
        "0 s".into()
    } else {
        parts.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: Millis = 1_700_000_000_000;

    fn slot(secs: u32, direction: Direction) -> Slot {
        Slot::new(1, SlotPlan::new("Talk", secs, direction))
    }

    #[test]
    fn counts_down_from_full_to_zero() {
        let mut s = slot(60, Direction::Down);
        assert_eq!(s.display_secs(T0), 60);
        s.start(T0);
        assert_eq!(s.display_secs(T0), 60);
        assert_eq!(s.display_secs(T0 + 1), 60);
        assert_eq!(s.display_secs(T0 + 1000), 59);
        assert_eq!(s.display_secs(T0 + 59_999), 1);
        assert_eq!(s.display_secs(T0 + 60_000), 0);
    }

    #[test]
    fn counts_up_from_zero_to_full() {
        let mut s = slot(60, Direction::Up);
        s.start(T0);
        assert_eq!(s.display_secs(T0 + 999), 0);
        assert_eq!(s.display_secs(T0 + 1000), 1);
        assert_eq!(s.face(T0 + 60_000), "01:00");
        assert_eq!(s.face(T0 + 60_999), "01:00");
    }

    #[test]
    fn keeps_counting_overtime_after_zero_until_stopped() {
        let mut s = slot(60, Direction::Down);
        s.start(T0);
        assert_eq!(s.face(T0 + 60_000), "00:00");
        assert!(s.tick(T0 + 60_000));
        assert!(s.is_running(), "time up does not stop it");
        assert_eq!(s.face(T0 + 60_999), "00:00");
        assert_eq!(s.face(T0 + 61_000), "+00:01");
        assert_eq!(s.face(T0 + 143_000), "+01:23");
        assert!(s.is_alarm(T0 + 143_000));
        assert_eq!(s.progress(T0 + 143_000), 1.);

        s.stop(T0 + 143_500);
        assert_eq!(s.phase, Phase::Stopped { banked: 143_500 });
        assert_eq!(s.ended_at, Some(T0 + 143_500));
        assert_eq!(
            s.face(T0 + 999_000),
            "+01:23",
            "the overtime stays on the face"
        );
        assert!(
            !s.is_alarm(T0 + 999_000),
            "a stopped slot does not stay red"
        );
    }

    #[test]
    fn counting_up_shows_overtime_the_same_way() {
        let mut s = slot(60, Direction::Up);
        s.start(T0);
        assert_eq!(s.face(T0 + 125_000), "+01:05");
    }

    #[test]
    fn overtime_past_an_hour_shows_hours() {
        let mut s = slot(60, Direction::Down);
        s.start(T0);
        assert_eq!(s.face(T0 + 60_000 + 3_661_000), "+01:01:01");
    }

    #[test]
    fn pausing_in_overtime_keeps_it_and_stops_the_red() {
        let mut s = slot(60, Direction::Down);
        s.start(T0);
        s.tick(T0 + 60_000);
        s.pause(T0 + 70_000);
        assert_eq!(s.face(T0 + 500_000), "+00:10");
        assert!(!s.is_alarm(T0 + 500_000));
        s.resume(T0 + 500_000);
        assert_eq!(s.face(T0 + 505_000), "+00:15");
        assert!(!s.tick(T0 + 505_000), "time is up only once");
    }

    #[test]
    fn restarting_clears_the_overtime() {
        let mut s = slot(60, Direction::Down);
        s.start(T0);
        s.tick(T0 + 60_000);
        s.start(T0 + 100_000);
        assert_eq!(s.time_up_at, None);
        assert_eq!(s.face(T0 + 100_000), "01:00");
        assert!(s.tick(T0 + 160_000), "it can run out again");
    }

    #[test]
    fn loads_a_slot_finished_by_version_0_2_as_stopped() {
        let saved = r#"{"id":1,"title":"Talk","duration_secs":60,"direction":"down",
            "phase":{"is":"finished","banked":60000},"started_at":1,"ended_at":60001}"#;
        let s: Slot = serde_json::from_str(saved).unwrap();
        assert_eq!(s.phase, Phase::Stopped { banked: 60_000 });
        assert_eq!(s.face(T0), "00:00");
    }

    #[test]
    fn pause_keeps_the_time_and_continue_picks_it_up() {
        let mut s = slot(60, Direction::Down);
        s.start(T0);
        s.pause(T0 + 10_500);
        assert_eq!(s.elapsed_ms(T0 + 99_000), 10_500);
        s.resume(T0 + 100_000);
        assert_eq!(s.elapsed_ms(T0 + 101_000), 11_500);
        assert_eq!(s.started_at, Some(T0));
    }

    #[test]
    fn actions_that_do_not_apply_change_nothing() {
        let mut s = slot(60, Direction::Down);
        let ready = s.clone();
        s.pause(T0);
        s.resume(T0);
        s.stop(T0);
        assert_eq!(s, ready);
        assert!(!s.tick(T0));
    }

    #[test]
    fn noticing_late_records_when_time_really_ran_out() {
        let mut s = slot(60, Direction::Down);
        s.start(T0);
        s.pause(T0 + 20_000);
        s.resume(T0 + 50_000);
        assert!(!s.tick(T0 + 89_999));
        assert!(s.tick(T0 + 500_000));
        assert_eq!(s.time_up_at, Some(T0 + 90_000));
        assert_eq!(s.ended_at, None, "it has not ended: it is in overtime");
        assert!(!s.tick(T0 + 500_001), "time is up once");
    }

    #[test]
    fn a_clock_set_backwards_does_not_underflow() {
        let mut s = slot(60, Direction::Down);
        s.start(T0);
        assert_eq!(s.elapsed_ms(T0 - 5000), 0);
    }

    #[test]
    fn warns_at_half_three_quarters_and_nine_tenths() {
        let mut s = slot(1000, Direction::Down);
        s.start(T0);
        let at = |secs: i64| s.is_warning(T0 + secs * 1000);
        assert!(!at(499) && at(500) && at(502) && !at(503));
        assert!(!at(749) && at(750) && at(754) && !at(755));
        assert!(!at(899) && at(900) && at(909) && !at(910));
        s.pause(T0 + 501_000);
        assert!(!s.is_alarm(T0 + 501_000), "a paused slot does not stay red");
    }

    #[test]
    fn formats() {
        assert_eq!(clock(65, false), "01:05");
        assert_eq!(clock(65, true), "00:01:05");
        assert_eq!(clock(3661, false), "01:01:01");
        assert_eq!(length(3900), "1 h 5 min");
        assert_eq!(length(45), "45 s");
        assert_eq!(length(0), "0 s");
    }
}
