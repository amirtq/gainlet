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
    #[serde(default)]
    pub redirect: Option<String>,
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

    /// A tap is only worth its CPU (and the menu-bar recording dot) when the
    /// app is not playing straight through, untouched, to the default output.
    pub fn needs_capture(&self, general: &EqCurve) -> bool {
        self.redirect.is_some()
            || (self.gain - 1.0).abs() > 0.01
            || !self.effective_eq(general).is_flat()
    }

    fn is_stored_default(&self) -> bool {
        (self.gain - 1.0).abs() <= 0.01
            && self.redirect.is_none()
            && !self.favorite
            && self.eq_inherit
            && self.eq.is_normal()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    apps: BTreeMap<String, AppPref>,
    #[serde(default)]
    general: EqCurve,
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

    pub fn pref(&self, key: &str) -> AppPref {
        self.apps.get(key).cloned().unwrap_or_default()
    }

    pub fn saved(&self) -> impl Iterator<Item = (&String, &AppPref)> {
        self.apps.iter()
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
