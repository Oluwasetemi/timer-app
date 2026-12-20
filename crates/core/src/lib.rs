//! Everything Timer App knows that is not a view.
//!
//! Time is always passed in as Unix milliseconds, so the rules can be tested without waiting.

pub mod agenda;
pub mod chapters;
pub mod share;
pub mod slot;
pub mod store;

pub use agenda::{Command, SavedAgenda, Session};
pub use slot::{Direction, Millis, Phase, Slot, SlotPlan};

/// The current time as Unix milliseconds.
pub fn now() -> Millis {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as Millis)
        .unwrap_or_default()
}
