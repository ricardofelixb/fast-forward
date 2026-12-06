use cpal::{
    Device, DeviceId, ErrorKind, HostId, SampleFormat, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};

use super::{InputBackend, InputConfig, InputDevice, InputFailure, InputFormat, OpenedInput};

#[cfg(all(test, target_os = "linux"))]
mod tests;

pub(crate) fn cpal_input() -> impl InputBackend {
    PinnedInput(CpalInventory)
}

// Only host I/O is replaceable. Listing and selecting use the same policy in tests and production.
trait Inventory: Send {
    type Device;

    fn hosts(&self) -> Vec<HostId>;
    fn devices(
        &self,
        host: HostId,
    ) -> Result<impl Iterator<Item = (DeviceId, Self::Device)>, InputFailure>;
    fn name(&self, device: &Self::Device) -> Option<String>;
    fn open(&mut self, device: Self::Device) -> Result<OpenedInput, InputFailure>;
}

struct PinnedInput<I>(I);

impl<I: Inventory> InputBackend for PinnedInput<I> {
    fn list(&mut self) -> Result<Vec<InputDevice>, InputFailure> {
        let mut inputs = Vec::new();
        for host in self.0.hosts() {
            let devices = self
                .0
                .devices(host)
                .map_err(|_backend| InputFailure::Inventory)?;
            inputs.extend(devices.filter(|(id, _)| pinned(id)).map(|(id, device)| {
                let id = id.to_string();
                let name = self.0.name(&device).unwrap_or_else(|| id.clone());
                InputDevice { id, name }
            }));
        }
        Ok(inputs)
    }

    fn open(&mut self, id: &str) -> Result<OpenedInput, InputFailure> {
        let requested: DeviceId = id.parse().map_err(|_invalid_id| InputFailure::NotFound)?;
        if requested.to_string() != id || !pinned(&requested) {
            return Err(InputFailure::NotFound);
        }
        let device = unique(
            self.0
                .devices(requested.host())?
                .filter_map(|(id, device)| (id == requested).then_some(device)),
        )?;
        self.0.open(device)
    }
}

struct CpalInventory;

impl Inventory for CpalInventory {
    type Device = Device;

    fn hosts(&self) -> Vec<HostId> {
        cpal::available_hosts()
    }

    fn devices(
        &self,
        host: HostId,
    ) -> Result<impl Iterator<Item = (DeviceId, Device)>, InputFailure> {
        let host =
            cpal::host_from_id(host).map_err(|e| failure(e.kind(), InputFailure::NotFound))?;
        let devices = host
            .input_devices()
            .map_err(|e| failure(e.kind(), InputFailure::Inventory))?;
        Ok(devices.filter_map(|device| device.id().ok().map(|id| (id, device))))
    }

    fn name(&self, device: &Device) -> Option<String> {
        device.description().ok().map(|info| info.name().to_owned())
    }

    fn open(&mut self, device: Device) -> Result<OpenedInput, InputFailure> {
        let supported = device
            .default_input_config()
            .map_err(|e| failure(e.kind(), InputFailure::Config))?;
        let format = match supported.sample_format() {
            SampleFormat::F32 => InputFormat::F32,
            SampleFormat::I16 => InputFormat::I16,
            SampleFormat::U16 => InputFormat::U16,
            _ => return Err(InputFailure::UnsupportedFormat),
        };
        let config = InputConfig {
            channels: supported.channels(),
            sample_rate_hz: supported.sample_rate(),
            format,
        };
        OpenedInput::start(config, |mut samples, errors| {
            let config = StreamConfig::from(supported);
            let on_error = move |error: cpal::Error| {
                let kind = error.kind();
                if kind != ErrorKind::RealtimeDenied {
                    errors.report(failure(kind, InputFailure::Stream));
                }
            };
            let stream = match format {
                InputFormat::F32 => device.build_input_stream(
                    config,
                    move |data, _| samples.f32(data),
                    on_error,
                    None,
                ),
                InputFormat::I16 => device.build_input_stream(
                    config,
                    move |data, _| samples.i16(data),
                    on_error,
                    None,
                ),
                InputFormat::U16 => device.build_input_stream(
                    config,
                    move |data, _| samples.u16(data),
                    on_error,
                    None,
                ),
            }
            .map_err(|e| failure(e.kind(), InputFailure::Build))?;
            stream
                .play()
                .map_err(|e| failure(e.kind(), InputFailure::Play))?;
            Ok(stream)
        })
    }
}

// `device_by_id` would accept the first match. Open the unique handle from the
// fresh inventory instead, so a second lookup cannot resolve to another device.
fn unique<T>(mut matches: impl Iterator<Item = T>) -> Result<T, InputFailure> {
    let device = matches.next().ok_or(InputFailure::NotFound)?;
    if matches.next().is_some() {
        return Err(InputFailure::Ambiguous);
    }
    Ok(device)
}

fn failure(kind: ErrorKind, otherwise: InputFailure) -> InputFailure {
    match kind {
        ErrorKind::PermissionDenied => InputFailure::PermissionDenied,
        ErrorKind::DeviceChanged => InputFailure::DeviceChanged,
        ErrorKind::DeviceNotAvailable | ErrorKind::HostUnavailable => InputFailure::Disconnected,
        ErrorKind::StreamInvalidated => InputFailure::Invalidated,
        ErrorKind::Xrun => InputFailure::Xrun,
        _ => otherwise,
    }
}

fn pinned(id: &DeviceId) -> bool {
    let token = id.id();
    if token.is_empty() || token == "default" {
        return false;
    }
    // Allow only backends with known concrete routes. JACK/browser/Null handles
    // and ALSA's arbitrary PCM plugins cannot establish a pinned capture route.
    match id.host().name() {
        "PipeWire" => !matches!(token, "sink_default" | "input_default" | "output_default"),
        "ALSA" | "Alsa" => {
            // ALSA's numbered card aliases can silently target a different card.
            token
                .strip_prefix("hw:CARD=")
                .or_else(|| token.strip_prefix("plughw:CARD="))
                .and_then(|value| value.split_once(",DEV="))
                .is_some_and(|(card, dev)| {
                    !card.is_empty()
                        && card.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        && !card.bytes().all(|b| b.is_ascii_digit())
                        && !dev.is_empty()
                        && dev.bytes().all(|b| b.is_ascii_digit())
                })
        }
        "AAudio" => token != "-1",
        "CoreAudio" | "WASAPI" | "ASIO" | "PulseAudio" => true,
        _ => false,
    }
}
