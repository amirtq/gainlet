//! One app's process tap, played back at a chosen gain.
//!
//! `mutedWhenTapped` silences the app's own output only while this callback is
//! reading the tap. If Gainlet quits or the chain is dropped, the app is heard
//! normally again. Drop order is the tap last: the IO proc is stopped and the
//! aggregate device destroyed in `Drop::drop`, then the tap field is dropped.

use std::cell::UnsafeCell;
use std::ffi::CStr;
use std::mem::size_of;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use core_foundation::array::CFArray;
use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use coreaudio::{
    AudioObject, Device, Process, ProcessTap, STREAM_VIRTUAL_FORMAT, SampleFormat, Scope, TapMute,
};
use objc2_core_audio::{
    AudioDeviceCreateIOProcID, AudioDeviceDestroyIOProcID, AudioDeviceIOProcID, AudioDeviceStart,
    AudioDeviceStop, AudioHardwareCreateAggregateDevice, AudioHardwareDestroyAggregateDevice,
    AudioObjectID, AudioObjectPropertyAddress, AudioObjectSetPropertyData,
    kAudioAggregateDeviceIsPrivateKey, kAudioAggregateDeviceIsStackedKey,
    kAudioAggregateDeviceMainSubDeviceKey, kAudioAggregateDeviceNameKey,
    kAudioAggregateDeviceSubDeviceListKey, kAudioAggregateDeviceTapAutoStartKey,
    kAudioAggregateDeviceTapListKey, kAudioAggregateDeviceUIDKey,
    kAudioDevicePropertyIOProcStreamUsage, kAudioObjectPropertyElementMain,
    kAudioObjectPropertyScopeInput, kAudioSubDeviceUIDKey, kAudioSubTapDriftCompensationKey,
    kAudioSubTapUIDKey,
};
use objc2_core_audio_types::{AudioBufferList, AudioTimeStamp};

use crate::audio::prefer_buffer_size;

static NEXT_UID: AtomicU64 = AtomicU64::new(1);

struct SharedGain {
    target: AtomicU32,
    /// Smoothed gain from the previous buffer. The audio thread is the only writer.
    applied: UnsafeCell<f32>,
}

unsafe impl Sync for SharedGain {}

pub struct AppChain {
    tap: ProcessTap,
    device_id: AudioObjectID,
    proc_id: Option<AudioDeviceIOProcID>,
    gain: Box<SharedGain>,
}

impl AppChain {
    pub fn start(
        processes: &[AudioObject<Process>],
        name: &str,
        device_uid: &str,
        gain: f32,
    ) -> Result<Self, String> {
        if processes.is_empty() {
            return Err("no audio process for this app".to_string());
        }
        let tap = ProcessTap::stereo_mixdown(
            processes,
            &format!("Gainlet {name}"),
            TapMute::MutedWhenTapped,
        )
        .map_err(|err| err.to_string())?;

        let mut chain = Self {
            tap,
            device_id: 0,
            proc_id: None,
            gain: Box::new(SharedGain {
                target: AtomicU32::new(gain.clamp(0.0, 1.5).to_bits()),
                applied: UnsafeCell::new(gain.clamp(0.0, 1.5)),
            }),
        };
        chain.device_id = create_aggregate(name, device_uid, chain.tap.uid())?;
        prefer_buffer_size(chain.device_id);
        ensure_float_output(chain.device_id)?;

        let client = chain.gain.as_mut() as *mut SharedGain as *mut std::ffi::c_void;
        let mut proc_id: AudioDeviceIOProcID = None;
        let status = unsafe {
            AudioDeviceCreateIOProcID(
                chain.device_id,
                Some(io_callback),
                client,
                NonNull::from(&mut proc_id),
            )
        };
        check(status, "create IO proc")?;
        chain.proc_id = Some(proc_id);

        if let Err(err) = enable_tap_stream_only(chain.device_id, proc_id) {
            // Playback still starts. A headset can drop into its microphone
            // profile when this property is rejected, so the failure is logged.
            eprintln!("gainlet: {err}");
        }

        let status = unsafe { AudioDeviceStart(chain.device_id, proc_id) };
        check(status, "start app playback")?;
        Ok(chain)
    }

    pub fn set_gain(&self, gain: f32) {
        self.gain
            .target
            .store(gain.clamp(0.0, 1.5).to_bits(), Ordering::Release);
    }
}

impl Drop for AppChain {
    fn drop(&mut self) {
        unsafe {
            if let Some(proc_id) = self.proc_id.take() {
                if self.device_id != 0 {
                    AudioDeviceStop(self.device_id, proc_id);
                    AudioDeviceDestroyIOProcID(self.device_id, proc_id);
                }
            }
            if self.device_id != 0 {
                AudioHardwareDestroyAggregateDevice(self.device_id);
                self.device_id = 0;
            }
        }
    }
}

fn create_aggregate(name: &str, device_uid: &str, tap_uid: &str) -> Result<AudioObjectID, String> {
    let uid = format!(
        "com.gainlet.{}.{}",
        std::process::id(),
        NEXT_UID.fetch_add(1, Ordering::Relaxed)
    );
    let sub = CFDictionary::from_CFType_pairs(&[(
        cf_key(kAudioSubDeviceUIDKey),
        CFString::new(device_uid).as_CFType(),
    )]);
    let subs = CFArray::from_CFTypes(&[sub]);
    let tap = CFDictionary::from_CFType_pairs(&[
        (
            cf_key(kAudioSubTapUIDKey),
            CFString::new(tap_uid).as_CFType(),
        ),
        (
            cf_key(kAudioSubTapDriftCompensationKey),
            CFBoolean::true_value().as_CFType(),
        ),
    ]);
    let taps = CFArray::from_CFTypes(&[tap]);
    let description = CFDictionary::from_CFType_pairs(&[
        (
            cf_key(kAudioAggregateDeviceNameKey),
            CFString::new(&format!("Gainlet {name}")).as_CFType(),
        ),
        (
            cf_key(kAudioAggregateDeviceUIDKey),
            CFString::new(&uid).as_CFType(),
        ),
        (
            cf_key(kAudioAggregateDeviceMainSubDeviceKey),
            CFString::new(device_uid).as_CFType(),
        ),
        (
            cf_key(kAudioAggregateDeviceIsPrivateKey),
            CFBoolean::true_value().as_CFType(),
        ),
        (
            cf_key(kAudioAggregateDeviceIsStackedKey),
            CFBoolean::false_value().as_CFType(),
        ),
        (
            cf_key(kAudioAggregateDeviceTapAutoStartKey),
            CFBoolean::true_value().as_CFType(),
        ),
        (
            cf_key(kAudioAggregateDeviceSubDeviceListKey),
            subs.as_CFType(),
        ),
        (cf_key(kAudioAggregateDeviceTapListKey), taps.as_CFType()),
    ]);

    let mut id: AudioObjectID = 0;
    let status = unsafe {
        AudioHardwareCreateAggregateDevice(
            &*description.as_concrete_TypeRef().cast(),
            NonNull::from(&mut id),
        )
    };
    check(status, "create aggregate device")?;
    if id == 0 {
        return Err("aggregate device was not created".to_string());
    }
    Ok(id)
}

fn cf_key(key: &CStr) -> CFString {
    CFString::new(&key.to_string_lossy())
}

fn ensure_float_output(device_id: AudioObjectID) -> Result<(), String> {
    let device = AudioObject::<Device>::from(device_id);
    let streams = device
        .streams_with_scope(Scope::Output)
        .map_err(|err| err.to_string())?;
    let Some(stream) = streams.first() else {
        return Err("aggregate has no output stream".to_string());
    };
    let format = stream
        .get_property(STREAM_VIRTUAL_FORMAT)
        .map_err(|err| err.to_string())?;
    match format.sample_format() {
        Some(SampleFormat::F32) => Ok(()),
        other => Err(format!(
            "output format is {other:?}; Gainlet only plays 32-bit float"
        )),
    }
}

/// The aggregate's input list is the device's inputs followed by the tap.
/// Enabling only the last stream keeps a headset microphone closed.
fn enable_tap_stream_only(
    device: AudioObjectID,
    proc_id: AudioDeviceIOProcID,
) -> Result<(), String> {
    let count = AudioObject::<Device>::from(device)
        .streams_with_scope(Scope::Input)
        .map(|streams| streams.len())
        .unwrap_or(0);
    if count == 0 {
        return Ok(());
    }
    let proc_ptr = unsafe { ProcPun { proc: proc_id }.raw };
    if proc_ptr.is_null() {
        return Err("IO proc id was null".to_string());
    }

    let bytes = size_of::<*mut std::ffi::c_void>() + size_of::<u32>() * (1 + count);
    let mut storage = vec![0u64; bytes.div_ceil(8)];
    unsafe {
        let base = storage.as_mut_ptr() as *mut u8;
        (base as *mut *mut std::ffi::c_void).write(proc_ptr);
        let count_ptr = base.add(size_of::<*mut std::ffi::c_void>()) as *mut u32;
        count_ptr.write(count as u32);
        let flags = count_ptr.add(1);
        for index in 0..count {
            flags
                .add(index)
                .write(if index + 1 == count { 1 } else { 0 });
        }
        let mut address = AudioObjectPropertyAddress {
            mSelector: kAudioDevicePropertyIOProcStreamUsage,
            mScope: kAudioObjectPropertyScopeInput,
            mElement: kAudioObjectPropertyElementMain,
        };
        let status = AudioObjectSetPropertyData(
            device,
            NonNull::from(&mut address),
            0,
            std::ptr::null(),
            bytes as u32,
            NonNull::new(base as *mut std::ffi::c_void).unwrap(),
        );
        check(status, "enable only the tap input")?;
    }
    Ok(())
}

union ProcPun {
    proc: AudioDeviceIOProcID,
    raw: *mut std::ffi::c_void,
}

fn check(status: i32, what: &str) -> Result<(), String> {
    if status == 0 {
        Ok(())
    } else {
        Err(format!("{what} failed ({status})"))
    }
}

unsafe extern "C-unwind" fn io_callback(
    _device: AudioObjectID,
    _now: NonNull<AudioTimeStamp>,
    input: NonNull<AudioBufferList>,
    _input_time: NonNull<AudioTimeStamp>,
    output: NonNull<AudioBufferList>,
    _output_time: NonNull<AudioTimeStamp>,
    client: *mut std::ffi::c_void,
) -> i32 {
    if client.is_null() {
        return 0;
    }
    let gain = unsafe { &*(client as *const SharedGain) };
    let target = f32::from_bits(gain.target.load(Ordering::Acquire));
    let start = unsafe { *gain.applied.get() };

    let input = unsafe { input.as_ref() };
    let output = unsafe { output.as_ref() };
    let inputs = buffers(input);
    let outputs = buffers(output);

    // Microphone streams, when present, come before the tap. Only the last
    // enabled buffer is the app's audio.
    let tap = inputs.iter().rev().find(|buffer| {
        !buffer.mData.is_null() && buffer.mNumberChannels > 0 && buffer.mDataByteSize >= 4
    });
    let Some(tap) = tap else {
        unsafe { *gain.applied.get() = target };
        return 0;
    };

    let in_channels = tap.mNumberChannels as usize;
    let in_frames = (tap.mDataByteSize as usize / 4) / in_channels;
    let input_plane = [Plane {
        data: tap.mData as *const f32,
        channels: in_channels,
        frames: in_frames,
    }];

    // The callback must not allocate. Output devices have a handful of buffers;
    // a stack array of 16 covers every real device.
    let mut stack = [PlaneOut {
        data: std::ptr::null_mut(),
        channels: 0,
        frames: 0,
    }; 16];
    let mut used = 0;
    for buffer in outputs {
        if used == stack.len() {
            break;
        }
        if buffer.mData.is_null() || buffer.mNumberChannels == 0 || buffer.mDataByteSize < 4 {
            continue;
        }
        let channels = buffer.mNumberChannels as usize;
        stack[used] = PlaneOut {
            data: buffer.mData as *mut f32,
            channels,
            frames: (buffer.mDataByteSize as usize / 4) / channels,
        };
        used += 1;
    }
    render_planes(&input_plane, &mut stack[..used], start, target);
    unsafe { *gain.applied.get() = target };
    0
}

#[derive(Clone, Copy)]
struct Plane {
    data: *const f32,
    channels: usize,
    frames: usize,
}

#[derive(Clone, Copy)]
struct PlaneOut {
    data: *mut f32,
    channels: usize,
    frames: usize,
}

fn buffers(list: &AudioBufferList) -> &[objc2_core_audio_types::AudioBuffer] {
    if list.mNumberBuffers == 0 {
        return &[];
    }
    unsafe { std::slice::from_raw_parts(list.mBuffers.as_ptr(), list.mNumberBuffers as usize) }
}

/// Copy tapped samples onto the output, ramping from `start_gain` to `end_gain`.
///
/// A single mono output averages every input channel. Several mono buffers are
/// treated as one channel each. Samples are clipped to full scale.
fn render_planes(inputs: &[Plane], outputs: &mut [PlaneOut], start_gain: f32, end_gain: f32) {
    let in_channels: usize = inputs.iter().map(|plane| plane.channels).sum();
    if in_channels == 0 || outputs.is_empty() {
        return;
    }
    let noninterleaved = outputs.len() > 1 && outputs.iter().all(|plane| plane.channels == 1);
    if noninterleaved {
        for (index, output) in outputs.iter_mut().enumerate() {
            let source = if index < in_channels {
                index
            } else {
                index % in_channels
            };
            let frames = output
                .frames
                .min(inputs.iter().map(|plane| plane.frames).min().unwrap_or(0));
            write_channel(inputs, output, frames, source, false, start_gain, end_gain);
        }
        return;
    }

    for output in outputs.iter_mut() {
        let frames = output
            .frames
            .min(inputs.iter().map(|plane| plane.frames).min().unwrap_or(0));
        let average = output.channels == 1 && in_channels > 1;
        if average {
            write_channel(inputs, output, frames, 0, true, start_gain, end_gain);
        } else {
            for channel in 0..output.channels {
                let source = if channel < in_channels {
                    channel
                } else {
                    channel % in_channels
                };
                write_one(
                    inputs, output, frames, channel, source, start_gain, end_gain,
                );
            }
        }
    }
}

fn write_channel(
    inputs: &[Plane],
    output: &mut PlaneOut,
    frames: usize,
    source: usize,
    average: bool,
    start_gain: f32,
    end_gain: f32,
) {
    let in_channels: usize = inputs.iter().map(|plane| plane.channels).sum();
    for frame in 0..frames {
        let gain = ramp(start_gain, end_gain, frame, frames);
        let sample = if average {
            let mut sum = 0.0;
            for channel in 0..in_channels {
                sum += read(inputs, frame, channel);
            }
            sum / in_channels as f32
        } else {
            read(inputs, frame, source)
        };
        write(output, frame, 0, sample * gain);
    }
}

fn write_one(
    inputs: &[Plane],
    output: &mut PlaneOut,
    frames: usize,
    dest: usize,
    source: usize,
    start_gain: f32,
    end_gain: f32,
) {
    for frame in 0..frames {
        let gain = ramp(start_gain, end_gain, frame, frames);
        write(output, frame, dest, read(inputs, frame, source) * gain);
    }
}

fn ramp(start: f32, end: f32, frame: usize, frames: usize) -> f32 {
    if frames <= 1 {
        end
    } else {
        let t = frame as f32 / (frames - 1) as f32;
        start + (end - start) * t
    }
}

fn read(inputs: &[Plane], frame: usize, mut channel: usize) -> f32 {
    for plane in inputs {
        if channel < plane.channels {
            if frame >= plane.frames || plane.data.is_null() {
                return 0.0;
            }
            return unsafe { *plane.data.add(frame * plane.channels + channel) };
        }
        channel -= plane.channels;
    }
    0.0
}

fn write(output: &PlaneOut, frame: usize, channel: usize, sample: f32) {
    if output.data.is_null() || frame >= output.frames || channel >= output.channels {
        return;
    }
    unsafe {
        *output.data.add(frame * output.channels + channel) = sample.clamp(-1.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unity_gain_copies_interleaved_stereo() {
        let input = [0.25f32, -0.5, 0.0, 1.0];
        let mut output = [0.0; 4];
        let inputs = [Plane {
            data: input.as_ptr(),
            channels: 2,
            frames: 2,
        }];
        let mut outputs = [PlaneOut {
            data: output.as_mut_ptr(),
            channels: 2,
            frames: 2,
        }];
        render_planes(&inputs, &mut outputs, 1.0, 1.0);
        assert_eq!(output, input);
    }

    #[test]
    fn half_gain_scales_and_clips() {
        let input = [0.5f32, 2.0];
        let mut output = [0.0; 2];
        let inputs = [Plane {
            data: input.as_ptr(),
            channels: 2,
            frames: 1,
        }];
        let mut outputs = [PlaneOut {
            data: output.as_mut_ptr(),
            channels: 2,
            frames: 1,
        }];
        render_planes(&inputs, &mut outputs, 0.5, 0.5);
        assert_eq!(output[0], 0.25);
        assert_eq!(output[1], 1.0);
    }

    #[test]
    fn mono_output_averages_stereo() {
        let input = [0.2f32, 0.6];
        let mut output = [0.0];
        let inputs = [Plane {
            data: input.as_ptr(),
            channels: 2,
            frames: 1,
        }];
        let mut outputs = [PlaneOut {
            data: output.as_mut_ptr(),
            channels: 1,
            frames: 1,
        }];
        render_planes(&inputs, &mut outputs, 1.0, 1.0);
        assert!((output[0] - 0.4).abs() < 1e-6);
    }

    #[test]
    fn noninterleaved_outputs_keep_their_channel() {
        let input = [0.2f32, 0.8];
        let mut left = [0.0];
        let mut right = [0.0];
        let inputs = [Plane {
            data: input.as_ptr(),
            channels: 2,
            frames: 1,
        }];
        let mut outputs = [
            PlaneOut {
                data: left.as_mut_ptr(),
                channels: 1,
                frames: 1,
            },
            PlaneOut {
                data: right.as_mut_ptr(),
                channels: 1,
                frames: 1,
            },
        ];
        render_planes(&inputs, &mut outputs, 1.0, 1.0);
        assert!((left[0] - 0.2).abs() < 1e-6);
        assert!((right[0] - 0.8).abs() < 1e-6);
    }
}
