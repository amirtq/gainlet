/// A Core Audio device the user can pick as an output, input, or alert device.
#[derive(Clone, Debug)]
pub struct DeviceInfo {
    pub id: u32,
    pub uid: String,
    pub name: String,
}

/// One row in the application list.
#[derive(Clone, Debug)]
pub struct AppRow {
    pub key: String,
    pub name: String,
    /// Path of the `.app` bundle, when Gainlet could resolve one.
    pub bundle_path: Option<String>,
    /// The app currently has an output stream running.
    pub playing: bool,
    /// Linear gain. `1.0` is unity, `1.5` is +50%, `0.0` is silence.
    pub gain: f32,
    /// Output device UID, or `None` to inherit the system output.
    pub redirect: Option<String>,
    /// Input device UID, or `None` to inherit the system input.
    pub input_redirect: Option<String>,
    pub favorite: bool,
    /// A process tap is live for this app.
    pub captured: bool,
    /// Hear the general equalizer.
    pub eq_inherit: bool,
    /// Preset id for this app's own curve, or `custom`.
    pub eq_preset: String,
    pub eq_bands: [f32; 10],
}

/// Everything the window draws, owned by the audio engine.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub output_devices: Vec<DeviceInfo>,
    pub input_devices: Vec<DeviceInfo>,
    pub effects_devices: Vec<DeviceInfo>,
    pub output_volume: f32,
    pub output_muted: bool,
    pub output_device: u32,
    /// `0.0` is full left, `0.5` is centered, `1.0` is full right.
    pub balance: f32,
    pub balance_supported: bool,
    pub input_volume: Option<f32>,
    pub input_device: u32,
    /// Alert / sound-effects volume, independent of the music volume.
    pub effects_volume: f32,
    pub effects_device: u32,
    pub apps: Vec<AppRow>,
    pub status: String,
    pub general_preset: String,
    pub general_bands: [f32; 10],
    /// Switch the system output when a new output device is connected.
    pub follow_new_output: bool,
    /// Switch the system input when a new input device is connected.
    pub follow_new_input: bool,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            output_devices: Vec::new(),
            input_devices: Vec::new(),
            effects_devices: Vec::new(),
            output_volume: 1.0,
            output_muted: false,
            output_device: 0,
            balance: 0.5,
            balance_supported: false,
            input_volume: None,
            input_device: 0,
            effects_volume: 1.0,
            effects_device: 0,
            apps: Vec::new(),
            status: "Starting…".to_string(),
            general_preset: "normal".to_string(),
            general_bands: [0.0; 10],
            follow_new_output: false,
            follow_new_input: false,
        }
    }
}
