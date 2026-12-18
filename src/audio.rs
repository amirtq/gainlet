//! System output, input, and alert volume.
//!
//! Music volume and the alert ("sound effects") volume are different controls
//! even when they point at the same speakers. Alert volume lives in the global
//! preference `com.apple.sound.beep.volume`.

use core_foundation::base::TCFType;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_foundation_sys::base::{CFGetTypeID, CFRelease};
use core_foundation_sys::number::CFNumberRef;
use core_foundation_sys::preferences::{
    CFPreferencesCopyValue, CFPreferencesSetValue, CFPreferencesSynchronize,
    kCFPreferencesAnyApplication, kCFPreferencesAnyHost, kCFPreferencesCurrentUser,
};
use coreaudio::{
    AudioObject, DEVICE_BUFFER_FRAME_SIZE, DEVICE_BUFFER_FRAME_SIZE_RANGE,
    DEVICE_CAN_BE_DEFAULT_SYSTEM, DEVICE_INPUT_CAN_BE_DEFAULT, DEVICE_INPUT_VOLUME_SCALAR,
    DEVICE_IS_HIDDEN, DEVICE_NAME, DEVICE_OUTPUT_CAN_BE_DEFAULT, DEVICE_OUTPUT_MUTE,
    DEVICE_OUTPUT_STEREO_PAN, DEVICE_OUTPUT_VOLUME_SCALAR, DEVICE_UID, Device, MissingElement,
    SYSTEM_DEFAULT_INPUT, SYSTEM_DEFAULT_OUTPUT, SYSTEM_DEFAULT_SYSTEM_OUTPUT, Scope, System,
};

use crate::model::DeviceInfo;

const BEEP_VOLUME_KEY: &str = "com.apple.sound.beep.volume";
const OWN_UID_PREFIX: &str = "com.gainlet.";

pub fn system() -> AudioObject<System> {
    AudioObject::<System>::default()
}

pub fn output_devices(system: &AudioObject<System>) -> Vec<DeviceInfo> {
    devices_where(system, Scope::Output, |device| {
        device
            .get_property(DEVICE_OUTPUT_CAN_BE_DEFAULT)
            .unwrap_or(false)
    })
}

pub fn input_devices(system: &AudioObject<System>) -> Vec<DeviceInfo> {
    devices_where(system, Scope::Input, |device| {
        device
            .get_property(DEVICE_INPUT_CAN_BE_DEFAULT)
            .unwrap_or(false)
    })
}

pub fn effects_devices(system: &AudioObject<System>) -> Vec<DeviceInfo> {
    let effects = devices_where(system, Scope::Output, |device| {
        device
            .get_property(DEVICE_CAN_BE_DEFAULT_SYSTEM)
            .unwrap_or(false)
    });
    if effects.is_empty() {
        output_devices(system)
    } else {
        effects
    }
}

fn devices_where(
    system: &AudioObject<System>,
    scope: Scope,
    keep: impl Fn(&AudioObject<Device>) -> bool,
) -> Vec<DeviceInfo> {
    let Ok(devices) = system.devices_with_scope(scope) else {
        return Vec::new();
    };
    let mut listed = Vec::new();
    for device in devices {
        if device.get_property(DEVICE_IS_HIDDEN).unwrap_or(false) {
            continue;
        }
        let Ok(uid) = device.get_property(DEVICE_UID) else {
            continue;
        };
        if uid.starts_with(OWN_UID_PREFIX) {
            continue;
        }
        if !keep(&device) {
            continue;
        }
        let name = device
            .get_property(DEVICE_NAME)
            .unwrap_or_else(|_| uid.clone());
        listed.push(DeviceInfo {
            id: device.id(),
            uid,
            name,
        });
    }
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    listed
}

pub fn default_device(system: &AudioObject<System>, scope: Scope) -> Option<u32> {
    let id = match scope {
        Scope::Output => system.get_property(SYSTEM_DEFAULT_OUTPUT).ok()?,
        Scope::Input => system.get_property(SYSTEM_DEFAULT_INPUT).ok()?,
        Scope::Global => return None,
    };
    Some(id)
}

pub fn effects_device(system: &AudioObject<System>) -> Option<u32> {
    system.get_property(SYSTEM_DEFAULT_SYSTEM_OUTPUT).ok()
}

pub fn set_default_device(
    system: &AudioObject<System>,
    scope: Scope,
    id: u32,
) -> Result<(), String> {
    match scope {
        Scope::Output => system
            .set_property(SYSTEM_DEFAULT_OUTPUT, id)
            .map_err(|err| err.to_string()),
        Scope::Input => system
            .set_property(SYSTEM_DEFAULT_INPUT, id)
            .map_err(|err| err.to_string()),
        Scope::Global => Err("no global default device".to_string()),
    }
}

pub fn set_effects_device(system: &AudioObject<System>, id: u32) -> Result<(), String> {
    system
        .set_property(SYSTEM_DEFAULT_SYSTEM_OUTPUT, id)
        .map_err(|err| err.to_string())
}

pub fn device_uid(id: u32) -> Option<String> {
    AudioObject::<Device>::from(id)
        .get_property(DEVICE_UID)
        .ok()
}

pub fn device_name(id: u32) -> String {
    AudioObject::<Device>::from(id)
        .get_property(DEVICE_NAME)
        .unwrap_or_else(|_| "Unknown device".to_string())
}

/// Master volume as a 0–1 scalar, and the element that accepted the read.
pub fn output_volume(id: u32) -> Option<(u32, f32)> {
    scalar_volume(id, true)
}

pub fn input_volume(id: u32) -> Option<(u32, f32)> {
    scalar_volume(id, false)
}

fn scalar_volume(id: u32, output: bool) -> Option<(u32, f32)> {
    let device = AudioObject::<Device>::from(id);
    for element in [0, 1, 2] {
        let read = if output {
            device.get_property(DEVICE_OUTPUT_VOLUME_SCALAR.for_element(element))
        } else {
            device.get_property(DEVICE_INPUT_VOLUME_SCALAR.for_element(element))
        };
        if let Ok(value) = read {
            return Some((element, value.clamp(0.0, 1.0)));
        }
    }
    None
}

pub fn set_output_volume(id: u32, element: u32, volume: f32) -> Result<(), String> {
    let device = AudioObject::<Device>::from(id);
    device
        .set_property(
            DEVICE_OUTPUT_VOLUME_SCALAR.for_element(element),
            volume.clamp(0.0, 1.0),
        )
        .map_err(|err| err.to_string())
}

pub fn set_input_volume(id: u32, element: u32, volume: f32) -> Result<(), String> {
    let device = AudioObject::<Device>::from(id);
    device
        .set_property(
            DEVICE_INPUT_VOLUME_SCALAR.for_element(element),
            volume.clamp(0.0, 1.0),
        )
        .map_err(|err| err.to_string())
}

pub fn output_muted(id: u32) -> bool {
    let device = AudioObject::<Device>::from(id);
    for element in [0, 1] {
        if let Ok(muted) = device.get_property(DEVICE_OUTPUT_MUTE.for_element(element)) {
            return muted;
        }
    }
    false
}

pub fn set_output_muted(id: u32, muted: bool) -> Result<(), String> {
    let device = AudioObject::<Device>::from(id);
    for element in [0, 1] {
        if device
            .set_property(DEVICE_OUTPUT_MUTE.for_element(element), muted)
            .is_ok()
        {
            return Ok(());
        }
    }
    Err("this output has no mute control".to_string())
}

pub fn output_balance(id: u32) -> Option<f32> {
    let device = AudioObject::<Device>::from(id);
    for element in [0, 1] {
        if let Ok(pan) = device.get_property(DEVICE_OUTPUT_STEREO_PAN.for_element(element)) {
            return Some(pan.clamp(0.0, 1.0));
        }
    }
    None
}

pub fn set_output_balance(id: u32, pan: f32) -> Result<(), String> {
    let device = AudioObject::<Device>::from(id);
    let pan = pan.clamp(0.0, 1.0);
    for element in [0, 1] {
        if device
            .set_property(DEVICE_OUTPUT_STEREO_PAN.for_element(element), pan)
            .is_ok()
        {
            return Ok(());
        }
    }
    Err("this output has no balance control".to_string())
}

pub fn beep_volume() -> f32 {
    let key = CFString::new(BEEP_VOLUME_KEY);
    unsafe {
        let raw = CFPreferencesCopyValue(
            key.as_concrete_TypeRef(),
            kCFPreferencesAnyApplication,
            kCFPreferencesCurrentUser,
            kCFPreferencesAnyHost,
        );
        if raw.is_null() {
            return 1.0;
        }
        if CFGetTypeID(raw) != CFNumber::type_id() {
            CFRelease(raw);
            return 1.0;
        }
        let number = CFNumber::wrap_under_create_rule(raw as CFNumberRef);
        number
            .to_f64()
            .map(|value| value as f32)
            .unwrap_or(1.0)
            .clamp(0.0, 1.0)
    }
}

pub fn set_beep_volume(volume: f32) -> Result<(), String> {
    let key = CFString::new(BEEP_VOLUME_KEY);
    let number = CFNumber::from(volume.clamp(0.0, 1.0));
    unsafe {
        CFPreferencesSetValue(
            key.as_concrete_TypeRef(),
            number.as_concrete_TypeRef() as _,
            kCFPreferencesAnyApplication,
            kCFPreferencesCurrentUser,
            kCFPreferencesAnyHost,
        );
        if CFPreferencesSynchronize(
            kCFPreferencesAnyApplication,
            kCFPreferencesCurrentUser,
            kCFPreferencesAnyHost,
        ) == 0
        {
            return Err("could not store the alert volume".to_string());
        }
    }
    Ok(())
}

/// Ask the aggregate for a ~1024-frame buffer when the device allows it.
pub fn prefer_buffer_size(id: u32) {
    let device = AudioObject::<Device>::from(id);
    let Ok(range) = device.get_property(DEVICE_BUFFER_FRAME_SIZE_RANGE) else {
        return;
    };
    let Some(size) = range
        .valid_sizes()
        .into_iter()
        .filter(|size| *size <= 1024)
        .max()
        .or_else(|| range.valid_sizes().into_iter().next_back())
    else {
        return;
    };
    let _ = device.set_property(DEVICE_BUFFER_FRAME_SIZE, size);
}
