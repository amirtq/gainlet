use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use crate::eq::EqCurve;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppPref {
    #[serde(default)]
    pub name: String,
    #[serde(default = "unity")]
    pub gain: f32,
    /// Output device UID. `None` follows the system output.
    #[serde(default)]
    pub redirect: Option<String>,
    /// Input device UID. `None` follows the system input.
    #[serde(default)]
    pub input_redirect: Option<String>,
    #[serde(default)]
    pub favorite: bool,
    /// Follow the general equalizer. Turning this off keeps `eq` for later.
    #[serde(default = "inherit_eq")]
    pub eq_inherit: bool,
    #[serde(default)]
    pub eq: EqCurve,
}

fn unity() -> f32 {
    1.0
}

fn inherit_eq() -> bool {
    true
}

impl Default for AppPref {
    fn default() -> Self {
        Self {
            name: String::new(),
            gain: 1.0,
            redirect: None,
            input_redirect: None,
            favorite: false,
            eq_inherit: true,
            eq: EqCurve::normal(),
        }
    }
}

impl AppPref {
    /// The curve this app actually hears.
    pub fn effective_eq<'a>(&'a self, general: &'a EqCurve) -> &'a EqCurve {
        if self.eq_inherit { general } else { &self.eq }
    }

    /// Gain, redirect, or a curve of its own. The general equalizer does not count.
    pub fn has_own_processing(&self) -> bool {
        self.redirect.is_some()
            || (self.gain - 1.0).abs() > 0.01
            || !self.eq_inherit && !self.eq.is_flat()
    }

    /// The user changed this app, so it stays in the list across launches.
    pub fn is_explicit(&self) -> bool {
        self.favorite
            || !self.eq_inherit
            || self.has_own_processing()
            || self.input_redirect.is_some()
    }

    fn is_stored_default(&self) -> bool {
        (self.gain - 1.0).abs() <= 0.01
            && self.redirect.is_none()
            && self.input_redirect.is_none()
            && !self.favorite
            && self.eq_inherit
            && self.eq.is_normal()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RememberedApp {
    pub name: String,
    #[serde(default)]
    pub bundle_path: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    apps: BTreeMap<String, AppPref>,
    #[serde(default)]
    general: EqCurve,
    /// When set, a newly connected output device becomes the system output.
    #[serde(default)]
    follow_new_output: bool,
    /// When set, a newly connected input device becomes the system input.
    #[serde(default)]
    follow_new_input: bool,
    /// Apps that have played, kept until they are removed or uninstalled.
    #[serde(default)]
    remembered: BTreeMap<String, RememberedApp>,
}

impl Store {
    pub fn load() -> Self {
        let Ok(bytes) = fs::read(path()) else {
            return Self::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    pub fn general(&self) -> &EqCurve {
        &self.general
    }

    pub fn set_general(&mut self, eq: EqCurve) {
        self.general = eq;
        self.save();
    }

    pub fn follows_new_output(&self) -> bool {
        self.follow_new_output
    }

    pub fn set_follow_new_output(&mut self, on: bool) {
        self.follow_new_output = on;
        self.save();
    }

    pub fn follows_new_input(&self) -> bool {
        self.follow_new_input
    }

    pub fn set_follow_new_input(&mut self, on: bool) {
        self.follow_new_input = on;
        self.save();
    }

    pub fn pref(&self, key: &str) -> AppPref {
        self.apps.get(key).cloned().unwrap_or_default()
    }

    pub fn saved(&self) -> impl Iterator<Item = (&String, &AppPref)> {
        self.apps.iter()
    }

    pub fn is_remembered(&self, key: &str) -> bool {
        self.remembered.contains_key(key)
    }

    pub fn remembered(&self) -> impl Iterator<Item = (&String, &RememberedApp)> {
        self.remembered.iter()
    }

    pub fn remember(&mut self, key: &str, name: &str, bundle_path: Option<String>) {
        let unchanged = self
            .remembered
            .get(key)
            .is_some_and(|app| app.name == name && app.bundle_path == bundle_path);
        if unchanged {
            return;
        }
        self.remembered.insert(
            key.to_string(),
            RememberedApp {
                name: name.to_string(),
                bundle_path,
            },
        );
        self.save();
    }

    pub fn forget(&mut self, key: &str) {
        self.remembered.remove(key);
        self.apps.remove(key);
        self.save();
    }

    /// Drops remembered apps for which `keep` returns false, and their settings.
    pub fn prune_missing(&mut self, mut keep: impl FnMut(&str, Option<&str>) -> bool) {
        let gone: Vec<String> = self
            .remembered
            .iter()
            .filter(|(key, app)| !keep(key, app.bundle_path.as_deref()))
            .map(|(key, _)| key.clone())
            .collect();
        if gone.is_empty() {
            return;
        }
        for key in gone {
            self.remembered.remove(&key);
            self.apps.remove(&key);
        }
        self.save();
    }

    pub fn update(&mut self, key: &str, pref: AppPref) {
        let untouched = pref.is_stored_default();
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
