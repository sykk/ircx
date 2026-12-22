//! One WebRTC connection, sans-IO: str0m with the call's choices made.
//!
//! The side that answers the ring makes the offer, because its handshake is
//! the first to travel; the caller answers it. Only Opus is offered.

use std::net::SocketAddr;
use std::time::Instant;

use str0m::change::SdpPendingOffer;
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime, Mid};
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
    Closed,
}

pub(crate) struct Peer {
    rtc: Rtc,
    pending: Option<SdpPendingOffer>,
    audio: Option<Mid>,
    /// Samples sent so far: the audio's own clock.
    sent: u64,
}

impl Peer {
    fn rtc(now: Instant, addresses: &[SocketAddr]) -> Rtc {
        let mut rtc = Rtc::builder()
            .clear_codecs()
            .enable_opus(true, false)
            .build(now);
        for address in addresses {
            if let Ok(candidate) = Candidate::host(*address, "udp") {
                rtc.add_local_candidate(candidate);
            }
        }
        rtc
    }

    /// The answering side's half: an offer, with this end's addresses in it.
    pub(crate) fn offer(
        now: Instant,
        addresses: &[SocketAddr],
    ) -> Result<(Self, String), MediaError> {
        let mut rtc = Self::rtc(now, addresses);
        let mut change = rtc.sdp_api();
        let audio = change.add_media(MediaKind::Audio, Direction::SendRecv, None, None, None);
        let (offer, pending) = change
            .apply()
            .ok_or_else(|| MediaError::Setup("nothing to offer".into()))?;
        let peer = Self {
            rtc,
            pending: Some(pending),
            audio: Some(audio),
            sent: 0,
        };
        Ok((peer, handshake::pack(&offer.to_sdp_string())))
    }

    /// The calling side's half: the answer to an offer.
    pub(crate) fn answer(
        now: Instant,
        addresses: &[SocketAddr],
        offer: &str,
    ) -> Result<(Self, String), MediaError> {
        let offer = handshake::offer(offer)?;
        let mut rtc = Self::rtc(now, addresses);
        let answer = rtc
            .sdp_api()
            .accept_offer(offer)
            .map_err(|error| MediaError::Setup(error.to_string()))?;
        let peer = Self {
            rtc,
            pending: None,
            audio: None,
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
    ) {
        let Ok(contents) = data.try_into() else {
            return;
        };
        let receive = Receive {
            proto: Protocol::Udp,
            source,
            destination,
            contents,
        };
        let input = Input::Receive(now, receive);
        if self.rtc.accepts(&input) {
            let _ = self.rtc.handle_input(input);
        }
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
                    Event::MediaData(data) => return PeerOutput::Audio(data.data.to_vec()),
                    _ => {}
                },
            }
        }
    }

    pub(crate) fn close(&mut self) {
        self.rtc.disconnect();
    }
}
