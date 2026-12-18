//! Check GitHub Releases and swap in a newer Gainlet.app.
//!
//! The running binary cannot replace itself. A small script waits until this
//! process exits, then installs the downloaded app and opens it.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const ASSET_NAME: &str = "Gainlet-macos.zip";
const LATEST: &str = "https://api.github.com/repos/amirtq/gainlet/releases/latest";
const CHECK_INTERVAL: Duration = Duration::from_secs(2 * 60 * 60);

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub url: String,
}

#[derive(Clone, Debug)]
pub enum UpdateState {
    Idle,
    Checking,
    Available(Release),
    Downloading(Release),
    Failed {
        release: Option<Release>,
        message: String,
    },
}

#[derive(Clone, Debug)]
pub enum UpdateNotice {
    Available(Release),
    UpToDate,
    Error(String),
}

enum Event {
    Checked {
        manual: bool,
        result: Result<Option<Release>, String>,
    },
    Downloaded(Result<PathBuf, String>),
}

pub struct Updater {
    tx: Sender<Event>,
    rx: Receiver<Event>,
    state: UpdateState,
    pending_install: Option<PathBuf>,
    notice: Option<UpdateNotice>,
    last_check: Instant,
    busy: bool,
}

impl Updater {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let mut updater = Self {
            tx: tx.clone(),
            rx,
            state: UpdateState::Idle,
            pending_install: None,
            notice: None,
            last_check: Instant::now(),
            busy: false,
        };
        updater.check(false);
        updater
    }

    /// Start a GitHub check. Manual checks can report that nothing is new.
    pub fn check(&mut self, manual: bool) {
        if self.busy || matches!(self.state, UpdateState::Downloading(_)) {
            return;
        }
        self.busy = true;
        self.last_check = Instant::now();
        if manual {
            self.state = UpdateState::Checking;
        }
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::Checked {
                manual,
                result: check_latest(),
            });
        });
    }

    pub fn check_if_due(&mut self) {
        if self.last_check.elapsed() >= CHECK_INTERVAL {
            self.check(false);
        }
    }

    pub fn take_notice(&mut self) -> Option<UpdateNotice> {
        self.notice.take()
    }

    pub fn state(&self) -> &UpdateState {
        &self.state
    }

    pub fn poll(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Checked { manual, result } => {
                    self.busy = false;
                    if matches!(self.state, UpdateState::Downloading(_)) {
                        continue;
                    }
                    match result {
                        Ok(Some(release)) => {
                            self.notice = Some(UpdateNotice::Available(release.clone()));
                            self.state = UpdateState::Available(release);
                        }
                        Ok(None) => {
                            self.state = UpdateState::Idle;
                            if manual {
                                self.notice = Some(UpdateNotice::UpToDate);
                            }
                        }
                        Err(message) => {
                            if manual {
                                self.notice = Some(UpdateNotice::Error(message.clone()));
                            }
                            if matches!(self.state, UpdateState::Checking | UpdateState::Idle) {
                                self.state = UpdateState::Idle;
                            }
                        }
                    }
                }
                Event::Downloaded(Ok(path)) => self.pending_install = Some(path),
                Event::Downloaded(Err(message)) => {
                    if let Some(release) = self.release().cloned() {
                        self.state = UpdateState::Failed {
                            release: Some(release),
                            message,
                        };
                    }
                }
            }
        }
    }

    pub fn ready(&self) -> bool {
        self.pending_install.is_some()
    }

    pub fn fail(&mut self, message: String) {
        if let Some(release) = self.release().cloned() {
            self.state = UpdateState::Failed {
                release: Some(release),
                message,
            };
        }
    }

    pub fn start_download(&mut self) {
        let Some(release) = self.release().cloned() else {
            return;
        };
        if matches!(self.state, UpdateState::Downloading(_)) {
            return;
        }
        self.state = UpdateState::Downloading(release.clone());
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::Downloaded(download(&release.url)));
        });
    }

    /// Launch the installer and return once it is waiting for this process to exit.
    pub fn begin_install(&mut self) -> Result<(), String> {
        let zip = self
            .pending_install
            .take()
            .ok_or_else(|| "the update has not finished downloading".to_string())?;
        let dest = installed_app()?;
        let script = write_installer_script()?;
        Command::new("/bin/bash")
            .arg(&script)
            .arg(std::process::id().to_string())
            .arg(&zip)
            .arg(&dest)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| format!("could not start the installer: {err}"))?;
        Ok(())
    }

    fn release(&self) -> Option<&Release> {
        match &self.state {
            UpdateState::Available(release) | UpdateState::Downloading(release) => Some(release),
            UpdateState::Failed {
                release: Some(release),
                ..
            } => Some(release),
            UpdateState::Idle
            | UpdateState::Checking
            | UpdateState::Failed { release: None, .. } => None,
        }
    }
}

fn check_latest() -> Result<Option<Release>, String> {
    let agent = agent();
    let response = match agent
        .get(LATEST)
        .set("User-Agent", &format!("Gainlet/{VERSION}"))
        .set("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(response) => response,
        Err(ureq::Error::Status(404, _)) => return Ok(None),
        Err(err) => return Err(err.to_string()),
    };
    let release: GithubRelease = response.into_json().map_err(|err| err.to_string())?;
    let Some(asset) = release
        .assets
        .into_iter()
        .find(|asset| asset.name == ASSET_NAME)
    else {
        return Ok(None);
    };
    let version = release.tag_name.trim().trim_start_matches('v').to_string();
    if !is_newer(&version, VERSION) {
        return Ok(None);
    }
    Ok(Some(Release {
        version,
        url: asset.browser_download_url,
    }))
}

fn download(url: &str) -> Result<PathBuf, String> {
    let dir = cache_dir()?;
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let path = dir.join(ASSET_NAME);
    let response = agent()
        .get(url)
        .set("User-Agent", &format!("Gainlet/{VERSION}"))
        .call()
        .map_err(|err| err.to_string())?;
    let mut file = File::create(&path).map_err(|err| err.to_string())?;
    std::io::copy(&mut response.into_reader(), &mut file).map_err(|err| err.to_string())?;
    file.flush().map_err(|err| err.to_string())?;
    Ok(path)
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(180))
        .build()
}

fn installed_app() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    let app = exe
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .ok_or_else(|| "could not find the Gainlet app bundle".to_string())?;
    if app.extension().and_then(|ext| ext.to_str()) != Some("app") {
        return Err(
            "This copy was not started from Gainlet.app, so it cannot replace itself.".to_string(),
        );
    }
    Ok(app.to_path_buf())
}

fn cache_dir() -> Result<PathBuf, String> {
    dirs::cache_dir()
        .or_else(dirs::data_dir)
        .map(|dir| dir.join("Gainlet"))
        .ok_or_else(|| "could not find a cache directory".to_string())
}

fn write_installer_script() -> Result<PathBuf, String> {
    let path = cache_dir()?.join("install-update.sh");
    fs::write(&path, INSTALLER).map_err(|err| err.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
            .map_err(|err| err.to_string())?;
    }
    Ok(path)
}

const INSTALLER: &str = r#"#!/bin/bash
set -euo pipefail
pid="$1"
zip="$2"
dest="$3"
while kill -0 "$pid" 2>/dev/null; do
  sleep 0.2
done
work=$(mktemp -d)
ditto -x -k "$zip" "$work"
if [[ ! -d "$work/Gainlet.app" ]]; then
  echo "archive did not contain Gainlet.app" >&2
  exit 1
fi
rm -rf "$dest"
ditto "$work/Gainlet.app" "$dest"
xattr -dr com.apple.quarantine "$dest" || true
rm -rf "$work"
open "$dest"
"#;

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

fn is_newer(remote: &str, current: &str) -> bool {
    match (parse_version(remote), parse_version(current)) {
        (Some(remote), Some(current)) => remote > current,
        _ => false,
    }
}

fn parse_version(version: &str) -> Option<(u64, u64, u64)> {
    let version = version.trim().trim_start_matches('v');
    let mut parts = version.split('.');
    Some((
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_version_is_detected() {
        assert!(is_newer("0.2.0", "0.1.0"));
        assert!(is_newer("v0.1.1", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.1.1"));
        assert!(!is_newer("nope", "0.1.0"));
    }
}
