//! Group Core Audio process objects into the apps a person recognizes.
//!
//! Chrome, Electron, and Safari publish audio from helper processes. The
//! outermost `.app` on the executable path is the owner. WebKit's GPU process
//! lives outside Safari.app, so the responsible pid is used for that case,
//! unless that responsible process is the terminal that launched a tool.

use coreaudio::{
    AudioObject, PROCESS_BUNDLE_ID, PROCESS_IS_RUNNING_OUTPUT, PROCESS_PID, Process, System,
};
use plist::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct TrackedApp {
    pub key: String,
    pub name: String,
    pub bundle_path: Option<String>,
    pub process_ids: Vec<u32>,
    pub playing: bool,
    pub in_applications: bool,
}

pub fn list_apps(system: &AudioObject<System>) -> Vec<TrackedApp> {
    let Ok(processes) = system.processes() else {
        return Vec::new();
    };
    let self_pid = std::process::id() as i32;
    let mut grouped: BTreeMap<String, TrackedApp> = BTreeMap::new();

    for process in processes {
        let Some(raw) = describe(&process, self_pid) else {
            continue;
        };
        grouped
            .entry(raw.key.clone())
            .and_modify(|app| {
                app.process_ids.push(raw.id);
                app.playing |= raw.playing;
                if app.bundle_path.is_none() {
                    app.bundle_path = raw.bundle_path.clone();
                }
            })
            .or_insert(TrackedApp {
                key: raw.key,
                name: raw.name,
                bundle_path: raw.bundle_path,
                process_ids: vec![raw.id],
                playing: raw.playing,
                in_applications: raw.in_applications,
            });
    }

    let mut apps: Vec<_> = grouped.into_values().collect();
    for app in &mut apps {
        app.process_ids.sort_unstable();
        app.process_ids.dedup();
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

struct RawProc {
    id: u32,
    key: String,
    name: String,
    bundle_path: Option<String>,
    playing: bool,
    in_applications: bool,
}

fn describe(process: &AudioObject<Process>, self_pid: i32) -> Option<RawProc> {
    let pid = process.get_property(PROCESS_PID).ok()?;
    if pid <= 0 || pid == self_pid {
        return None;
    }
    let playing = process
        .get_property(PROCESS_IS_RUNNING_OUTPUT)
        .unwrap_or(false);
    let bundle = process.get_property(PROCESS_BUNDLE_ID).unwrap_or_default();
    if bundle == "com.gainlet.Gainlet" {
        return None;
    }

    let owner = owner_for_pid(pid).or_else(|| fallback_owner(pid, &bundle))?;
    if owner.name.eq_ignore_ascii_case("gainlet") {
        return None;
    }
    Some(RawProc {
        id: process.id(),
        key: owner.key,
        name: owner.name,
        bundle_path: owner.bundle_path,
        playing,
        in_applications: owner.in_applications,
    })
}

struct Owner {
    key: String,
    name: String,
    bundle_path: Option<String>,
    in_applications: bool,
}

fn owner_for_pid(pid: i32) -> Option<Owner> {
    let path = process_path(pid)?;
    if let Some(owner) = owner_from_path(&path) {
        return Some(owner);
    }
    let responsible = responsible_pid(pid)?;
    if responsible == pid {
        return None;
    }
    let path = process_path(responsible)?;
    let owner = owner_from_path(&path)?;
    if is_terminal(&owner.key) {
        return None;
    }
    Some(owner)
}

fn fallback_owner(pid: i32, bundle: &str) -> Option<Owner> {
    if !bundle.is_empty() {
        return Some(Owner {
            key: bundle.to_string(),
            name: bundle.rsplit('.').next().unwrap_or(bundle).to_string(),
            bundle_path: None,
            in_applications: false,
        });
    }
    let path = process_path(pid)?;
    let name = path.file_name()?.to_string_lossy().into_owned();
    if name.is_empty() {
        return None;
    }
    Some(Owner {
        key: format!("proc:{name}"),
        name,
        bundle_path: None,
        in_applications: false,
    })
}

fn owner_from_path(path: &Path) -> Option<Owner> {
    let app = outermost_app(path)?;
    let info = app.join("Contents/Info.plist");
    let value = Value::from_file(&info).ok()?;
    let dict = value.as_dictionary()?;
    let bundle_id = dict
        .get("CFBundleIdentifier")
        .and_then(Value::as_string)
        .unwrap_or("")
        .to_string();
    if bundle_id.is_empty() {
        return None;
    }
    let name = dict
        .get("CFBundleDisplayName")
        .and_then(Value::as_string)
        .or_else(|| dict.get("CFBundleName").and_then(Value::as_string))
        .unwrap_or_else(|| app.file_stem().and_then(|s| s.to_str()).unwrap_or("App"))
        .to_string();
    Some(Owner {
        key: bundle_id,
        name,
        bundle_path: Some(app.to_string_lossy().into_owned()),
        in_applications: in_applications(&app),
    })
}

fn outermost_app(path: &Path) -> Option<PathBuf> {
    let mut found = None;
    for ancestor in path.ancestors() {
        if ancestor.extension().and_then(|ext| ext.to_str()) == Some("app") {
            found = Some(ancestor.to_path_buf());
        }
    }
    found
}

fn in_applications(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.starts_with("/Applications/")
        || text.starts_with("/System/Applications/")
        || text.contains("/Applications/")
}

fn is_terminal(bundle_id: &str) -> bool {
    matches!(
        bundle_id,
        "com.apple.Terminal"
            | "com.googlecode.iterm2"
            | "com.github.wez.wezterm"
            | "com.mitchellh.ghostty"
            | "dev.warp.Warp-Stable"
            | "org.alacritty"
            | "net.kovidgoyal.kitty"
    )
}

fn process_path(pid: i32) -> Option<PathBuf> {
    let mut buffer = vec![0u8; 4096];
    let length = unsafe {
        libc::proc_pidpath(
            pid,
            buffer.as_mut_ptr() as *mut libc::c_void,
            buffer.len() as u32,
        )
    };
    if length <= 0 {
        return None;
    }
    let length = length as usize;
    buffer.truncate(length.min(buffer.len()));
    let text = String::from_utf8_lossy(&buffer);
    let text = text.trim_end_matches('\0');
    if text.is_empty() {
        None
    } else {
        Some(PathBuf::from(text))
    }
}

fn responsible_pid(pid: i32) -> Option<i32> {
    let mut responsible = 0;
    let status = unsafe { responsibility_get_pid_responsible_for_pid(pid, &mut responsible) };
    if status == 0 && responsible > 1 {
        Some(responsible)
    } else {
        None
    }
}

unsafe extern "C" {
    fn responsibility_get_pid_responsible_for_pid(pid: i32, responsible_pid: *mut i32) -> i32;
}
