//! Export an agenda as chapters for a recording.

use crate::agenda::Session;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chapter {
    pub title: String,
    pub start_secs: u64,
    pub end_secs: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Basis {
    /// Timed from when each slot really started.
    Recorded,
    /// Nothing has started, so timed from the planned lengths.
    Planned,
}

/// The agenda as chapters. Once anything has been started, only started slots count, placed by
/// the wall clock: a recording keeps rolling through a pause, so its chapters must too.
pub fn chapters(session: &Session) -> (Vec<Chapter>, Basis) {
    let started = session.so_far();
    let Some(origin) = started.first().and_then(|s| s.started_at) else {
        let mut at = 0;
        let planned = session
            .slots
            .iter()
            .map(|slot| {
                let start_secs = at;
                at += u64::from(slot.plan.duration_secs);
                Chapter {
                    title: one_line(&slot.plan.title),
                    start_secs,
                    end_secs: at,
                }
            })
            .collect();
        return (planned, Basis::Planned);
    };

    let offset = |at: i64| (at - origin).max(0) as u64 / 1000;
    let starts: Vec<u64> = started
        .iter()
        .map(|s| offset(s.started_at.unwrap_or(origin)))
        .collect();
    let recorded = started
        .iter()
        .enumerate()
        .map(|(ix, slot)| {
            let start_secs = starts[ix];
            let end_secs = starts
                .get(ix + 1)
                .copied()
                .or_else(|| slot.ended_at.map(offset))
                .unwrap_or(start_secs + u64::from(slot.plan.duration_secs));
            Chapter {
                title: one_line(&slot.plan.title),
                start_secs,
                end_secs,
            }
        })
        .collect();
    (recorded, Basis::Recorded)
}

/// One `0:00 Title` line per chapter, the form YouTube and podcast apps read in a description.
pub fn to_text(chapters: &[Chapter]) -> String {
    let hours = chapters.iter().any(|c| c.start_secs >= 3600);
    chapters
        .iter()
        .map(|c| {
            let (h, m, s) = split(c.start_secs);
            if hours {
                format!("{h}:{m:02}:{s:02} {}\n", c.title)
            } else {
                format!("{m}:{s:02} {}\n", c.title)
            }
        })
        .collect()
}

/// A WebVTT chapters track, for web players.
pub fn to_webvtt(chapters: &[Chapter]) -> String {
    let stamp = |secs| {
        let (h, m, s) = split(secs);
        format!("{h:02}:{m:02}:{s:02}.000")
    };
    let mut out = String::from("WEBVTT\n");
    for (ix, c) in chapters.iter().enumerate() {
        let title = c
            .title
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        // A cue must last some time, or players drop it.
        let end = c.end_secs.max(c.start_secs + 1);
        out += &format!(
            "\n{}\n{} --> {}\n{title}\n",
            ix + 1,
            stamp(c.start_secs),
            stamp(end)
        );
    }
    out
}

fn split(secs: u64) -> (u64, u64, u64) {
    (secs / 3600, secs / 60 % 60, secs % 60)
}

fn one_line(title: &str) -> String {
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, Direction, SlotPlan};

    const T0: i64 = 1_700_000_000_000;

    fn session() -> (Session, u64, u64) {
        let mut s = Session::default();
        let a = s.add(SlotPlan::new("Welcome", 300, Direction::Down));
        let b = s.add(SlotPlan::new("Q&A <live>", 600, Direction::Down));
        (s, a, b)
    }

    #[test]
    fn an_unstarted_agenda_uses_planned_lengths() {
        let (s, ..) = session();
        let (chapters, basis) = chapters(&s);
        assert_eq!(basis, Basis::Planned);
        assert_eq!(to_text(&chapters), "0:00 Welcome\n5:00 Q&A <live>\n");
        assert_eq!(chapters[1].end_secs, 900);
    }

    #[test]
    fn a_run_agenda_uses_real_start_times_including_pauses() {
        let (mut s, a, b) = session();
        s.apply(a, Command::Toggle, T0);
        s.apply(a, Command::Pause, T0 + 60_000);
        s.apply(a, Command::Continue, T0 + 180_000);
        s.apply(b, Command::Toggle, T0 + 400_000);
        s.apply(b, Command::Stop, T0 + 460_000);
        let (chapters, basis) = chapters(&s);
        assert_eq!(basis, Basis::Recorded);
        assert_eq!(to_text(&chapters), "0:00 Welcome\n6:40 Q&A <live>\n");
        assert_eq!(
            to_webvtt(&chapters),
            "WEBVTT\n\n1\n00:00:00.000 --> 00:06:40.000\nWelcome\n\n\
             2\n00:06:40.000 --> 00:07:40.000\nQ&amp;A &lt;live&gt;\n"
        );
    }

    #[test]
    fn long_agendas_show_hours_throughout() {
        let c = |title: &str, start_secs| Chapter {
            title: title.into(),
            start_secs,
            end_secs: start_secs + 1,
        };
        assert_eq!(
            to_text(&[c("A", 0), c("B", 3725)]),
            "0:00:00 A\n1:02:05 B\n"
        );
    }
}
