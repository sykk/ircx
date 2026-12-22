//! One WebRTC connection, sans-IO: str0m with the call's choices made.
//!
//! The side that answers the ring makes the offer, because its handshake is
//! the first to travel; the caller answers it. Only Opus is offered for
//! sound, and VP8 for pictures in a video call.

use std::net::SocketAddr;
use std::time::Instant;

use str0m::change::SdpPendingOffer;
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, KeyframeRequestKind, MediaKind, MediaTime, Mid};
use str0m::net::{Protocol, Receive, Transmit};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc};

use crate::{handshake, MediaError};

pub(crate) enum PeerOutput {
    Transmit(Transmit),
    /// Nothing more until then, unless a packet arrives.
    Timeout(Instant),
    Connected,
    Ice(IceConnectionState),
    /// One Opus packet from the other side.
    Audio(Vec<u8>),
    /// One VP8 frame from the other side, whole. `follows` is false when
    /// packets before it were lost.
    Video {
        frame: Vec<u8>,
        follows: bool,
    },
    /// The other side lost its place in this side's video.
    KeyframeWanted,
    /// The other side closed the connection.
    HungUp,
    /// The connection broke.
    Closed,
}

pub(crate) struct Peer {
    rtc: Rtc,
    pending: Option<SdpPendingOffer>,
    audio: Option<Mid>,
    video: Option<Mid>,
    /// Samples sent so far: the audio's own clock.
    sent: u64,
}

impl Peer {
    fn rtc(now: Instant, candidates: &[Candidate]) -> Rtc {
        let mut rtc = Rtc::builder()
            .clear_codecs()
            .enable_opus(true, false)
            .enable_vp8(cfg!(feature = "video"))
            .build(now);
        for candidate in candidates {
            rtc.add_local_candidate(candidate.clone());
        }
        rtc
    }

    /// The answering side's half: an offer, with this end's candidates in it.
    pub(crate) fn offer(
        now: Instant,
        candidates: &[Candidate],
        video: bool,
    ) -> Result<(Self, String), MediaError> {
        let mut rtc = Self::rtc(now, candidates);
        let mut change = rtc.sdp_api();
        let audio = change.add_media(MediaKind::Audio, Direction::SendRecv, None, None, None);
        let video = (video && cfg!(feature = "video"))
            .then(|| change.add_media(MediaKind::Video, Direction::SendRecv, None, None, None));
        let (offer, pending) = change
            .apply()
            .ok_or_else(|| MediaError::Setup("nothing to offer".into()))?;
        let peer = Self {
            rtc,
            pending: Some(pending),
            audio: Some(audio),
            video,
            sent: 0,
        };
        Ok((peer, handshake::pack(&offer.to_sdp_string())))
    }

    /// The calling side's half: the answer to an offer.
    pub(crate) fn answer(
        now: Instant,
        candidates: &[Candidate],
        offer: &str,
    ) -> Result<(Self, String), MediaError> {
        let offer = handshake::offer(offer)?;
        let mut rtc = Self::rtc(now, candidates);
        let answer = rtc
            .sdp_api()
            .accept_offer(offer)
            .map_err(|error| MediaError::Setup(error.to_string()))?;
        let peer = Self {
            rtc,
            pending: None,
            audio: None,
            video: None,
            sent: 0,
        };
        Ok((peer, handshake::pack(&answer.to_sdp_string())))
    }

    /// The answer to this side's offer arrived.
    pub(crate) fn complete(&mut self, answer: &str) -> Result<(), MediaError> {
        let answer = handshake::answer(answer)?;
        let pending = self.pending.take().ok_or(MediaError::Handshake)?;
        self.rtc
            .sdp_api()
            .accept_answer(pending, answer)
            .map_err(|_| MediaError::Handshake)
    }

    pub(crate) fn receive(
        &mut self,
        now: Instant,
        source: SocketAddr,
        destination: SocketAddr,
        data: &[u8],
    ) -> bool {
        let Ok(contents) = data.try_into() else {
            return false;
        };
        let receive = Receive {
            proto: Protocol::Udp,
            source,
            destination,
            contents,
        };
        let input = Input::Receive(now, receive);
        let accepted = self.rtc.accepts(&input);
        if accepted {
            let _ = self.rtc.handle_input(input);
        }
        accepted
    }

    pub(crate) fn tick(&mut self, now: Instant) {
        let _ = self.rtc.handle_input(Input::Timeout(now));
    }

    pub(crate) fn send_audio(&mut self, now: Instant, packet: &[u8], samples: usize) {
        let Some(writer) = self.audio.and_then(|mid| self.rtc.writer(mid)) else {
            return;
        };
        let Some(pt) = writer
            .payload_params()
            .find(|params| params.spec().codec == Codec::Opus)
            .map(|params| params.pt())
        else {
            return;
        };
        let time = MediaTime::new(self.sent, Frequency::FORTY_EIGHT_KHZ);
        let _ = writer.write(pt, now, time, packet.to_vec());
        self.sent += samples as u64;
    }

    /// One VP8 frame; `time` in 90 kHz ticks.
    pub(crate) fn send_video(&mut self, now: Instant, frame: &[u8], time: u64) {
        let Some(writer) = self.video.and_then(|mid| self.rtc.writer(mid)) else {
            return;
        };
        let Some(pt) = writer
            .payload_params()
            .find(|params| params.spec().codec == Codec::Vp8)
            .map(|params| params.pt())
        else {
            return;
        };
        let time = MediaTime::new(time, Frequency::NINETY_KHZ);
        let _ = writer.write(pt, now, time, frame.to_vec());
    }

    /// Asks the other side to start its video afresh.
    pub(crate) fn request_keyframe(&mut self) {
        if let Some(mut writer) = self.video.and_then(|mid| self.rtc.writer(mid)) {
            let _ = writer.request_keyframe(None, KeyframeRequestKind::Pli);
        }
    }

    pub(crate) fn poll(&mut self) -> PeerOutput {
        loop {
            let output = match self.rtc.poll_output() {
                Ok(output) => output,
                Err(_) => return PeerOutput::Closed,
            };
            match output {
                Output::Timeout(at) => return PeerOutput::Timeout(at),
                Output::Transmit(transmit) => return PeerOutput::Transmit(transmit),
                Output::Event(event) => match event {
                    Event::Connected => return PeerOutput::Connected,
                    Event::IceConnectionStateChange(state) => return PeerOutput::Ice(state),
                    Event::MediaAdded(added) if added.kind == MediaKind::Audio => {
                        self.audio = Some(added.mid);
                    }
                    Event::MediaAdded(added) if added.kind == MediaKind::Video => {
                        self.video = Some(added.mid);
                    }
                    Event::MediaData(data) if Some(data.mid) == self.video => {
                        return PeerOutput::Video {
                            frame: data.data.to_vec(),
                            follows: data.contiguous,
                        }
                    }
                    Event::MediaData(data) => return PeerOutput::Audio(data.data.to_vec()),
                    Event::Closed => return PeerOutput::HungUp,
                    Event::KeyframeRequest(_) => return PeerOutput::KeyframeWanted,
                    _ => {}
                },
            }
        }
    }

    /// Says goodbye; `poll` has the packets that carry it.
    pub(crate) fn close(&mut self) {
        let _ = self.rtc.close();
    }
}
