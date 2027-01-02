//! The microphones to choose from, and which one a recording used.

use cpal::traits::{DeviceTrait, HostTrait};
use serde::{Deserialize, Serialize};

/// How a microphone is connected.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum MicrophoneKind {
    BuiltIn,
    Usb,
    Bluetooth,
    Virtual,
    Other,
}

/// A recording's microphone for the diagnostics. Never its name, which may hold a person's
/// name: the key (made from Windows' id) only tells two microphones of a kind apart.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct Microphone {
    pub kind: MicrophoneKind,
    pub key: u32,
}

impl Microphone {
    /// For the system default: the microphone that is the default now.
    pub(super) fn of(device: &cpal::Device) -> Option<Self> {
        let id = device.id().ok()?;
        // Getting the id has made COM ready on this thread.
        let bus = bus_of(id.id()).unwrap_or_default();
        Some(Self {
            kind: kind_of(&bus),
            key: key_of(id.id()),
        })
    }
}

/// FNV-1a: the same in every version of the app, as the key is kept in a file.
fn key_of(id: &str) -> u32 {
    id.bytes().fold(0x811c_9dc5, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

/// From the name of the part of Windows that found the device. (CPAL's own answer knows
/// neither Bluetooth hands-free, BTHHFENUM, nor virtual devices, ROOT.)
fn kind_of(bus: &str) -> MicrophoneKind {
    match bus {
        "HDAUDIO" | "INTELAUDIO" | "SOUNDWIRE" => MicrophoneKind::BuiltIn,
        "ROOT" | "SW" | "SWD" | "MMDEVAPI" => MicrophoneKind::Virtual,
        _ if bus.starts_with("USB") => MicrophoneKind::Usb,
        _ if bus.starts_with("BTH") => MicrophoneKind::Bluetooth,
        _ => MicrophoneKind::Other,
    }
}

#[cfg(windows)]
fn bus_of(id: &str) -> Option<String> {
    use windows::core::{GUID, HSTRING};
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, STGM_READ};
    /// PKEY_Device_EnumeratorName.
    const BUS: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 24,
    };
    // SAFETY: plain COM calls with valid arguments; every object is released when dropped.
    let bus = unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = devices.GetDevice(&HSTRING::from(id)).ok()?;
        let properties = device.OpenPropertyStore(STGM_READ).ok()?;
        properties.GetValue(&BUS).ok()?
    };
    Some(bus.to_string().to_uppercase())
}

#[cfg(not(windows))]
fn bus_of(_id: &str) -> Option<String> {
    None
}

/// An input device as the settings screen lists it. The id is CPAL's persistent
/// `host:device` string; the name is for display only.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct InputDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Input devices currently present. Devices that cannot report an id are skipped,
/// since they could not be selected again later.
pub fn input_devices() -> Vec<InputDeviceInfo> {
    let host = cpal::default_host();
    let default_id = host
        .default_input_device()
        .and_then(|device| device.id().ok())
        .map(|id| id.to_string());
    let Ok(devices) = host.input_devices() else {
        return Vec::new();
    };
    devices
        .filter_map(|device| {
            let id = device.id().ok()?.to_string();
            let name = device
                .description()
                .map(|description| description.name().to_owned())
                .unwrap_or_else(|_| id.clone());
            Some(InputDeviceInfo {
                is_default: default_id.as_deref() == Some(id.as_str()),
                id,
                name,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_microphone_is_told_by_its_connection_and_a_lasting_key() {
        assert_eq!(kind_of("USB"), MicrophoneKind::Usb);
        assert_eq!(kind_of("BTHHFENUM"), MicrophoneKind::Bluetooth);
        assert_eq!(kind_of("HDAUDIO"), MicrophoneKind::BuiltIn);
        assert_eq!(kind_of("ROOT"), MicrophoneKind::Virtual);
        assert_eq!(kind_of(""), MicrophoneKind::Other);
        // Published values of FNV-1a: the key must not change between versions.
        assert_eq!(key_of(""), 0x811c_9dc5);
        assert_eq!(key_of("a"), 0xe40c_292c);
    }

    /// The microphones of this PC: kind and key only, and how long asking takes.
    /// `cargo test the_microphones_here -- --ignored --nocapture`
    #[test]
    #[ignore = "depends on this PC's microphones"]
    fn the_microphones_here() {
        let host = cpal::default_host();
        let default = host.default_input_device().expect("a microphone");
        let began = std::time::Instant::now();
        let used = Microphone::of(&default).expect("the default microphone");
        println!("default {used:?} in {:?}", began.elapsed());
        let all: Vec<_> = host
            .input_devices()
            .expect("the microphones")
            .filter_map(|device| Microphone::of(&device))
            .collect();
        println!("{all:?}");
        assert!(all.contains(&used));
    }
}
