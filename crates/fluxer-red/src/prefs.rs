//! What the person chose for this computer. It stays in a file between launches.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use rune::ColorScheme;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn is_dark(self, system: bool) -> bool {
        match self {
            Self::System => system,
            Self::Light => false,
            Self::Dark => true,
        }
    }

    /// For the parts of the window that the system draws.
    pub fn scheme(self) -> ColorScheme {
        match self {
            Self::System => ColorScheme::System,
            Self::Light => ColorScheme::Light,
            Self::Dark => ColorScheme::Dark,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FontSize {
    Small,
    #[default]
    Normal,
    Large,
    Huge,
}

impl FontSize {
    pub const ALL: [Self; 4] = [Self::Small, Self::Normal, Self::Large, Self::Huge];

    pub fn scale(self) -> f32 {
        match self {
            Self::Small => 0.9,
            Self::Normal => 1.0,
            Self::Large => 1.15,
            Self::Huge => 1.3,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    #[default]
    Cozy,
    Compact,
}

impl Density {
    pub const ALL: [Self; 2] = [Self::Cozy, Self::Compact];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    // One value the app doesn't know, as from a newer version, must not lose the others.
    #[serde(deserialize_with = "known")]
    pub theme: Theme,
    #[serde(deserialize_with = "known")]
    pub font: FontSize,
    #[serde(deserialize_with = "known")]
    pub density: Density,
    /// Whether new messages make notifications on this computer.
    pub notify: bool,
    /// Whether notifications have the text of the message.
    pub preview: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            font: FontSize::default(),
            density: Density::default(),
            notify: true,
            preview: true,
        }
    }
}

fn known<'de, D, T>(from: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    let value = serde_json::Value::deserialize(from)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// The preferences and the file they are in. Tests and headless runs have no file.
#[derive(Debug, Clone, Default)]
pub struct Store {
    pub now: Prefs,
    file: Option<PathBuf>,
    /// The last change isn't in the file, so it only lasts until the app closes.
    pub unsaved: bool,
}

static LOADED: OnceLock<Store> = OnceLock::new();

impl Store {
    /// Reads the file before the first window, so it opens as it was left.
    pub fn load() -> &'static Self {
        LOADED.get_or_init(|| folder().map_or_else(Self::default, |dir| Self::at(&dir)))
    }

    /// What `load` read, or the defaults if it never ran.
    pub fn loaded() -> Self {
        LOADED.get().cloned().unwrap_or_default()
    }

    pub fn at(folder: &Path) -> Self {
        let file = folder.join("settings.json");
        let now = match fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                eprintln!("fluxer-red: the settings file is damaged: {error}");
                Prefs::default()
            }),
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    eprintln!("fluxer-red: can't read the settings: {error}");
                }
                Prefs::default()
            }
        };
        Self {
            now,
            file: Some(file),
            unsaved: false,
        }
    }

    pub fn change(&mut self, change: impl FnOnce(&mut Prefs)) {
        let old = self.now;
        change(&mut self.now);
        if self.now == old && !self.unsaved {
            return;
        }
        if let Some(file) = &self.file {
            let saved = save(file, &self.now);
            if let Err(error) = &saved {
                eprintln!("fluxer-red: can't save the settings: {error}");
            }
            self.unsaved = saved.is_err();
        }
    }
}

/// Goes through another file, so a crash in the middle leaves the old one whole.
fn save(file: &Path, prefs: &Prefs) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = file.with_extension("json.new");
    fs::write(&new, serde_json::to_vec_pretty(prefs)?)?;
    fs::rename(&new, file)
}

fn folder() -> Option<PathBuf> {
    let path = |name: &str| {
        let path = PathBuf::from(std::env::var_os(name)?);
        path.is_absolute().then_some(path)
    };
    let base = if cfg!(windows) {
        path("APPDATA")
    } else if cfg!(target_os = "macos") {
        path("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        path("XDG_CONFIG_HOME").or_else(|| path("HOME").map(|home| home.join(".config")))
    };
    base.map(|base| base.join("fluxer-red"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fluxer-red-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn choices_are_there_on_the_next_launch() {
        let dir = temporary("prefs");
        let mut store = Store::at(&dir);
        assert_eq!(store.now, Prefs::default());
        store.change(|p| {
            p.theme = Theme::Light;
            p.font = FontSize::Large;
            p.density = Density::Compact;
            p.notify = false;
            p.preview = false;
        });
        assert!(!store.unsaved);
        assert_eq!(Store::at(&dir).now, store.now);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_bad_value_does_not_lose_the_others() {
        let dir = temporary("prefs-bad");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        fs::write(&file, r#"{"theme":"sepia","font":"huge","new":1}"#).unwrap();
        let expected = Prefs {
            font: FontSize::Huge,
            ..Prefs::default()
        };
        assert_eq!(Store::at(&dir).now, expected);
        fs::write(&file, "{").unwrap();
        assert_eq!(Store::at(&dir).now, Prefs::default());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_choice_that_cannot_be_saved_still_applies() {
        let file = temporary("prefs-full");
        fs::write(&file, "").unwrap();
        let mut store = Store::at(&file);
        store.change(|p| p.theme = Theme::Dark);
        assert_eq!(store.now.theme, Theme::Dark);
        assert!(store.unsaved);
        fs::remove_file(file).unwrap();
    }
}
