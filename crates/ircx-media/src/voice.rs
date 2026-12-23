//! A call's voice: the microphone through echo cancellation into one Opus
//! stream for every peer, and each peer's Opus back out to the speaker.

use std::time::Instant;

use opus_pure::{Application, OpusDecoder, OpusEncoder, MAX_PACKET_BYTES};
use sonora::config::{EchoCanceller, GainController2, HighPassFilter, NoiseSuppression};
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::speech::Speech;
use crate::{MediaError, FRAME, RATE};

/// Twenty milliseconds: what one Opus packet holds.
pub(crate) const PACKET: usize = FRAME * 2;

/// The longest packet Opus may send, 120 ms.
const LONGEST: usize = FRAME * 12;

pub(crate) struct Voice {
    processing: AudioProcessing,
    encoder: OpusEncoder,
    /// Cleaned microphone audio waiting for a whole packet.
    captured: Vec<f32>,
    pub(crate) muted: bool,
    /// Whether this side is talking; never, while muted.
    pub(crate) own_speech: Speech,
}

impl Voice {
    pub(crate) fn new() -> Result<Self, MediaError> {
        let stream = StreamConfig::new(RATE, 1);
        let processing = AudioProcessing::builder()
            .config(Config {
                high_pass_filter: Some(HighPassFilter::default()),
                echo_canceller: Some(EchoCanceller::default()),
                noise_suppression: Some(NoiseSuppression::default()),
                gain_controller2: Some(GainController2::default()),
                ..Default::default()
            })
            .capture_config(stream)
            .render_config(stream)
            .build();
        let rate = RATE as i32;
        let mut encoder = OpusEncoder::new(rate, 1, Application::Voip).map_err(setup)?;
        encoder.bitrate_bps = 32_000;
        encoder.use_inband_fec = true;
        encoder.packet_loss_perc = 5;
        Ok(Self {
            processing,
            encoder,
            captured: Vec::with_capacity(PACKET),
            muted: false,
            own_speech: Speech::default(),
        })
    }

    /// Ten milliseconds from the microphone. Every second one completes a
    /// packet to send.
    pub(crate) fn capture(&mut self, frame: &[f32]) -> Option<Vec<u8>> {
        let clean = self.clean(frame);
        self.pack(&clean)
    }

    /// Ten milliseconds from the microphone with the echo taken out, silent
    /// while muted.
    pub(crate) fn clean(&mut self, frame: &[f32]) -> [f32; FRAME] {
        let mut clean = [0.0; FRAME];
        if self
            .processing
            .process_capture_f32(&[frame], &mut [&mut clean[..]])
            .is_err()
        {
            clean.copy_from_slice(&frame[..FRAME]);
        }
        // Muted still sends: silence costs Opus next to nothing, and the other
        // side's clock keeps running.
        if self.muted {
            clean.fill(0.0);
        }
        self.own_speech.hear(Instant::now(), &clean);
        clean
    }

    /// Ten milliseconds for a microphone that gives nothing. There is no sound
    /// in it to clean, which is most of what a frame costs.
    pub(crate) fn silence(&mut self) -> Option<Vec<u8>> {
        self.pack(&[0.0; FRAME])
    }

    fn pack(&mut self, frame: &[f32]) -> Option<Vec<u8>> {
        self.captured.extend_from_slice(frame);
        if self.captured.len() < PACKET {
            return None;
        }
        let mut packet = vec![0; MAX_PACKET_BYTES];
        let written = self
            .encoder
            .encode(&self.captured[..PACKET], PACKET, &mut packet);
        self.captured.drain(..PACKET);
        let written = written.ok()?;
        packet.truncate(written);
        Some(packet)
    }

    /// Ten milliseconds of what the speaker plays, so the echo canceller can
    /// take it back out of the microphone.
    pub(crate) fn render(&mut self, frame: &[f32; FRAME]) {
        let mut heard = [0.0; FRAME];
        let _ = self
            .processing
            .process_render_f32(&[&frame[..]], &mut [&mut heard[..]]);
    }
}

/// One peer's sound: its Opus stream, and whether it is talking.
pub(crate) struct Decoder {
    decoder: OpusDecoder,
    pub(crate) speech: Speech,
}

impl Decoder {
    pub(crate) fn new() -> Result<Self, MediaError> {
        Ok(Self {
            decoder: OpusDecoder::new(RATE as i32, 1).map_err(setup)?,
            speech: Speech::default(),
        })
    }

    pub(crate) fn decode(&mut self, packet: &[u8]) -> Vec<f32> {
        let mut decoded = vec![0.0; LONGEST];
        let Ok(samples) = self.decoder.decode(packet, LONGEST, &mut decoded) else {
            return Vec::new();
        };
        decoded.truncate(samples);
        self.speech.hear(Instant::now(), &decoded);
        decoded
    }
}

fn setup(error: opus_pure::Error) -> MediaError {
    MediaError::Setup(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packet_every_twenty_milliseconds_and_back() {
        let mut voice = Voice::new().unwrap();
        let mut packets = Vec::new();
        for n in 0..50 {
            let frame: Vec<f32> = (0..FRAME)
                .map(|i| ((n * FRAME + i) as f32 * 0.05).sin() * 0.3)
                .collect();
            packets.extend(voice.capture(&frame));
        }
        assert_eq!(packets.len(), 25);
        let mut other = Decoder::new().unwrap();
        let played: usize = packets.iter().map(|p| other.decode(p).len()).sum();
        assert_eq!(played, 25 * PACKET);
    }

    #[test]
    fn muted_is_silence() {
        let mut voice = Voice::new().unwrap();
        voice.muted = true;
        let loud = vec![0.5; FRAME];
        let packets: Vec<Vec<u8>> = (0..20).filter_map(|_| voice.capture(&loud)).collect();
        let mut other = Decoder::new().unwrap();
        let peak = packets
            .iter()
            .flat_map(|p| other.decode(p))
            .fold(0.0f32, |peak, s| peak.max(s.abs()));
        assert!(peak < 0.01, "{peak}");
    }
}
