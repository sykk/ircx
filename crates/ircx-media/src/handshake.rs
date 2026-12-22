//! An SDP, packed small enough to travel in one IRC tag.
//!
//! An audio offer with two addresses is about 1.5 KB as text and under 700
//! characters packed. Deflate does most of it: an SDP repeats itself.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec_with_limit;
use str0m::change::{SdpAnswer, SdpOffer};

use crate::MediaError;

/// The most a handshake may unpack to. A real one is a few kilobytes, so this
/// only stops a small line from inflating into a large allocation.
const UNPACKED_LIMIT: usize = 16 * 1024;

pub(crate) fn pack(sdp: &str) -> String {
    STANDARD.encode(compress_to_vec(sdp.as_bytes(), 9))
}

fn unpack(handshake: &str) -> Result<String, MediaError> {
    let packed = STANDARD
        .decode(handshake)
        .map_err(|_| MediaError::Handshake)?;
    let sdp =
        decompress_to_vec_with_limit(&packed, UNPACKED_LIMIT).map_err(|_| MediaError::Handshake)?;
    String::from_utf8(sdp).map_err(|_| MediaError::Handshake)
}

/// Whether an offer has pictures in it. `false` for what is no offer, which
/// answering it will say.
pub fn offers_video(handshake: &str) -> bool {
    unpack(handshake).is_ok_and(|sdp| sdp.lines().any(|line| line.starts_with("m=video ")))
}

pub(crate) fn offer(handshake: &str) -> Result<SdpOffer, MediaError> {
    SdpOffer::from_sdp_string(&unpack(handshake)?).map_err(|_| MediaError::Handshake)
}

pub(crate) fn answer(handshake: &str) -> Result<SdpAnswer, MediaError> {
    SdpAnswer::from_sdp_string(&unpack(handshake)?).map_err(|_| MediaError::Handshake)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_and_unpacks() {
        let sdp = "v=0\r\no=- 1 2 IN IP4 0.0.0.0\r\n".repeat(20);
        assert_eq!(unpack(&pack(&sdp)).unwrap(), sdp);
    }

    #[test]
    fn says_whether_there_are_pictures() {
        assert!(offers_video(&pack("v=0\r\nm=audio 9 X\r\nm=video 9 X\r\n")));
        assert!(!offers_video(&pack("v=0\r\nm=audio 9 X\r\n")));
        assert!(!offers_video("not base64!"));
    }

    #[test]
    fn refuses_what_is_not_a_handshake() {
        assert!(unpack("not base64!").is_err());
        assert!(unpack(&STANDARD.encode(b"not deflate")).is_err());
        // Small packed, huge unpacked.
        let bomb = pack(&"a".repeat(UNPACKED_LIMIT * 4));
        assert!(unpack(&bomb).is_err());
    }
}
