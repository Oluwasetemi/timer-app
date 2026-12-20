//! Saved data: one JSON file in the user's data folder.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{Direction, SavedAgenda, Session, SlotPlan};

/// Set this to keep the data somewhere else, such as a scratch folder while testing.
pub const DATA_DIR_VAR: &str = "TIMER_APP_DATA_DIR";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub session: Session,
    pub presets: Vec<SlotPlan>,
    pub agendas: Vec<SavedAgenda>,
    /// Unset until the user picks one; the app then follows the system.
    pub dark: Option<bool>,
}

impl Default for Saved {
    fn default() -> Self {
        let preset = |title, minutes: u32| SlotPlan::new(title, minutes * 60, Direction::Down);
        Self {
            session: Session::default(),
            presets: vec![preset("Talk", 20), preset("Q&A", 5), preset("Break", 10)],
            agendas: Vec::new(),
            dark: None,
        }
    }
}

/// Where the data lives, or `None` for a store that keeps nothing.
#[derive(Clone, Debug)]
pub struct Store {
    path: Option<PathBuf>,
}

impl Store {
    pub fn open() -> Self {
        let dir = std::env::var_os(DATA_DIR_VAR)
            .map(PathBuf::from)
            .or_else(|| dirs::data_dir().map(|d| d.join("timer-app")));
        Self {
            path: dir.map(|d| d.join("state.json")),
        }
    }

    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self {
            path: Some(path.into()),
        }
    }

    pub fn in_memory() -> Self {
        Self { path: None }
    }

    /// The saved data, and a message if it could not be read. An unreadable file is set aside,
    /// never overwritten.
    pub fn load(&self) -> (Saved, Option<String>) {
        let Some(path) = &self.path else {
            return Default::default();
        };
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Default::default(),
            Err(err) => return (Saved::default(), Some(set_aside(path, &err.to_string()))),
        };
        match serde_json::from_str(&text) {
            Ok(saved) => (saved, None),
            Err(err) => (Saved::default(), Some(set_aside(path, &err.to_string()))),
        }
    }

    pub fn save(&self, saved: &Saved) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        // Write beside it, then swap, so a crash part-way cannot leave half a file.
        let temp = path.with_extension("json.new");
        fs::write(&temp, serde_json::to_vec_pretty(saved)?)?;
        fs::rename(temp, path)
    }
}

/// Where to suggest saving exported files.
pub fn documents_dir() -> PathBuf {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_default()
}

fn set_aside(path: &Path, reason: &str) -> String {
    let aside = path.with_extension("json.unreadable");
    match fs::rename(path, &aside) {
        Ok(()) => format!(
            "Your saved agenda could not be read ({reason}). It was kept at {}.",
            aside.display()
        ),
        Err(_) => format!("Your saved agenda could not be read ({reason})."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Command;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("timer-app-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("state.json")
    }

    #[test]
    fn saves_and_loads_a_running_session() {
        let path = scratch("round-trip");
        let store = Store::at(&path);
        assert_eq!(store.load(), (Saved::default(), None));

        let mut saved = Saved::default();
        let id = saved
            .session
            .add(SlotPlan::new("Keynote", 1200, Direction::Up));
        saved.session.apply(id, Command::Toggle, 1_700_000_000_000);
        saved.dark = Some(true);
        store.save(&saved).unwrap();
        assert_eq!(store.load(), (saved, None));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_unreadable_file_is_kept() {
        let path = scratch("unreadable");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{ not json").unwrap();
        let (saved, message) = Store::at(&path).load();
        assert_eq!(saved, Saved::default());
        assert!(message.unwrap().contains("json.unreadable"));
        assert_eq!(
            fs::read_to_string(path.with_extension("json.unreadable")).unwrap(),
            "{ not json"
        );
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
