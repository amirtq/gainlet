mod apps;
mod audio;
mod chain;
mod engine;
mod eq;
mod mac_ui;
mod menu_bar;
mod model;
mod store;
mod update;

use std::process::ExitCode;

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

fn main() -> ExitCode {
    if std::env::args().skip(1).any(|arg| arg == "--list") {
        return match list_devices() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("{err}");
                ExitCode::from(1)
            }
        };
    }

    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("gainlet: must start on the main thread");
        return ExitCode::from(1);
    };
    let app = NSApplication::sharedApplication(mtm);
    let _ = app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let menu = menu_bar::MenuBar::install().expect("menu bar icon");
    let _session = mac_ui::start(mtm, menu);
    app.activate();
    app.run();
    ExitCode::SUCCESS
}

fn list_devices() -> Result<(), String> {
    let system = audio::system();
    println!("output");
    for device in audio::output_devices(&system) {
        let mark = if audio::default_device(&system, coreaudio::Scope::Output) == Some(device.id) {
            "*"
        } else {
            " "
        };
        let volume = audio::output_volume(device.id)
            .map(|(_, value)| format!("{:.0}%", value * 100.0))
            .unwrap_or_else(|| "—".to_string());
        let balance = audio::output_balance(device.id)
            .map(|pan| format!("{pan:.2}"))
            .unwrap_or_else(|| "n/a".to_string());
        println!(
            " {mark} {volume:>4}  pan {balance:>5}  {}  ({})",
            device.name, device.uid
        );
    }
    println!("input");
    for device in audio::input_devices(&system) {
        let mark = if audio::default_device(&system, coreaudio::Scope::Input) == Some(device.id) {
            "*"
        } else {
            " "
        };
        let volume = audio::input_volume(device.id)
            .map(|(_, value)| format!("{:.0}%", value * 100.0))
            .unwrap_or_else(|| "—".to_string());
        println!(" {mark} {volume:>4}  {}  ({})", device.name, device.uid);
    }
    println!(
        "sound effects  {:.0}%  device {}",
        audio::beep_volume() * 100.0,
        audio::effects_device(&system)
            .map(audio::device_name)
            .unwrap_or_else(|| "none".to_string())
    );
    println!("apps");
    for app in apps::list_apps(&system) {
        let state = if app.playing { "playing" } else { "idle" };
        println!(
            "  {:<8}  {:<24}  {} process{}",
            state,
            app.name,
            app.process_ids.len(),
            if app.process_ids.len() == 1 { "" } else { "es" }
        );
    }
    Ok(())
}
