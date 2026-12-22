//! The microphone and speaker, through cpal.
//!
//! The streams live on a thread of their own, because a stream is not `Send`
//! everywhere, and the call reaches them only through the ring buffers in
//! `AudioEnds`. That thread also moves the call to another device when one is
//! unplugged.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use tracing::warn;

use crate::player::give_way;
use crate::resample::Resampler;
use crate::{AudioPorts, MediaError, FRAME, RATE};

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

/// How often the sound thread looks for a device that went away, and how long
/// it leaves between tries at finding another.
const CHECK_EVERY: Duration = Duration::from_millis(200);
const TRY_AGAIN_AFTER: Duration = Duration::from_secs(2);

/// Open sound devices. Dropping this closes them.
pub struct Sound {
    stop: Option<mpsc::Sender<()>>,
    trouble: tokio::sync::mpsc::UnboundedReceiver<String>,
}

impl Sound {
    /// What happened to a device during the call, as a sentence for the
    /// person in it. `None` once there will be no more.
    pub async fn trouble(&mut self) -> Option<String> {
        self.trouble.recv().await
    }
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
    let (tell, trouble) = tokio::sync::mpsc::unbounded_channel();
    thread::Builder::new()
        .name("ircx-sound".into())
        .spawn(move || {
            let microphone = Arc::new(Mutex::new(ends.microphone));
            let speaker = Arc::new(Mutex::new(ends.speaker));
            let mut microphone = Line::new(MICROPHONE, input, move |chosen, lost| {
                open_microphone(chosen, microphone.clone(), lost)
            });
            let mut speaker = Line::new(SPEAKER, output, move |chosen, lost| {
                // A call's own sounds may have the one stream a device allows.
                open_speaker(chosen, speaker.clone(), lost.clone()).or_else(
                    |error| match give_way() {
                        true => open_speaker(chosen, speaker.clone(), lost),
                        false => Err(error),
                    },
                )
            });
            if let Err(error) = microphone.start().and_then(|()| speaker.start()) {
                let _ = opened.send(Err(error));
                return;
            }
            let _ = opened.send(Ok(()));
            // Until `Sound` is dropped.
            while let Err(mpsc::RecvTimeoutError::Timeout) = stopped.recv_timeout(CHECK_EVERY) {
                let now = Instant::now();
                for said in [microphone.check(now), speaker.check(now)]
                    .into_iter()
                    .flatten()
                {
                    let _ = tell.send(said);
                }
            }
        })
        .map_err(|error| MediaError::Device(error.to_string()))?;
    result
        .recv()
        .map_err(|_| MediaError::Device("The sound devices stopped answering".into()))??;
    let sound = Sound {
        stop: Some(stop),
        trouble,
    };
    Ok((ports, sound))
}

/// The words for one side of the sound.
struct Words {
    what: &'static str,
    without: &'static str,
}

const MICROPHONE: Words = Words {
    what: "microphone",
    without: "so the other person cannot hear you",
};
const SPEAKER: Words = Words {
    what: "speaker or headphones",
    without: "so you cannot hear the other person",
};

/// Set by a stream's error callback once its device is gone.
pub(crate) type Lost = Arc<AtomicBool>;

/// A stream, and the name of the device it is on.
type Opened<S> = (S, String);

/// One side of the sound for as long as the call lasts, on whichever device
/// is there for it. `S` is the stream, dropped to close it.
struct Line<S, F> {
    words: Words,
    chosen: Option<String>,
    open: F,
    stream: Option<S>,
    lost: Lost,
    name: String,
    try_again: Option<Instant>,
}

impl<S, F> Line<S, F>
where
    F: FnMut(Option<&str>, Lost) -> Result<Opened<S>, MediaError>,
{
    fn new(words: Words, chosen: Option<String>, open: F) -> Self {
        Self {
            words,
            chosen,
            open,
            stream: None,
            lost: Lost::default(),
            name: String::new(),
            try_again: None,
        }
    }

    fn start(&mut self) -> Result<(), MediaError> {
        // A flag of its own, so a late word from the last stream is not
        // taken for one about this.
        self.lost = Lost::default();
        let (stream, name) = (self.open)(self.chosen.as_deref(), self.lost.clone())?;
        self.stream = Some(stream);
        self.name = name;
        self.try_again = None;
        Ok(())
    }

    /// Finds another device when this one has gone, and says what changed.
    fn check(&mut self, now: Instant) -> Option<String> {
        let went = self.stream.is_some() && self.lost.load(Ordering::Relaxed);
        if !went && self.try_again.is_none_or(|at| now < at) {
            return None;
        }
        // Closed first: some systems give a device to one stream at a time.
        self.stream = None;
        let before = std::mem::take(&mut self.name);
        let what = self.words.what;
        match self.start() {
            // The same device with new settings is nothing to mention.
            Ok(()) if self.name == before => None,
            Ok(()) if went => Some(format!(
                "Your {what} went away, so the call is using {} now",
                self.name
            )),
            Ok(()) => Some(format!("The call is using {} now", self.name)),
            Err(error) => {
                warn!(%error, what, "no device to go on with");
                self.try_again = Some(now + TRY_AGAIN_AFTER);
                went.then(|| {
                    format!(
                        "Your {what} went away and there is no other, {}",
                        self.words.without
                    )
                })
            }
        }
    }
}

/// A microphone open on its own, for Settings to show how loud it hears.
/// Dropping it closes the microphone.
pub struct Listening {
    level: Arc<AtomicU32>,
    /// Dropping it stops the thread the microphone is on.
    _stop: mpsc::Sender<()>,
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
                .and_then(|microphone| {
                    let producer = Arc::new(Mutex::new(producer));
                    capture(&microphone, producer, Lost::default())
                })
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
    Ok(Listening { level, _stop: stop })
}

/// Opens the chosen microphone. One that has gone, a headset unplugged, leaves
/// the call with the system's choice rather than without sound.
fn open_microphone(
    chosen: Option<&str>,
    microphone: Shared<HeapProd<f32>>,
    lost: Lost,
) -> Result<Opened<Stream>, MediaError> {
    let host = cpal::default_host();
    let found = chosen
        .and_then(|id| find(host.input_devices(), id).or_else(|| gone("microphone", id)))
        .or_else(|| host.default_input_device())
        .ok_or_else(|| MediaError::Device("No microphone was found".into()))?;
    let stream = capture(&found, microphone, lost)?;
    stream.play().map_err(device)?;
    Ok((stream, name_of(&found)))
}

/// The same for the speaker.
pub(crate) fn open_speaker(
    chosen: Option<&str>,
    speaker: Shared<HeapCons<f32>>,
    lost: Lost,
) -> Result<Opened<Stream>, MediaError> {
    let host = cpal::default_host();
    let found = chosen
        .and_then(|id| find(host.output_devices(), id).or_else(|| gone("speaker", id)))
        .or_else(|| host.default_output_device())
        .ok_or_else(|| MediaError::Device("No speaker or headphones were found".into()))?;
    let stream = playback(&found, speaker, lost)?;
    stream.play().map_err(device)?;
    Ok((stream, name_of(&found)))
}

fn name_of(device: &cpal::Device) -> String {
    let name = device
        .description()
        .map(|description| description.name().to_string())
        .unwrap_or_else(|_| "another device".into());
    name.trim().trim_end_matches(',').trim().to_string()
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

/// Whether a stream is over, rather than having stumbled.
fn is_gone(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated | ErrorKind::HostUnavailable
    )
}

fn trouble_with(what: &'static str, lost: Lost) -> impl FnMut(cpal::Error) + Send + 'static {
    move |error| {
        warn!(%error, "{what}");
        if is_gone(error.kind()) {
            lost.store(true, Ordering::Relaxed);
        }
    }
}

/// The call's end of a ring buffer. Only one stream uses it at a time, so the
/// lock is free whenever the sound callback asks; it is there to hand the
/// buffer on when the device changes.
pub(crate) type Shared<T> = Arc<Mutex<T>>;

fn capture(
    device: &cpal::Device,
    microphone: Shared<HeapProd<f32>>,
    lost: Lost,
) -> Result<Stream, MediaError> {
    let supported = device.default_input_config().map_err(device_error)?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.into();
    match format {
        SampleFormat::F32 => capture_as::<f32>(device, config, microphone, lost),
        SampleFormat::I16 => capture_as::<i16>(device, config, microphone, lost),
        SampleFormat::U16 => capture_as::<u16>(device, config, microphone, lost),
        SampleFormat::I32 => capture_as::<i32>(device, config, microphone, lost),
        other => Err(MediaError::Device(format!(
            "The microphone sends {other} samples, which ircx cannot read"
        ))),
    }
}

fn capture_as<T>(
    device: &cpal::Device,
    config: StreamConfig,
    microphone: Shared<HeapProd<f32>>,
    lost: Lost,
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
                if let Ok(mut microphone) = microphone.try_lock() {
                    microphone.push_slice(&resampled);
                }
            },
            trouble_with("microphone", lost),
            None,
        )
        .map_err(device_error)
}

fn playback(
    device: &cpal::Device,
    speaker: Shared<HeapCons<f32>>,
    lost: Lost,
) -> Result<Stream, MediaError> {
    let supported = device.default_output_config().map_err(device_error)?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.into();
    match format {
        SampleFormat::F32 => playback_as::<f32>(device, config, speaker, lost),
        SampleFormat::I16 => playback_as::<i16>(device, config, speaker, lost),
        SampleFormat::U16 => playback_as::<u16>(device, config, speaker, lost),
        SampleFormat::I32 => playback_as::<i32>(device, config, speaker, lost),
        other => Err(MediaError::Device(format!(
            "The speaker takes {other} samples, which ircx cannot write"
        ))),
    }
}

fn playback_as<T>(
    device: &cpal::Device,
    config: StreamConfig,
    speaker: Shared<HeapCons<f32>>,
    lost: Lost,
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
                let Ok(mut speaker) = speaker.try_lock() else {
                    data.fill(T::EQUILIBRIUM);
                    return;
                };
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
            trouble_with("speaker", lost),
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

    /// A stand-in for a device: opening it fails while nothing is plugged in.
    #[test]
    fn moves_to_another_device_when_one_goes() {
        let there = std::cell::RefCell::new(Some("Headset"));
        let flag = std::cell::RefCell::new(Lost::default());
        let mut line = Line::new(MICROPHONE, None, |_, lost| {
            *flag.borrow_mut() = lost;
            let name = there
                .borrow()
                .ok_or_else(|| MediaError::Device("none".into()))?;
            Ok(((), name.to_string()))
        });
        let pull = || flag.borrow().store(true, Ordering::Relaxed);
        let now = Instant::now();
        line.start().unwrap();
        assert_eq!(line.check(now), None);

        // Its settings changed: opened again without a word.
        pull();
        assert_eq!(line.check(now), None);

        *there.borrow_mut() = Some("Built-in");
        pull();
        assert_eq!(
            line.check(now).unwrap(),
            "Your microphone went away, so the call is using Built-in now"
        );

        // Nothing left: said once, then tried again until something is there.
        *there.borrow_mut() = None;
        pull();
        assert!(line.check(now).unwrap().contains("cannot hear you"));
        assert_eq!(line.check(now), None);
        let later = now + TRY_AGAIN_AFTER;
        assert_eq!(line.check(later), None);
        *there.borrow_mut() = Some("Headset");
        assert_eq!(
            line.check(later + TRY_AGAIN_AFTER).unwrap(),
            "The call is using Headset now"
        );
    }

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
