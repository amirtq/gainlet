use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppPref {
    #[serde(default)]
    pub name: String,
    #[serde(default = "unity")]
    pub gain: f32,
    #[serde(default)]
    pub redirect: Option<String>,
    #[serde(default)]
    pub favorite: bool,
}

fn unity() -> f32 {
    1.0
}

impl Default for AppPref {
    fn default() -> Self {
        Self {
            name: String::new(),
            gain: 1.0,
            redirect: None,
            favorite: false,
        }
    }
}

impl AppPref {
    /// A tap is only worth its CPU (and the menu-bar recording dot) when the
    /// app is not playing straight through to the default output.
    pub fn needs_capture(&self) -> bool {
        self.redirect.is_some() || (self.gain - 1.0).abs() > 0.01
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    apps: BTreeMap<String, AppPref>,
}

impl Store {
    pub fn load() -> Self {
        let Ok(bytes) = fs::read(path()) else {
            return Self::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    pub fn pref(&self, key: &str) -> AppPref {
        self.apps.get(key).cloned().unwrap_or_default()
    }

    pub fn saved(&self) -> impl Iterator<Item = (&String, &AppPref)> {
        self.apps.iter()
    }

    pub fn update(&mut self, key: &str, pref: AppPref) {
        let untouched =
            (pref.gain - 1.0).abs() <= 0.01 && pref.redirect.is_none() && !pref.favorite;
        if untouched {
            self.apps.remove(key);
        } else {
            self.apps.insert(key.to_string(), pref);
        }
        self.save();
    }

    pub fn save(&self) {
        let path = path();
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            let _ = fs::write(path, bytes);
        }
    }
}

fn path() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Gainlet")
        .join("state.json")
}
