//! What a call carries once IRC has introduced the two ends: a WebRTC
//! connection between them, Opus voice through echo cancellation, and the
//! sound devices. Nothing here knows about IRC. `ircx-core` hands over the
//! other side's handshake and is told this side's, and whether it connected.

#[cfg(feature = "video")]
pub mod camera;
pub mod devices;
mod engine;
mod handshake;
mod peer;
pub mod player;
mod resample;
#[cfg(feature = "livekit")]
pub mod server;
mod speech;
mod stun;
mod tones;
mod turn;
pub mod video;
mod voice;
#[cfg(feature = "video")]
mod vpx;

pub use handshake::offers_video;
pub use tones::Tone;

pub use engine::{
    start, Addresses, AudioEnds, AudioPorts, CallMedia, CallSetup, MediaEvent, TurnSetup, VideoLink,
};

/// Samples a second everywhere inside a call: what Opus and echo cancellation
/// both run at. Devices that run at another rate are resampled at the edge.
pub const RATE: u32 = 48_000;

/// Ten milliseconds of mono audio: the step echo cancellation works in.
pub const FRAME: usize = (RATE / 100) as usize;

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("The other side's call details could not be read")]
    Handshake,
    #[error("This computer has no network address to take a call on")]
    NoAddress,
    #[error("The call could not be set up: {0}")]
    Setup(String),
    #[error("{0}")]
    Device(String),
    /// The TURN server would not relay, where the call needed it to.
    #[error("{0}")]
    Relay(String),
}
