//! Owns system controls and the per-app taps.
//!
//! Taps are created while an app is turned away from unity gain, sent to
//! another device, or heard through a non-flat equalizer, and only while that
//! app has a live Core Audio process.
//! A failed tap is not retried for a few seconds, so a permission denial cannot
//! mute and unmute the app on every refresh.

use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

use coreaudio::{AudioObject, Process, Scope, System};

use crate::apps::{TrackedApp, list_apps};
use crate::audio::{self, system};
use crate::chain::AppChain;
use crate::eq::{BANDS, EqCurve, match_preset};
use crate::model::{AppRow, DeviceInfo, Snapshot};
use crate::store::{AppPref, Store};

struct Running {
    chain: AppChain,
    ids: Vec<u32>,
    device_uid: String,
    ids_changed_at: Option<Instant>,
}

pub struct Engine {
    system: AudioObject<System>,
    store: Store,
    apps: Vec<TrackedApp>,
    running: HashMap<String, Running>,
    failures: HashMap<String, (String, Instant)>,
    snapshot: Snapshot,
    output_element: u32,
    input_element: u32,
    last_refresh: Instant,
    dirty: bool,
    error: Option<String>,
    output_follow: DeviceFollow,
    input_follow: DeviceFollow,
}

impl Engine {
    pub fn new() -> Self {
        let mut engine = Self {
            system: system(),
            store: Store::load(),
            apps: Vec::new(),
            running: HashMap::new(),
            failures: HashMap::new(),
            snapshot: Snapshot::default(),
            output_element: 0,
            input_element: 0,
            last_refresh: Instant::now() - Duration::from_secs(10),
            dirty: false,
            error: None,
            output_follow: DeviceFollow::new(),
            input_follow: DeviceFollow::new(),
        };
        engine.refresh();
        engine
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    pub fn refresh_if_due(&mut self) {
        if self.last_refresh.elapsed() >= Duration::from_millis(400) {
            self.refresh();
        }
    }

    pub fn refresh(&mut self) {
        self.last_refresh = Instant::now();
        self.apps = list_apps(&self.system);
        self.remember_playing();
        self.adopt_new_devices();
        self.reconcile();
        self.publish();
        if self.dirty {
            self.store.save();
            self.dirty = false;
        }
    }

    /// Removes remembered apps whose bundle is gone from the Mac.
    pub fn prune_removed(&mut self, keep: impl FnMut(&str, Option<&str>) -> bool) {
        let before = self.store.remembered().count();
        self.store.prune_missing(keep);
        if self.store.remembered().count() != before {
            self.reconcile();
            self.publish();
        }
    }

    pub fn forget_app(&mut self, key: &str) {
        self.running.remove(key);
        self.store.forget(key);
        self.reconcile();
        self.publish();
    }

    pub fn set_output_volume(&mut self, volume: f32) {
        let Some(id) = audio::default_device(&self.system, Scope::Output) else {
            return;
        };
        match audio::set_output_volume(id, self.output_element, volume) {
            Ok(()) => self.snapshot.output_volume = volume.clamp(0.0, 1.0),
            Err(err) => self.error = Some(err),
        }
        self.note_status();
    }

    pub fn set_output_muted(&mut self, muted: bool) {
        let Some(id) = audio::default_device(&self.system, Scope::Output) else {
            return;
        };
        match audio::set_output_muted(id, muted) {
            Ok(()) => self.snapshot.output_muted = muted,
            Err(err) => self.error = Some(err),
        }
        self.note_status();
    }

    pub fn set_follow_new_output(&mut self, on: bool) {
        self.store.set_follow_new_output(on);
        self.dirty = true;
        self.output_follow.seed(audio::output_devices(&self.system));
        self.publish();
    }

    pub fn set_follow_new_input(&mut self, on: bool) {
        self.store.set_follow_new_input(on);
        self.dirty = true;
        self.input_follow.seed(audio::input_devices(&self.system));
        self.publish();
    }

    pub fn set_output_device(&mut self, id: u32) {
        self.output_follow
            .forget_unless(audio::device_uid(id).as_deref());
        if let Err(err) = audio::set_default_device(&self.system, Scope::Output, id) {
            self.error = Some(err);
            return;
        }
        // Apps that follow the default output have to be rebuilt onto it.
        self.reconcile();
        self.publish();
    }

    pub fn set_balance(&mut self, pan: f32) {
        let Some(id) = audio::default_device(&self.system, Scope::Output) else {
            return;
        };
        match audio::set_output_balance(id, pan) {
            Ok(()) => self.snapshot.balance = pan.clamp(0.0, 1.0),
            Err(err) => self.error = Some(err),
        }
        self.note_status();
    }

    pub fn set_input_volume(&mut self, volume: f32) {
        let Some(id) = audio::default_device(&self.system, Scope::Input) else {
            return;
        };
        match audio::set_input_volume(id, self.input_element, volume) {
            Ok(()) => self.snapshot.input_volume = Some(volume.clamp(0.0, 1.0)),
            Err(err) => self.error = Some(err),
        }
        self.note_status();
    }

    pub fn set_input_device(&mut self, id: u32) {
        self.input_follow
            .forget_unless(audio::device_uid(id).as_deref());
        if let Err(err) = audio::set_default_device(&self.system, Scope::Input, id) {
            self.error = Some(err);
        }
        self.publish();
    }

    pub fn set_effects_volume(&mut self, volume: f32) {
        match audio::set_beep_volume(volume) {
            Ok(()) => self.snapshot.effects_volume = volume.clamp(0.0, 1.0),
            Err(err) => self.error = Some(err),
        }
        self.note_status();
    }

    pub fn set_effects_device(&mut self, id: u32) {
        if let Err(err) = audio::set_effects_device(&self.system, id) {
            self.error = Some(err);
        }
        self.publish();
    }

    pub fn set_app_gain(&mut self, key: &str, gain: f32) {
        let mut pref = self.pref_named(key);
        pref.gain = gain.clamp(0.0, 1.5);
        let gain = pref.gain;
        self.write_pref(key, pref);
        self.reconcile();
        if let Some(row) = self.snapshot.apps.iter_mut().find(|row| row.key == key) {
            row.gain = gain;
            row.captured = self.running.contains_key(key);
        }
        self.note_status();
    }

    pub fn set_app_redirect(&mut self, key: &str, device: Option<String>) {
        let mut pref = self.pref_named(key);
        pref.redirect = device.filter(|uid| !uid.is_empty());
        self.write_pref(key, pref);
        self.reconcile();
        self.publish();
    }

    pub fn set_app_input(&mut self, key: &str, device: Option<String>) {
        let mut pref = self.pref_named(key);
        pref.input_redirect = device.filter(|uid| !uid.is_empty());
        self.write_pref(key, pref);
        self.publish();
    }

    pub fn set_general_preset(&mut self, id: &str) {
        let Some(eq) = EqCurve::from_preset(id) else {
            return;
        };
        self.store.set_general(eq);
        self.dirty = true;
        self.reconcile();
        self.publish();
    }

    pub fn set_general_band(&mut self, band: usize, db: f32) {
        if band >= BANDS {
            return;
        }
        let mut eq = self.store.general().clone();
        eq.bands[band] = db.clamp(-12.0, 12.0);
        eq.preset = match_preset(&eq.bands).to_string();
        self.store.set_general(eq);
        self.dirty = true;
        self.reconcile();
        self.publish();
    }

    pub fn set_app_inherit(&mut self, key: &str, inherit: bool) {
        let mut pref = self.pref_named(key);
        if pref.eq_inherit && !inherit && pref.eq.is_normal() {
            pref.eq = self.store.general().clone();
        }
        pref.eq_inherit = inherit;
        self.write_pref(key, pref);
        self.reconcile();
        self.publish();
    }

    pub fn set_app_preset(&mut self, key: &str, id: &str) {
        let Some(eq) = EqCurve::from_preset(id) else {
            return;
        };
        let mut pref = self.pref_named(key);
        pref.eq = eq;
        self.write_pref(key, pref);
        self.reconcile();
        self.publish();
    }

    pub fn set_app_band(&mut self, key: &str, band: usize, db: f32) {
        if band >= BANDS {
            return;
        }
        let mut pref = self.pref_named(key);
        pref.eq.bands[band] = db.clamp(-12.0, 12.0);
        pref.eq.preset = match_preset(&pref.eq.bands).to_string();
        self.write_pref(key, pref);
        self.reconcile();
        self.publish();
    }

    pub fn set_favorite(&mut self, key: &str, favorite: bool) {
        let mut pref = self.pref_named(key);
        pref.favorite = favorite;
        self.write_pref(key, pref);
        self.publish();
    }

    fn pref_named(&self, key: &str) -> AppPref {
        let mut pref = self.store.pref(key);
        if pref.name.is_empty() {
            if let Some(app) = self.apps.iter().find(|app| app.key == key) {
                pref.name = app.name.clone();
            }
        }
        pref
    }

    fn write_pref(&mut self, key: &str, pref: AppPref) {
        self.store.update(key, pref);
        self.dirty = true;
    }

    fn output_uid(&self) -> String {
        audio::default_device(&self.system, Scope::Output)
            .and_then(audio::device_uid)
            .unwrap_or_default()
    }

    fn reconcile(&mut self) {
        let output_uid = self.output_uid();
        let watched: Vec<String> = self.running.keys().cloned().collect();
        for key in watched {
            if !self.should_capture(&key) {
                self.running.remove(&key);
            }
        }

        let apps = self.apps.clone();
        for app in apps {
            let pref = self.store.pref(&app.key);
            if !self.wants_tap(&app) {
                continue;
            }
            let device = pref
                .redirect
                .clone()
                .filter(|uid| !uid.is_empty())
                .unwrap_or_else(|| output_uid.clone());
            if device.is_empty() {
                continue;
            }
            let bands = pref.effective_eq(self.store.general()).bands;
            self.sync_running(&app, &device, pref.gain, bands);
        }
    }

    fn should_capture(&self, key: &str) -> bool {
        self.apps
            .iter()
            .find(|app| app.key == key)
            .is_some_and(|app| self.wants_tap(app))
    }

    fn wants_tap(&self, app: &TrackedApp) -> bool {
        if app.process_ids.is_empty() {
            return false;
        }
        let pref = self.store.pref(&app.key);
        let shaped = !pref.effective_eq(self.store.general()).is_flat();
        pref.has_own_processing() || (app.playing && shaped)
    }

    fn adopt_new_devices(&mut self) {
        let output_id = self.output_follow.next(
            self.store.follows_new_output(),
            &audio::output_devices(&self.system),
            audio::default_device(&self.system, Scope::Output)
                .and_then(audio::device_uid)
                .as_deref(),
        );
        if let Some(id) = output_id {
            if let Err(err) = audio::set_default_device(&self.system, Scope::Output, id) {
                self.error = Some(err);
                self.output_follow.clear_target();
            }
        }
        let input_id = self.input_follow.next(
            self.store.follows_new_input(),
            &audio::input_devices(&self.system),
            audio::default_device(&self.system, Scope::Input)
                .and_then(audio::device_uid)
                .as_deref(),
        );
        if let Some(id) = input_id {
            if let Err(err) = audio::set_default_device(&self.system, Scope::Input, id) {
                self.error = Some(err);
                self.input_follow.clear_target();
            }
        }
    }

    fn remember_playing(&mut self) {
        let playing: Vec<_> = self
            .apps
            .iter()
            .filter(|app| app.playing)
            .map(|app| (app.key.clone(), app.name.clone(), app.bundle_path.clone()))
            .collect();
        for (key, name, path) in playing {
            self.store.remember(&key, &name, path);
        }
    }

    fn sync_running(&mut self, app: &TrackedApp, device: &str, gain: f32, bands: [f32; BANDS]) {
        let same_device = self
            .running
            .get(&app.key)
            .is_some_and(|run| run.device_uid == device);
        let same_ids = self
            .running
            .get(&app.key)
            .is_some_and(|run| run.ids == app.process_ids);

        if same_device && same_ids {
            self.push_audio(&app.key, gain, bands);
            if let Some(run) = self.running.get_mut(&app.key) {
                run.ids_changed_at = None;
            }
            return;
        }

        if same_device && !same_ids {
            let ready = self.running.get(&app.key).is_some_and(|run| {
                run.ids_changed_at
                    .is_some_and(|since| since.elapsed() >= Duration::from_millis(500))
            });
            if !ready {
                self.push_audio(&app.key, gain, bands);
                if let Some(run) = self.running.get_mut(&app.key) {
                    run.ids_changed_at.get_or_insert_with(Instant::now);
                }
                return;
            }
        }

        if let Some((message, when)) = self.failures.get(&app.key) {
            if when.elapsed() < Duration::from_secs(3) {
                self.error = Some(message.clone());
                return;
            }
        }

        self.rebuild(app, device, gain, bands);
    }

    fn push_audio(&mut self, key: &str, gain: f32, bands: [f32; BANDS]) {
        let Some(run) = self.running.get(key) else {
            return;
        };
        let rate = run.chain.sample_rate();
        let Some(run) = self.running.get_mut(key) else {
            return;
        };
        run.chain.set_gain(gain);
        run.chain.set_eq(&bands, rate);
    }

    fn rebuild(&mut self, app: &TrackedApp, device: &str, gain: f32, bands: [f32; BANDS]) {
        self.running.remove(&app.key);
        let processes: Vec<AudioObject<Process>> = app
            .process_ids
            .iter()
            .copied()
            .map(AudioObject::<Process>::from)
            .collect();
        match AppChain::start(&processes, &app.name, device, gain, &bands) {
            Ok(chain) => {
                self.failures.remove(&app.key);
                self.error = None;
                self.running.insert(
                    app.key.clone(),
                    Running {
                        chain,
                        ids: app.process_ids.clone(),
                        device_uid: device.to_string(),
                        ids_changed_at: None,
                    },
                );
            }
            Err(err) => {
                let message = format!("{}: {err}", app.name);
                self.error = Some(message.clone());
                self.failures
                    .insert(app.key.clone(), (message, Instant::now()));
            }
        }
    }

    fn publish(&mut self) {
        let output_devices = audio::output_devices(&self.system);
        let input_devices = audio::input_devices(&self.system);
        let effects_devices = audio::effects_devices(&self.system);
        let output_device = audio::default_device(&self.system, Scope::Output).unwrap_or(0);
        let input_device = audio::default_device(&self.system, Scope::Input).unwrap_or(0);
        let effects_device = audio::effects_device(&self.system).unwrap_or(output_device);

        let (output_element, output_volume) = audio::output_volume(output_device)
            .unwrap_or((self.output_element, self.snapshot.output_volume));
        self.output_element = output_element;
        let (input_element, input_read) = match audio::input_volume(input_device) {
            Some((element, volume)) => (element, Some(volume)),
            None => (self.input_element, None),
        };
        self.input_element = input_element;

        let balance = audio::output_balance(output_device).unwrap_or(0.5);
        let mut apps = Vec::new();
        for app in &self.apps {
            let pref = self.store.pref(&app.key);
            if !(app.playing || self.store.is_remembered(&app.key) || pref.is_explicit()) {
                continue;
            }
            apps.push(self.row(
                &app.key,
                &app.name,
                app.playing,
                app.bundle_path.as_deref(),
                &pref,
            ));
        }
        let remembered: Vec<_> = self
            .store
            .remembered()
            .map(|(key, app)| (key.clone(), app.name.clone(), app.bundle_path.clone()))
            .collect();
        for (key, name, path) in remembered {
            if apps.iter().any(|row| row.key == key) {
                continue;
            }
            let pref = self.store.pref(&key);
            apps.push(self.row(&key, &name, false, path.as_deref(), &pref));
        }
        for (key, pref) in self.store.saved() {
            if apps.iter().any(|row| row.key == *key) {
                continue;
            }
            if !pref.is_explicit() {
                continue;
            }
            let name = if pref.name.is_empty() {
                key.clone()
            } else {
                pref.name.clone()
            };
            apps.push(self.row(key, &name, false, None, pref));
        }
        apps.sort_by(|a, b| {
            b.favorite
                .cmp(&a.favorite)
                .then(b.playing.cmp(&a.playing))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });

        self.snapshot = Snapshot {
            output_devices,
            input_devices,
            effects_devices,
            output_volume,
            output_muted: audio::output_muted(output_device),
            output_device,
            balance,
            balance_supported: audio::output_balance(output_device).is_some(),
            input_volume: input_read,
            input_device,
            effects_volume: audio::beep_volume(),
            effects_device,
            apps,
            status: String::new(),
            general_preset: self.store.general().preset.clone(),
            general_bands: self.store.general().bands,
            follow_new_output: self.store.follows_new_output(),
            follow_new_input: self.store.follows_new_input(),
        };
        self.note_status();
    }

    fn note_status(&mut self) {
        let captured = self.running.len();
        self.snapshot.status = if let Some(err) = &self.error {
            err.clone()
        } else if captured == 0 {
            "Ready".to_string()
        } else if captured == 1 {
            "Capturing 1 app".to_string()
        } else {
            format!("Capturing {captured} apps")
        };
    }

    fn row(
        &self,
        key: &str,
        name: &str,
        playing: bool,
        bundle_path: Option<&str>,
        pref: &AppPref,
    ) -> AppRow {
        AppRow {
            key: key.to_string(),
            name: name.to_string(),
            bundle_path: bundle_path.map(str::to_string),
            playing,
            gain: pref.gain,
            redirect: pref.redirect.clone(),
            input_redirect: pref.input_redirect.clone(),
            favorite: pref.favorite,
            captured: self.running.contains_key(key),
            eq_inherit: pref.eq_inherit,
            eq_preset: pref.eq.preset.clone(),
            eq_bands: pref.eq.bands,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{added_output, listed_or_tapped};
    use crate::model::DeviceInfo;
    use std::collections::BTreeSet;

    #[test]
    fn only_a_device_missing_from_the_known_set_is_new() {
        let known = BTreeSet::from(["speakers".to_string()]);
        let devices = vec![
            DeviceInfo {
                id: 1,
                uid: "speakers".to_string(),
                name: "Speakers".to_string(),
            },
            DeviceInfo {
                id: 2,
                uid: "headphones".to_string(),
                name: "Headphones".to_string(),
            },
        ];
        assert_eq!(
            added_output(&known, &devices).map(|device| device.uid.as_str()),
            Some("headphones")
        );
        assert!(
            added_output(
                &BTreeSet::from(["speakers".to_string(), "headphones".to_string()]),
                &devices
            )
            .is_none()
        );
    }

    #[test]
    fn silent_daemons_stay_out_of_the_list_and_untapped() {
        let (list, tap) = listed_or_tapped(false, false, false, true);
        assert!(!list);
        assert!(!tap);
    }

    #[test]
    fn a_playing_app_is_listed_and_gets_the_general_eq() {
        let (list, tap) = listed_or_tapped(true, false, false, true);
        assert!(list);
        assert!(tap);
    }

    #[test]
    fn a_remembered_silent_app_stays_listed_without_a_tap() {
        let (list, tap) = listed_or_tapped(false, true, false, true);
        assert!(list);
        assert!(!tap);
    }

    #[test]
    fn an_app_with_its_own_gain_is_tapped_while_its_process_is_alive() {
        let (list, tap) = listed_or_tapped(false, false, true, false);
        assert!(list);
        assert!(tap);
    }
}

struct DeviceFollow {
    known: Option<BTreeSet<String>>,
    followed: Option<String>,
    restore: Option<String>,
}

impl DeviceFollow {
    fn new() -> Self {
        Self {
            known: None,
            followed: None,
            restore: None,
        }
    }

    fn seed(&mut self, devices: Vec<DeviceInfo>) {
        self.known = Some(devices.into_iter().map(|device| device.uid).collect());
    }

    fn forget_unless(&mut self, uid: Option<&str>) {
        if self.followed.as_deref() != uid {
            self.followed = None;
            self.restore = None;
        }
    }

    fn clear_target(&mut self) {
        self.followed = None;
        self.restore = None;
    }

    /// Returns the device id to select, if the default should change.
    fn next(
        &mut self,
        enabled: bool,
        devices: &[DeviceInfo],
        current: Option<&str>,
    ) -> Option<u32> {
        let present: BTreeSet<String> = devices.iter().map(|device| device.uid.clone()).collect();
        let Some(known) = self.known.clone() else {
            self.known = Some(present);
            return None;
        };
        let mut switch_to = None;
        if let Some(followed) = self.followed.clone() {
            if present.contains(&followed) && current != Some(followed.as_str()) {
                self.followed = None;
                self.restore = None;
            } else if !present.contains(&followed) {
                if let Some(restore) = self.restore.clone() {
                    switch_to = devices
                        .iter()
                        .find(|device| device.uid == restore)
                        .map(|device| device.id);
                }
                self.followed = None;
                self.restore = None;
            }
        }
        if enabled {
            if let Some(device) = added_output(&known, devices) {
                if current != Some(device.uid.as_str()) {
                    self.restore = current.map(str::to_string);
                    self.followed = Some(device.uid.clone());
                    switch_to = Some(device.id);
                }
            }
        }
        self.known = Some(present);
        switch_to
    }
}

fn added_output<'a>(known: &BTreeSet<String>, devices: &'a [DeviceInfo]) -> Option<&'a DeviceInfo> {
    devices.iter().find(|device| !known.contains(&device.uid))
}

fn listed_or_tapped(
    playing: bool,
    remembered: bool,
    own_processing: bool,
    general_shaped: bool,
) -> (bool, bool) {
    let list = playing || remembered || own_processing;
    let tap = own_processing || (playing && general_shaped);
    (list, tap)
}

impl Drop for Engine {
    fn drop(&mut self) {
        if self.dirty {
            self.store.save();
        }
        // `running` drops after this, which stops every tap.
        self.running.clear();
    }
}
