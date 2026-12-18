//! Ten-band peaking EQ. Curves are decibels; each chain turns them into
//! biquads for its own sample rate.

use serde::{Deserialize, Serialize};

pub const BANDS: usize = 10;
pub const CHANNELS: usize = 8;
pub const FREQUENCIES: [f32; BANDS] = [
    32.0, 64.0, 125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 16_000.0,
];

const Q: f32 = 1.41421356;

pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub bands: [f32; BANDS],
}

pub const PRESETS: &[Preset] = &[
    Preset {
        id: "normal",
        label: "Normal",
        bands: [0.0; BANDS],
    },
    Preset {
        id: "rock",
        label: "Rock",
        bands: [5.0, 4.0, 3.0, 1.0, -1.0, -1.0, 1.0, 3.0, 4.0, 5.0],
    },
    Preset {
        id: "jazz",
        label: "Jazz",
        bands: [3.0, 2.0, 1.0, 2.0, -1.0, -1.0, 0.0, 1.0, 2.0, 3.0],
    },
    Preset {
        id: "pop",
        label: "Pop",
        bands: [-1.0, 2.0, 4.0, 4.0, 2.0, 0.0, -1.0, -1.0, 2.0, 3.0],
    },
    Preset {
        id: "classical",
        label: "Classical",
        bands: [4.0, 3.0, 2.0, 1.0, -1.0, -1.0, 0.0, 2.0, 3.0, 4.0],
    },
    Preset {
        id: "vocal",
        label: "Vocal",
        bands: [-2.0, -1.0, 0.0, 1.0, 3.0, 4.0, 4.0, 2.0, 0.0, -1.0],
    },
    Preset {
        id: "bass",
        label: "Bass",
        bands: [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    },
];

pub const CUSTOM: &str = "custom";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct EqCurve {
    #[serde(default = "normal_id")]
    pub preset: String,
    #[serde(default)]
    pub bands: [f32; BANDS],
}

fn normal_id() -> String {
    "normal".to_string()
}

impl Default for EqCurve {
    fn default() -> Self {
        Self::normal()
    }
}

impl EqCurve {
    pub fn normal() -> Self {
        Self {
            preset: normal_id(),
            bands: [0.0; BANDS],
        }
    }

    pub fn from_preset(id: &str) -> Option<Self> {
        PRESETS
            .iter()
            .find(|preset| preset.id == id)
            .map(|preset| Self {
                preset: preset.id.to_string(),
                bands: preset.bands,
            })
    }

    pub fn is_flat(&self) -> bool {
        self.bands.iter().all(|band| band.abs() < 0.05)
    }

    /// Untouched per-app curve: still the Normal preset, so turning inheritance
    /// off should copy the general curve instead of keeping silence.
    pub fn is_normal(&self) -> bool {
        self.is_flat() && (self.preset == "normal" || self.preset.is_empty())
    }

    pub fn preset_index(&self) -> isize {
        PRESETS
            .iter()
            .position(|preset| preset.id == self.preset)
            .map(|index| index as isize)
            .unwrap_or(PRESETS.len() as isize)
    }
}

pub fn preset_label(id: &str) -> &'static str {
    PRESETS
        .iter()
        .find(|preset| preset.id == id)
        .map(|preset| preset.label)
        .unwrap_or("Custom")
}

pub fn match_preset(bands: &[f32; BANDS]) -> &'static str {
    PRESETS
        .iter()
        .find(|preset| {
            preset
                .bands
                .iter()
                .zip(bands)
                .all(|(want, got)| (want - got).abs() < 0.05)
        })
        .map(|preset| preset.id)
        .unwrap_or(CUSTOM)
}

pub fn band_label(index: usize) -> &'static str {
    match index {
        0 => "32",
        1 => "64",
        2 => "125",
        3 => "250",
        4 => "500",
        5 => "1k",
        6 => "2k",
        7 => "4k",
        8 => "8k",
        _ => "16k",
    }
}

#[derive(Clone, Copy)]
pub struct Biquad {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

impl Biquad {
    pub fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }

    fn is_passthrough(self) -> bool {
        (self.b0 - 1.0).abs() < 1.0e-5 && self.b1.abs() < 1.0e-5 && self.b2.abs() < 1.0e-5
    }

    pub fn process(self, z1: &mut f32, z2: &mut f32, x: f32) -> f32 {
        let y = self.b0 * x + *z1;
        *z1 = self.b1 * x - self.a1 * y + *z2;
        *z2 = self.b2 * x - self.a2 * y;
        y
    }
}

#[derive(Clone, Copy)]
pub struct EqCoeffs {
    pub bands: [Biquad; BANDS],
    pub bypass: bool,
}

impl EqCoeffs {
    pub fn design(bands_db: &[f32; BANDS], sample_rate: f32) -> Self {
        let mut bands = [Biquad::identity(); BANDS];
        for (index, db) in bands_db.iter().enumerate() {
            bands[index] = peaking(*db, FREQUENCIES[index], sample_rate);
        }
        let bypass = bands.iter().all(|band| band.is_passthrough());
        Self { bands, bypass }
    }
}

pub fn peaking(db: f32, freq: f32, sample_rate: f32) -> Biquad {
    if db.abs() < 0.05 || freq <= 0.0 || sample_rate < 1_000.0 || freq >= sample_rate * 0.45 {
        return Biquad::identity();
    }
    let a = 10f32.powf(db / 40.0);
    let omega = std::f32::consts::TAU * freq / sample_rate;
    let alpha = omega.sin() / (2.0 * Q);
    let cos = omega.cos();
    let b0 = 1.0 + alpha * a;
    let b1 = -2.0 * cos;
    let b2 = 1.0 - alpha * a;
    let a0 = 1.0 + alpha / a;
    let a1 = -2.0 * cos;
    let a2 = 1.0 - alpha / a;
    Biquad {
        b0: b0 / a0,
        b1: b1 / a0,
        b2: b2 / a0,
        a1: a1 / a0,
        a2: a2 / a0,
    }
}

#[derive(Clone, Copy)]
pub struct EqState {
    z1: [[f32; BANDS]; CHANNELS],
    z2: [[f32; BANDS]; CHANNELS],
}

impl EqState {
    pub fn new() -> Self {
        Self {
            z1: [[0.0; BANDS]; CHANNELS],
            z2: [[0.0; BANDS]; CHANNELS],
        }
    }

    pub fn clear(&mut self) {
        *self = Self::new();
    }
}

pub struct EqRuntime<'a> {
    coeffs: EqCoeffs,
    state: &'a mut EqState,
}

impl<'a> EqRuntime<'a> {
    pub fn new(coeffs: EqCoeffs, state: &'a mut EqState) -> Self {
        Self { coeffs, state }
    }

    pub fn apply(&mut self, channel: usize, sample: f32) -> f32 {
        let channel = channel.min(CHANNELS - 1);
        let mut y = sample;
        for band in 0..BANDS {
            let coeff = self.coeffs.bands[band];
            if coeff.is_passthrough() {
                continue;
            }
            y = coeff.process(
                &mut self.state.z1[channel][band],
                &mut self.state.z2[channel][band],
                y,
            );
        }
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_is_flat_and_other_presets_are_not() {
        assert!(EqCurve::normal().is_flat());
        assert!(!EqCurve::from_preset("rock").unwrap().is_flat());
        assert!(EqCurve::from_preset("missing").is_none());
    }

    #[test]
    fn moved_band_becomes_custom_until_it_matches_again() {
        let mut bands = EqCurve::from_preset("rock").unwrap().bands;
        assert_eq!(match_preset(&bands), "rock");
        bands[0] = 0.0;
        assert_eq!(match_preset(&bands), CUSTOM);
        bands = [0.0; BANDS];
        assert_eq!(match_preset(&bands), "normal");
    }

    #[test]
    fn a_flat_band_does_not_change_the_sample() {
        let coeff = peaking(0.0, 1_000.0, 48_000.0);
        let mut z1 = 0.0;
        let mut z2 = 0.0;
        let y = coeff.process(&mut z1, &mut z2, 0.25);
        assert!((y - 0.25).abs() < 1.0e-5);
    }

    #[test]
    fn a_boost_at_the_tone_frequency_makes_it_louder() {
        let coeffs = EqCoeffs::design(
            &[0.0, 0.0, 0.0, 0.0, 0.0, 12.0, 0.0, 0.0, 0.0, 0.0],
            48_000.0,
        );
        assert!(!coeffs.bypass);
        let mut state = EqState::new();
        let mut runtime = EqRuntime::new(coeffs, &mut state);
        let mut in_energy = 0.0;
        let mut out_energy = 0.0;
        for n in 1_000..3_000 {
            let x = (std::f32::consts::TAU * 1_000.0 * n as f32 / 48_000.0).sin() * 0.1;
            let y = runtime.apply(0, x);
            in_energy += x * x;
            out_energy += y * y;
        }
        assert!(out_energy > in_energy * 4.0);
    }
}
