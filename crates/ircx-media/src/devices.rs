//! The microphone and speaker, through cpal.
//!
//! The streams live on a thread of their own, because a stream is not `Send`
//! everywhere, and the call reaches them only through the ring buffers in
//! `AudioEnds`.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use tracing::warn;

use crate::resample::Resampler;
use crate::{AudioEnds, AudioPorts, MediaError, FRAME, RATE};

/// How much the speaker gathers before it starts, and again after it ran dry:
/// enough to ride out a late packet.
const PRIME: usize = FRAME * 6;

/// The most the speaker lets build up before it drops the oldest, so a burst
/// does not become a delay that never goes away.
const MOST_QUEUED: usize = FRAME * 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// Stable across runs, for settings to keep.
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default)]
pub struct Devices {
    pub inputs: Vec<Device>,
    pub outputs: Vec<Device>,
}

/// Every microphone and speaker the system reports.
pub fn list() -> Devices {
    let host = cpal::default_host();
    let describe = |device: cpal::Device| {
        let id = device.id().ok()?.to_string();
        let name = device
            .description()
            .map(|description| description.name().to_string())
            .unwrap_or_else(|_| id.clone());
        let name = name.trim().trim_end_matches(',').trim().to_string();
        worth_offering(&id).then_some(Device { id, name })
    };
    Devices {
        inputs: host
            .input_devices()
            .map(|devices| devices.filter_map(describe).collect())
            .unwrap_or_default(),
        outputs: host
            .output_devices()
            .map(|devices| devices.filter_map(describe).collect())
            .unwrap_or_default(),
    }
}

/// Whether a device is one a person would pick. ALSA reports every plugin it
/// has and each card several times over (`hw`, `plughw`, `front`, the
/// surround layouts), so of ALSA's only the sound servers and one entry a
/// card are kept; its `default` is what choosing none already means. Other
/// systems list devices, not ways of reaching them, and are kept whole.
fn worth_offering(id: &str) -> bool {
    let Some(alsa) = id.strip_prefix("alsa:") else {
        return true;
    };
    matches!(alsa, "pipewire" | "pulse" | "jack")
        || alsa.starts_with("sysdefault:")
        || alsa.starts_with("hdmi:")
}

/// Open sound devices. Dropping this closes them.
pub struct Sound {
    stop: Option<mpsc::Sender<()>>,
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.stop.take();
    }
}

/// Opens a microphone and a speaker, by id, or the system's choice for
/// `None`, and returns the call's ends of them.
pub fn open(
    input: Option<String>,
    output: Option<String>,
) -> Result<(AudioPorts, Sound), MediaError> {
    let (ports, ends) = AudioPorts::pair();
    let (opened, result) = mpsc::channel();
    let (stop, stopped) = mpsc::channel::<()>();
    thread::Builder::new()
        .name("ircx-sound".into())
        .spawn(move || {
            let streams = streams(input.as_deref(), output.as_deref(), ends);
            match streams {
                Ok(streams) => {
                    let _ = opened.send(Ok(()));
                    // Blocks until `Sound` is dropped.
                    let _ = stopped.recv();
                    drop(streams);
                }
                Err(error) => {
                    let _ = opened.send(Err(error));
                }
            }
        })
        .map_err(|error| MediaError::Device(error.to_string()))?;
    result
        .recv()
        .map_err(|_| MediaError::Device("The sound devices stopped answering".into()))??;
    Ok((ports, Sound { stop: Some(stop) }))
}

/// A microphone open on its own, for Settings to show how loud it hears.
/// Dropping it closes the microphone.
pub struct Listening {
    level: Arc<AtomicU32>,
    _sound: Sound,
}

impl Listening {
    /// The loudest sample heard lately, from 0 to 1.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }
}

/// How often the level is taken, and how quickly it falls back between
/// sounds, so the meter moves the way a voice does.
const LEVEL_EVERY: Duration = Duration::from_millis(40);
const LEVEL_FALLS: f32 = 0.8;

/// Opens only the microphone, by id or the system's choice, and keeps its
/// level. No speaker is opened, so a test cannot howl.
pub fn listen(input: Option<String>) -> Result<Listening, MediaError> {
    let level = Arc::new(AtomicU32::new(0));
    let kept = level.clone();
    let (opened, result) = mpsc::channel();
    let (stop, stopped) = mpsc::channel::<()>();
    thread::Builder::new()
        .name("ircx-mic-test".into())
        .spawn(move || {
            let (producer, mut consumer) = HeapRb::<f32>::new(RATE as usize).split();
            let host = cpal::default_host();
            let stream = input
                .as_deref()
                .and_then(|id| find(host.input_devices(), id).or_else(|| gone("microphone", id)))
                .or_else(|| host.default_input_device())
                .ok_or_else(|| MediaError::Device("No microphone was found".into()))
                .and_then(|microphone| capture(&microphone, producer))
                .and_then(|stream| stream.play().map(|()| stream).map_err(device));
            let stream = match stream {
                Ok(stream) => {
                    let _ = opened.send(Ok(()));
                    stream
                }
                Err(error) => {
                    let _ = opened.send(Err(error));
                    return;
                }
            };
            let mut shown = 0f32;
            let mut heard = Vec::new();
            while let Err(mpsc::RecvTimeoutError::Timeout) = stopped.recv_timeout(LEVEL_EVERY) {
                heard.clear();
                heard.extend(consumer.pop_iter());
                let peak = heard
                    .iter()
                    .fold(0f32, |peak, sample| peak.max(sample.abs()));
                shown = peak.max(shown * LEVEL_FALLS).min(1.0);
                kept.store(shown.to_bits(), Ordering::Relaxed);
            }
            drop(stream);
        })
        .map_err(|error| MediaError::Device(error.to_string()))?;
    result
        .recv()
        .map_err(|_| MediaError::Device("The microphone stopped answering".into()))??;
    Ok(Listening {
        level,
        _sound: Sound { stop: Some(stop) },
    })
}

fn streams(
    input: Option<&str>,
    output: Option<&str>,
    ends: AudioEnds,
) -> Result<(Stream, Stream), MediaError> {
    let host = cpal::default_host();
    // A chosen device that has gone, a headset unplugged, leaves the call
    // with the system's choice rather than without sound.
    let microphone = input
        .and_then(|id| find(host.input_devices(), id).or_else(|| gone("microphone", id)))
        .or_else(|| host.default_input_device())
        .ok_or_else(|| MediaError::Device("No microphone was found".into()))?;
    let speaker = output
        .and_then(|id| find(host.output_devices(), id).or_else(|| gone("speaker", id)))
        .or_else(|| host.default_output_device())
        .ok_or_else(|| MediaError::Device("No speaker or headphones were found".into()))?;

    let capture = capture(&microphone, ends.microphone)?;
    let playback = playback(&speaker, ends.speaker)?;
    capture.play().map_err(device)?;
    playback.play().map_err(device)?;
    Ok((capture, playback))
}

fn gone(what: &str, id: &str) -> Option<cpal::Device> {
    warn!(%id, "the chosen {what} is not there; using the system's");
    None
}

fn find<I: Iterator<Item = cpal::Device>>(
    devices: Result<I, cpal::Error>,
    id: &str,
) -> Option<cpal::Device> {
    devices
        .ok()?
        .find(|device| device.id().is_ok_and(|found| found.to_string() == id))
}

fn device(error: impl std::fmt::Display) -> MediaError {
    MediaError::Device(format!("The sound device failed: {error}"))
}

fn capture(device: &cpal::Device, microphone: HeapProd<f32>) -> Result<Stream, MediaError> {
    let supported = device.default_input_config().map_err(device_error)?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.into();
    match format {
        SampleFormat::F32 => capture_as::<f32>(device, config, microphone),
        SampleFormat::I16 => capture_as::<i16>(device, config, microphone),
        SampleFormat::U16 => capture_as::<u16>(device, config, microphone),
        SampleFormat::I32 => capture_as::<i32>(device, config, microphone),
        other => Err(MediaError::Device(format!(
            "The microphone sends {other} samples, which ircx cannot read"
        ))),
    }
}

fn capture_as<T>(
    device: &cpal::Device,
    config: StreamConfig,
    mut microphone: HeapProd<f32>,
) -> Result<Stream, MediaError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels).max(1);
    let mut resampler = Resampler::new(config.sample_rate, RATE);
    let mut mono = Vec::new();
    let mut resampled = Vec::new();
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                mono.clear();
                mono.extend(data.chunks(channels).map(|frame| {
                    frame.iter().map(|s| f32::from_sample(*s)).sum::<f32>() / channels as f32
                }));
                resampled.clear();
                resampler.process(&mono, &mut resampled);
                microphone.push_slice(&resampled);
            },
            |error| warn!(%error, "microphone"),
            None,
        )
        .map_err(device_error)
}

fn playback(device: &cpal::Device, speaker: HeapCons<f32>) -> Result<Stream, MediaError> {
    let supported = device.default_output_config().map_err(device_error)?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.into();
    match format {
        SampleFormat::F32 => playback_as::<f32>(device, config, speaker),
        SampleFormat::I16 => playback_as::<i16>(device, config, speaker),
        SampleFormat::U16 => playback_as::<u16>(device, config, speaker),
        SampleFormat::I32 => playback_as::<i32>(device, config, speaker),
        other => Err(MediaError::Device(format!(
            "The speaker takes {other} samples, which ircx cannot write"
        ))),
    }
}

fn playback_as<T>(
    device: &cpal::Device,
    config: StreamConfig,
    mut speaker: HeapCons<f32>,
) -> Result<Stream, MediaError>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels).max(1);
    let mut resampler = Resampler::new(RATE, config.sample_rate);
    let mut chunk = [0.0; FRAME];
    let mut ready: Vec<f32> = Vec::new();
    let mut primed = false;
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let wanted = data.len() / channels;
                let queued = speaker.occupied_len();
                if queued > MOST_QUEUED {
                    speaker.skip(queued - PRIME);
                }
                if !primed && speaker.occupied_len() >= PRIME {
                    primed = true;
                }
                while primed && ready.len() < wanted {
                    let read = speaker.pop_slice(&mut chunk);
                    if read == 0 {
                        // Ran dry: wait to gather again rather than stutter.
                        primed = false;
                        break;
                    }
                    resampler.process(&chunk[..read], &mut ready);
                }
                let take = ready.len().min(wanted);
                for (frame, sample) in data.chunks_mut(channels).zip(ready.drain(..take)) {
                    frame.fill(T::from_sample(sample));
                }
                for frame in data.chunks_mut(channels).skip(take) {
                    frame.fill(T::EQUILIBRIUM);
                }
            },
            |error| warn!(%error, "speaker"),
            None,
        )
        .map_err(device_error)
}

fn device_error(error: impl std::fmt::Display) -> MediaError {
    MediaError::Device(format!("The sound device could not be opened: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_alsa_servers_and_cards_but_not_its_plugins() {
        let offered = [
            "alsa:pipewire",
            "alsa:pulse",
            "alsa:sysdefault:CARD=Generic_1",
            "alsa:hdmi:CARD=Generic,DEV=1",
            "wasapi:{0.0.1.00000000}",
            "coreaudio:BuiltInSpeakerDevice",
        ];
        let hidden = [
            "alsa:default",
            "alsa:null",
            "alsa:speexrate",
            "alsa:upmix",
            "alsa:hw:CARD=1,DEV=0",
            "alsa:plughw:CARD=1,DEV=0",
            "alsa:front:CARD=Generic_1,DEV=0",
            "alsa:surround51:CARD=Generic_1,DEV=0",
            "alsa:usbstream:CARD=acp",
        ];
        assert!(offered.iter().all(|id| worth_offering(id)));
        assert!(hidden.iter().all(|id| !worth_offering(id)));
    }
}
