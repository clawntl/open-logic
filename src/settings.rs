//! What the user chose about the app itself, in `settings.json`, and where the workspaces are.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tidy_store::{Folders, Store};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub look: Look,
    /// Look for updates when the app starts.
    pub update_check: bool,
    /// Offer pre-releases as well.
    pub previews: bool,
    /// Channels are numbered from 1, not from 0.
    pub from_one: bool,
    /// Show the panel at the right of the graph.
    pub panel: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { look: Look::System, update_check: true, previews: false, from_one: false, panel: true }
    }
}

/// Settings and workspaces: `%APPDATA%\OpenLogic`, `~/.config/OpenLogic` or
/// `~/Library/Application Support/OpenLogic`.
pub fn folder() -> PathBuf {
    Folders::new("OpenLogic").settings().unwrap_or_else(|| PathBuf::from("OpenLogic"))
}

/// The settings. The first time, those of version 0.1 are taken over.
pub fn open() -> Store<Settings> {
    let path = folder().join("settings.json");
    let new = !path.exists();
    let mut store = Store::open(Some(path));
    if new {
        store.value = before(&folder());
    }
    store
}

/// One word in a file each. Without a theme file, 0.1 was dark; now it follows the desktop.
fn before(dir: &Path) -> Settings {
    let word = |name: &str| std::fs::read_to_string(dir.join(format!("{name}.txt"))).map(|s| s.trim().to_string()).unwrap_or_default();
    let look = match word("theme").as_str() {
        "dark" => Look::Dark,
        "light" => Look::Light,
        _ => Look::System,
    };
    Settings { look, update_check: word("update-check") != "off", from_one: word("first-channel") == "1", ..Settings::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_choices_are_kept() {
        let dir = std::env::temp_dir().join(format!("open-logic-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(before(&dir), Settings::default());
        std::fs::write(dir.join("theme.txt"), "light").unwrap();
        std::fs::write(dir.join("update-check.txt"), "off\n").unwrap();
        std::fs::write(dir.join("first-channel.txt"), "1").unwrap();
        assert_eq!(before(&dir), Settings { look: Look::Light, update_check: false, from_one: true, ..Settings::default() });
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unknown_and_missing_keys_do_no_harm() {
        let s: Settings = serde_json::from_str(r#"{ "look": "dark", "later": 1 }"#).unwrap();
        assert_eq!(s, Settings { look: Look::Dark, ..Settings::default() });
    }
}
