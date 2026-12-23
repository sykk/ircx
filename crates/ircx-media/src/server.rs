//! A voice room carried by a LiveKit server: the same microphone, echo
//! cancellation, speaker and camera as a call, with LiveKit in place of the
//! peer connections. Frames are end-to-end encrypted with the room's shared
//! key, and nothing is published until that key is known.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_util::StreamExt;
use ringbuf::traits::{Consumer, Observer, Producer};
use livekit::e2ee::key_provider::{KeyProvider, KeyProviderOptions};
use livekit::e2ee::{E2eeOptions, EncryptionType};
use livekit::options::{TrackPublishOptions, VideoCodec};
use livekit::prelude::*;
use livekit::webrtc::audio_frame::AudioFrame;
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::audio_source::{AudioSourceOptions, RtcAudioSource};
use livekit::webrtc::audio_stream::native::NativeAudioStream;
use livekit::webrtc::prelude::VideoBuffer;
use livekit::webrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
use livekit::webrtc::video_source::native::NativeVideoSource;
use livekit::webrtc::video_source::{RtcVideoSource, VideoResolution};
use livekit::webrtc::video_stream::native::NativeVideoStream;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{interval, MissedTickBehavior};

use crate::engine::AudioPorts;
use crate::video::{Frame, Shown};
use crate::voice::Voice;
use crate::{FRAME, RATE};

/// How far ahead of the speaker the mix may run.
const AHEAD: usize = RATE as usize / 10;

/// How much of one person's sound may wait before the oldest goes.
const MOST_HEARD: usize = RATE as usize / 5;

pub struct ServerSetup {
    pub url: String,
    pub token: String,
    /// A key nobody else knows, for until the room's own key arrives.
    pub placeholder_key: Vec<u8>,
    pub screen: mpsc::Sender<Shown>,
}

/// Someone else in the room, as LiveKit knows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// The account the bot gave them, or `guest:<nick>`.
    pub identity: String,
    /// Their nick when they asked for the token.
    pub name: String,
    /// When they joined, in milliseconds.
    pub joined_at: i64,
}

#[derive(Debug)]
pub enum ServerEvent {
    Connected { identity: String, joined_at: i64 },
    /// Everyone else in the room, earliest joined first.
    People(Vec<Person>),
    Speaking { own: bool, peers: Vec<String> },
    /// Whether this end may send sound and pictures.
    MayTalk(bool),
    /// The room's media ended: `problem` is for the person, where there is one.
    Ended { problem: Option<String> },
}

enum Control {
    Muted(bool),
    Deafened(bool),
    Camera(Option<std::sync::mpsc::Receiver<Frame>>),
    Key(Vec<u8>),
}

/// A running room's media. Dropping it leaves the room.
pub struct ServerMedia {
    control: mpsc::UnboundedSender<Control>,
}

impl ServerMedia {
    pub fn set_muted(&self, muted: bool) {
        let _ = self.control.send(Control::Muted(muted));
    }

    pub fn set_deafened(&self, deafened: bool) {
        let _ = self.control.send(Control::Deafened(deafened));
    }

    pub fn set_camera(&self, camera: Option<std::sync::mpsc::Receiver<Frame>>) {
        let _ = self.control.send(Control::Camera(camera));
    }

    /// The room's key. Sound and pictures go out only once it is set.
    pub fn set_key(&self, key: Vec<u8>) {
        let _ = self.control.send(Control::Key(key));
    }
}

/// Joins the room on the current Tokio runtime. How it goes comes back on
/// `events`.
pub fn start_server(
    setup: ServerSetup,
    ports: AudioPorts,
    events: mpsc::UnboundedSender<ServerEvent>,
) -> ServerMedia {
    let (control, commands) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let problem = run(setup, ports, &events, commands).await;
        let _ = events.send(ServerEvent::Ended { problem });
    });
    ServerMedia { control }
}

type Heard = Arc<Mutex<VecDeque<f32>>>;

struct Sending {
    audio: NativeAudioSource,
    audio_track: LocalAudioTrack,
    audio_published: Option<TrackSid>,
    video: Option<(NativeVideoSource, LocalVideoTrack, (u32, u32))>,
    video_published: Option<TrackSid>,
}

async fn run(
    setup: ServerSetup,
    mut ports: AudioPorts,
    events: &mpsc::UnboundedSender<ServerEvent>,
    mut commands: mpsc::UnboundedReceiver<Control>,
) -> Option<String> {
    let keys = KeyProvider::with_shared_key(KeyProviderOptions::default(), setup.placeholder_key);
    let mut options = RoomOptions::default();
    // A track opened under the placeholder fails to decrypt for good, so
    // nothing is taken until the room's key is known.
    options.auto_subscribe = false;
    options.encryption = Some(E2eeOptions {
        encryption_type: EncryptionType::Gcm,
        key_provider: keys.clone(),
    });
    let (room, mut happened) = match Room::connect(&setup.url, &setup.token, options).await {
        Ok(joined) => joined,
        Err(error) => {
            tracing::warn!(%error, "could not join the room's server");
            return Some("the room's server could not be reached".into());
        }
    };
    let me = room.local_participant();
    // Everyone already there first, so the key is asked of them rather than
    // made afresh.
    let _ = events.send(ServerEvent::People(people(&room)));
    let _ = events.send(ServerEvent::Connected {
        identity: me.identity().to_string(),
        joined_at: me.joined_at(),
    });
    let mut may_talk = me.permission().is_none_or(|p| p.can_publish);
    let _ = events.send(ServerEvent::MayTalk(may_talk));

    let mut voice = match Voice::new() {
        Ok(voice) => voice,
        Err(error) => return Some(error.to_string()),
    };
    let audio = NativeAudioSource::new(AudioSourceOptions::default(), RATE, 1, 100);
    let audio_track =
        LocalAudioTrack::create_audio_track("microphone", RtcAudioSource::Native(audio.clone()));
    let mut sending = Sending {
        audio,
        audio_track,
        audio_published: None,
        video: None,
        video_published: None,
    };
    let mut keyed = false;
    let mut deafened = false;
    let mut camera: Option<std::sync::mpsc::Receiver<Frame>> = None;
    let mut heard: HashMap<String, (Heard, JoinHandle<()>)> = HashMap::new();
    let mut pictures: HashMap<String, JoinHandle<()>> = HashMap::new();

    let mut clock = interval(Duration::from_millis(10));
    clock.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut frame = [0.0f32; FRAME];

    let problem = loop {
        tokio::select! {
            event = happened.recv() => {
                let Some(event) = event else { break None };
                match event {
                    RoomEvent::TrackSubscribed { track, participant, .. } => {
                        let who = participant.identity().to_string();
                        match track {
                            RemoteTrack::Audio(track) => {
                                let buffer: Heard = Arc::default();
                                let task = tokio::spawn(listen(track, buffer.clone()));
                                if let Some((_, old)) = heard.insert(who, (buffer, task)) {
                                    old.abort();
                                }
                            }
                            RemoteTrack::Video(track) => {
                                let task = tokio::spawn(watch(track, who.clone(), setup.screen.clone()));
                                if let Some(old) = pictures.insert(who, task) {
                                    old.abort();
                                }
                            }
                        }
                    }
                    RoomEvent::TrackUnsubscribed { track, participant, .. } => {
                        let who = participant.identity().to_string();
                        match track {
                            RemoteTrack::Audio(_) => {
                                if let Some((_, task)) = heard.remove(&who) {
                                    task.abort();
                                }
                            }
                            RemoteTrack::Video(_) => {
                                if let Some(task) = pictures.remove(&who) {
                                    task.abort();
                                }
                            }
                        }
                    }
                    RoomEvent::ParticipantConnected(_) | RoomEvent::ParticipantDisconnected(_) => {
                        let _ = events.send(ServerEvent::People(people(&room)));
                    }
                    RoomEvent::ActiveSpeakersChanged { speakers } => {
                        let mine = me.identity();
                        let own = speakers.iter().any(|p| p.identity() == mine);
                        let peers = speakers
                            .iter()
                            .filter(|p| p.identity() != mine)
                            .map(|p| p.identity().to_string())
                            .collect();
                        let _ = events.send(ServerEvent::Speaking { own, peers });
                    }
                    RoomEvent::ParticipantPermissionChanged { participant: Participant::Local(_), permission } => {
                        let now = permission.is_none_or(|p| p.can_publish);
                        if now != may_talk {
                            may_talk = now;
                            let _ = events.send(ServerEvent::MayTalk(may_talk));
                            sync(&me, &mut sending, keyed && may_talk, camera.is_some()).await;
                        }
                    }
                    RoomEvent::TrackPublished { publication, .. } if keyed => {
                        publication.set_subscribed(true);
                    }
                    RoomEvent::E2eeStateChanged { participant, state } => {
                        tracing::info!(who = %participant.identity(), ?state, "room encryption");
                    }
                    RoomEvent::Disconnected { reason } => {
                        tracing::info!(?reason, "the room's server let go");
                        break Some("the room's server ended the call".into());
                    }
                    _ => {}
                }
            }
            command = commands.recv() => match command {
                Some(Control::Muted(muted)) => voice.muted = muted,
                Some(Control::Deafened(now)) => deafened = now,
                Some(Control::Camera(frames)) => {
                    camera = frames;
                    sync(&me, &mut sending, keyed && may_talk, camera.is_some()).await;
                }
                Some(Control::Key(key)) => {
                    keys.set_shared_key(key, 0);
                    if !keyed {
                        for person in room.remote_participants().values() {
                            for publication in person.track_publications().values() {
                                publication.set_subscribed(true);
                            }
                        }
                    }
                    keyed = true;
                    sync(&me, &mut sending, may_talk, camera.is_some()).await;
                }
                None => break None,
            },
            _ = clock.tick() => {
                while ports.microphone.occupied_len() >= FRAME {
                    ports.microphone.pop_slice(&mut frame);
                    let clean = voice.clean(&frame);
                    if sending.audio_published.is_some() {
                        let samples: Vec<i16> = clean.iter().map(|s| to_i16(*s)).collect();
                        let _ = sending.audio.capture_frame(&AudioFrame {
                            data: samples.into(),
                            sample_rate: RATE,
                            num_channels: 1,
                            samples_per_channel: FRAME as u32,
                        }).await;
                    }
                }
                mix(&heard, deafened, &mut voice, &mut ports);
                if let Some(frames) = camera.as_ref() {
                    let latest = std::iter::from_fn(|| frames.try_recv().ok()).last();
                    if let Some(picture) = latest {
                        show(&me, &mut sending, picture, keyed && may_talk).await;
                    }
                }
            }
        }
    };
    for (_, (_, task)) in heard {
        task.abort();
    }
    for (_, task) in pictures {
        task.abort();
    }
    let _ = room.close().await;
    problem
}

/// Everyone else, earliest first.
fn people(room: &Room) -> Vec<Person> {
    let mut people: Vec<Person> = room
        .remote_participants()
        .values()
        .map(|p| Person {
            identity: p.identity().to_string(),
            name: p.name(),
            joined_at: p.joined_at(),
        })
        .collect();
    people.sort_by(|a, b| (a.joined_at, &a.identity).cmp(&(b.joined_at, &b.identity)));
    people
}

/// Publishes or takes down the microphone and camera to match what this end
/// may do and has asked for.
async fn sync(me: &LocalParticipant, sending: &mut Sending, may: bool, camera: bool) {
    match (may, sending.audio_published.is_some()) {
        (true, false) => {
            let options = TrackPublishOptions {
                source: TrackSource::Microphone,
                ..Default::default()
            };
            let track = LocalTrack::Audio(sending.audio_track.clone());
            match me.publish_track(track, options).await {
                Ok(publication) => sending.audio_published = Some(publication.sid()),
                Err(error) => tracing::warn!(%error, "the microphone could not be published"),
            }
        }
        (false, true) => {
            if let Some(sid) = sending.audio_published.take() {
                let _ = me.unpublish_track(&sid).await;
            }
        }
        _ => {}
    }
    if !(may && camera) {
        if let Some(sid) = sending.video_published.take() {
            let _ = me.unpublish_track(&sid).await;
        }
    }
}

/// One picture from the camera; the first one, or one of a new size,
/// publishes a camera track to match.
async fn show(me: &LocalParticipant, sending: &mut Sending, picture: Frame, may: bool) {
    if !may {
        return;
    }
    let size = (picture.width, picture.height);
    if sending.video.as_ref().is_none_or(|(_, _, was)| *was != size) {
        if let Some(sid) = sending.video_published.take() {
            let _ = me.unpublish_track(&sid).await;
        }
        let resolution = VideoResolution {
            width: picture.width,
            height: picture.height,
        };
        let source = NativeVideoSource::new(resolution, false);
        let track = LocalVideoTrack::create_video_track("camera", RtcVideoSource::Native(source.clone()));
        sending.video = Some((source, track, size));
    }
    if sending.video_published.is_none() {
        if let Some((_, track, _)) = &sending.video {
            let options = TrackPublishOptions {
                source: TrackSource::Camera,
                video_codec: VideoCodec::VP8,
                simulcast: true,
                ..Default::default()
            };
            match me.publish_track(LocalTrack::Video(track.clone()), options).await {
                Ok(publication) => sending.video_published = Some(publication.sid()),
                Err(error) => {
                    tracing::warn!(%error, "the camera could not be published");
                    return;
                }
            }
        }
    }
    if let Some((source, _, _)) = &sending.video {
        source.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, to_i420(&picture)));
    }
}

/// Fills the speaker from everyone's sound, a frame at a time, and lets the
/// echo canceller hear it.
fn mix(heard: &HashMap<String, (Heard, JoinHandle<()>)>, deafened: bool, voice: &mut Voice, ports: &mut AudioPorts) {
    while ports.speaker.occupied_len() < AHEAD {
        let mut mixed = [0.0f32; FRAME];
        let mut any = false;
        for (buffer, _) in heard.values() {
            let mut buffer = buffer.lock().unwrap_or_else(PoisonError::into_inner);
            if buffer.len() >= FRAME {
                any = true;
                for (out, sample) in mixed.iter_mut().zip(buffer.drain(..FRAME)) {
                    *out += sample;
                }
            }
        }
        if !any {
            return;
        }
        if deafened {
            mixed = [0.0; FRAME];
        }
        mixed.iter_mut().for_each(|s| *s = s.clamp(-1.0, 1.0));
        voice.render(&mixed);
        ports.speaker.push_slice(&mixed);
    }
}

async fn listen(track: RemoteAudioTrack, buffer: Heard) {
    let mut stream = NativeAudioStream::new(track.rtc_track(), RATE as i32, 1);
    while let Some(frame) = stream.next().await {
        let mut buffer = buffer.lock().unwrap_or_else(PoisonError::into_inner);
        buffer.extend(frame.data.iter().map(|s| f32::from(*s) / 32768.0));
        let over = buffer.len().saturating_sub(MOST_HEARD);
        buffer.drain(..over);
    }
}

async fn watch(track: RemoteVideoTrack, who: String, screen: mpsc::Sender<Shown>) {
    let mut stream = NativeVideoStream::new(track.rtc_track());
    while let Some(frame) = stream.next().await {
        let picture = from_i420(&frame.buffer.to_i420());
        if screen.try_send(Shown { peer: who.clone(), frame: picture }).is_err() && screen.is_closed() {
            return;
        }
    }
}

fn to_i16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

fn to_i420(picture: &Frame) -> I420Buffer {
    let (w, h) = (picture.width, picture.height);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let mut buffer = I420Buffer::new(w, h);
    let (sy, su, sv) = buffer.strides();
    let (y, u, v) = buffer.data_mut();
    let luma = (w * h) as usize;
    let chroma = (cw * ch) as usize;
    let data = &picture.data;
    copy_plane(&data[..luma], w, h, y, sy);
    copy_plane(&data[luma..luma + chroma], cw, ch, u, su);
    copy_plane(&data[luma + chroma..luma + 2 * chroma], cw, ch, v, sv);
    buffer
}

fn from_i420(buffer: &I420Buffer) -> Frame {
    let (w, h) = (buffer.width(), buffer.height());
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let (sy, su, sv) = buffer.strides();
    let (y, u, v) = buffer.data();
    let mut data = Vec::with_capacity(Frame::size(w, h));
    for (plane, stride, pw, ph) in [(y, sy, w, h), (u, su, cw, ch), (v, sv, cw, ch)] {
        for row in 0..ph as usize {
            let start = row * stride as usize;
            data.extend_from_slice(&plane[start..start + pw as usize]);
        }
    }
    Frame { width: w, height: h, data }
}

fn copy_plane(from: &[u8], width: u32, height: u32, to: &mut [u8], stride: u32) {
    for row in 0..height as usize {
        let src = &from[row * width as usize..(row + 1) * width as usize];
        let at = row * stride as usize;
        to[at..at + width as usize].copy_from_slice(src);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_survives_the_trip_through_livekit_buffers() {
        let (w, h) = (5, 3);
        let data: Vec<u8> = (0..Frame::size(w, h)).map(|i| i as u8).collect();
        let picture = Frame { width: w, height: h, data };
        assert_eq!(from_i420(&to_i420(&picture)), picture);
    }

    #[test]
    fn samples_round_trip_within_a_step() {
        for s in [-1.0f32, -0.5, 0.0, 0.25, 1.0] {
            assert!((f32::from(to_i16(s)) / 32768.0 - s).abs() < 1e-3);
        }
    }
}
