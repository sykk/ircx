//! A call's pictures: I420 frames, what turns a camera's output into one,
//! and the threads that encode and decode them so libvpx never holds up the
//! call's sound.

/// What a call sends: 640×360 at 24 frames a second, about 600 kbit/s.
pub const WIDTH: u32 = 640;
pub const HEIGHT: u32 = 360;
pub const FPS: u32 = 24;
#[cfg(feature = "video")]
const KBPS: u32 = 600;

/// A decoded picture, and whose it is.
#[derive(Debug)]
pub struct Shown {
    pub peer: String,
    pub frame: Frame,
}

/// One picture, planar I420 and tightly packed: the Y plane, then U, then V,
/// each chroma plane half the size each way, rounded up.
#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Frame({}×{})", self.width, self.height)
    }
}

impl Frame {
    /// The bytes a frame of this size takes.
    pub fn size(width: u32, height: u32) -> usize {
        let luma = (width * height) as usize;
        let chroma = (width.div_ceil(2) * height.div_ceil(2)) as usize;
        luma + 2 * chroma
    }

    fn planes(&self) -> (&[u8], &[u8], &[u8]) {
        let luma = (self.width * self.height) as usize;
        let chroma = (self.width.div_ceil(2) * self.height.div_ceil(2)) as usize;
        let (y, rest) = self.data.split_at(luma);
        let (u, v) = rest.split_at(chroma);
        (y, u, &v[..chroma])
    }

    /// The average brightness, 0 to 255: enough for a test to tell a
    /// picture from a blank one.
    pub fn brightness(&self) -> u8 {
        let (y, _, _) = self.planes();
        (y.iter().map(|&value| u64::from(value)).sum::<u64>() / y.len().max(1) as u64) as u8
    }
}

/// Moving bars, for a call without a camera and for tests.
pub fn test_pattern(width: u32, height: u32, step: u32) -> Frame {
    let mut data = Vec::with_capacity(Frame::size(width, height));
    for row in 0..height {
        for column in 0..width {
            let bar = ((column + step * 4) / (width / 8).max(1)) % 8;
            data.push(40 + (bar * 25) as u8 + (row * 20 / height.max(1)) as u8);
        }
    }
    let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
    for plane in 0..2u32 {
        for _ in 0..ch {
            for column in 0..cw {
                data.push((96 + plane * 64 + column * 32 / cw.max(1)) as u8);
            }
        }
    }
    Frame {
        width,
        height,
        data,
    }
}

/// Packed YUYV (4:2:2), as most webcams give it uncompressed.
pub fn from_yuyv(width: u32, height: u32, data: &[u8]) -> Option<Frame> {
    let (w, h) = (width as usize, height as usize);
    if w % 2 != 0 || data.len() < w * h * 2 {
        return None;
    }
    let mut out = Vec::with_capacity(Frame::size(width, height));
    for row in 0..h {
        for pair in 0..w / 2 {
            let at = (row * w + pair * 2) * 2;
            out.push(data[at]);
            out.push(data[at + 2]);
        }
    }
    // Chroma from every other row, which is what 4:2:0 keeps.
    for offset in [1, 3] {
        for row in (0..h).step_by(2) {
            for pair in 0..w / 2 {
                out.push(data[(row * w + pair * 2) * 2 + offset]);
            }
        }
    }
    Some(Frame {
        width,
        height,
        data: out,
    })
}

/// NV12: the Y plane, then U and V interleaved.
pub fn from_nv12(width: u32, height: u32, data: &[u8]) -> Option<Frame> {
    let luma = (width * height) as usize;
    let chroma = (width.div_ceil(2) * height.div_ceil(2)) as usize;
    if data.len() < luma + chroma * 2 {
        return None;
    }
    let mut out = Vec::with_capacity(Frame::size(width, height));
    out.extend_from_slice(&data[..luma]);
    let interleaved = &data[luma..luma + chroma * 2];
    out.extend(interleaved.iter().step_by(2));
    out.extend(interleaved.iter().skip(1).step_by(2));
    Some(Frame {
        width,
        height,
        data: out,
    })
}

/// Packed RGB, as a decoded JPEG comes. BT.601, studio range.
pub fn from_rgb(width: u32, height: u32, data: &[u8]) -> Option<Frame> {
    let (w, h) = (width as usize, height as usize);
    if data.len() < w * h * 3 {
        return None;
    }
    let pixel = |x: usize, y: usize| {
        let at = (y * w + x) * 3;
        (
            i32::from(data[at]),
            i32::from(data[at + 1]),
            i32::from(data[at + 2]),
        )
    };
    let mut out = Vec::with_capacity(Frame::size(width, height));
    for y in 0..h {
        for x in 0..w {
            let (r, g, b) = pixel(x, y);
            out.push((((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8);
        }
    }
    let mut v_plane = Vec::new();
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            let (r, g, b) = pixel(x, y);
            out.push((((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128).clamp(0, 255) as u8);
            v_plane.push((((112 * r - 94 * g - 18 * b + 128) >> 8) + 128).clamp(0, 255) as u8);
        }
    }
    out.extend(v_plane);
    Some(Frame {
        width,
        height,
        data: out,
    })
}

/// Whether a VP8 frame can be shown without the ones before it: the lowest
/// bit of its first byte is clear (RFC 6386, 9.1).
pub(crate) fn is_keyframe(vp8: &[u8]) -> bool {
    vp8.first().is_some_and(|first| first & 1 == 0)
}

/// The middle of `frame` at 16:9, scaled to the call's size. Nearest
/// neighbour: a call's picture is small and the camera's is rarely far off.
pub fn fit(frame: &Frame) -> Frame {
    if frame.width == WIDTH && frame.height == HEIGHT {
        return frame.clone();
    }
    // The largest 16:9 window in the middle.
    let (crop_w, crop_h) = if frame.width * 9 > frame.height * 16 {
        (frame.height * 16 / 9, frame.height)
    } else {
        (frame.width, frame.width * 9 / 16)
    };
    let (left, top) = ((frame.width - crop_w) / 2, (frame.height - crop_h) / 2);
    let (y, u, v) = frame.planes();
    let mut data = Vec::with_capacity(Frame::size(WIDTH, HEIGHT));
    let sample =
        |plane: &[u8], stride: u32, out_w: u32, out_h: u32, scale: u32, data: &mut Vec<u8>| {
            for row in 0..out_h {
                let source_row =
                    (top / scale + row * crop_h / HEIGHT).min(frame.height.div_ceil(scale) - 1);
                for column in 0..out_w {
                    let source_column = (left / scale + column * crop_w / WIDTH).min(stride - 1);
                    data.push(plane[(source_row * stride + source_column) as usize]);
                }
            }
        };
    sample(y, frame.width, WIDTH, HEIGHT, 1, &mut data);
    let chroma_stride = frame.width.div_ceil(2);
    sample(u, chroma_stride, WIDTH / 2, HEIGHT / 2, 2, &mut data);
    sample(v, chroma_stride, WIDTH / 2, HEIGHT / 2, 2, &mut data);
    Frame {
        width: WIDTH,
        height: HEIGHT,
        data,
    }
}

pub(crate) use threads::{Decoding, Encoded, Encoding};

/// Without the `video` feature: the same shape, and nothing sent or shown.
#[cfg(not(feature = "video"))]
mod threads {
    use std::sync::mpsc as sync;

    use tokio::sync::mpsc;

    use super::{Frame, Shown};

    pub(crate) struct Encoded {
        pub(crate) data: Vec<u8>,
        pub(crate) time: u64,
    }

    pub(crate) struct Encoding {
        pub(crate) packets: mpsc::UnboundedReceiver<Encoded>,
    }

    impl Encoding {
        /// A stream that has already ended.
        pub(crate) fn start(_camera: sync::Receiver<Frame>) -> Encoding {
            Encoding {
                packets: mpsc::unbounded_channel().1,
            }
        }

        pub(crate) fn want_keyframe(&self) {}

        pub(crate) fn set_peers(&self, _peers: usize) {}
    }

    pub(crate) struct Decoding;

    impl Decoding {
        pub(crate) fn start(_peer: String, _screen: mpsc::Sender<Shown>) -> Decoding {
            Decoding
        }

        pub(crate) fn decode(&self, _data: Vec<u8>) {}

        pub(crate) fn wants_keyframe(&self) -> bool {
            false
        }
    }
}

#[cfg(feature = "video")]
mod threads {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{mpsc as sync, Arc};
    use std::thread;
    use std::time::Instant;

    use tokio::sync::mpsc;
    use tracing::warn;

    use super::{Frame, Shown, FPS, KBPS};
    use crate::vpx::{Decoder, Encoder};

    /// One compressed frame, and when it was taken in 90 kHz ticks.
    pub(crate) struct Encoded {
        pub(crate) data: Vec<u8>,
        pub(crate) time: u64,
    }

    /// The camera's frames being encoded on a thread of their own. Only the
    /// newest frame waiting is encoded, so a slow machine sends fewer frames
    /// rather than later ones.
    pub(crate) struct Encoding {
        pub(crate) packets: mpsc::UnboundedReceiver<Encoded>,
        keyframe: Arc<AtomicBool>,
        kbps: Arc<AtomicU32>,
    }

    /// What one picture stream may take: the upload is shared between
    /// everyone it goes to, down to a floor a picture still holds up at.
    const UPLOAD_KBPS: u32 = 1500;
    const LEAST_KBPS: u32 = 300;

    impl Encoding {
        pub(crate) fn start(camera: sync::Receiver<Frame>) -> Encoding {
            let (out, packets) = mpsc::unbounded_channel();
            let keyframe = Arc::new(AtomicBool::new(true));
            let kbps = Arc::new(AtomicU32::new(KBPS));
            let (wanted, rate) = (keyframe.clone(), kbps.clone());
            let _ = thread::Builder::new()
                .name("ircx-video-out".into())
                .spawn(move || encode(camera, out, wanted, rate));
            Encoding {
                packets,
                keyframe,
                kbps,
            }
        }

        /// How many the pictures go to, which sets how much each may take.
        pub(crate) fn set_peers(&self, peers: usize) {
            let each = UPLOAD_KBPS / peers.max(1) as u32;
            self.kbps
                .store(each.clamp(LEAST_KBPS, KBPS), Ordering::Relaxed);
        }

        /// The other side lost its place; the next frame starts afresh.
        pub(crate) fn want_keyframe(&self) {
            self.keyframe.store(true, Ordering::Relaxed);
        }
    }

    fn encode(
        camera: sync::Receiver<Frame>,
        out: mpsc::UnboundedSender<Encoded>,
        keyframe: Arc<AtomicBool>,
        kbps: Arc<AtomicU32>,
    ) {
        let started = Instant::now();
        let mut encoder: Option<(Encoder, u32)> = None;
        while let Ok(mut frame) = camera.recv() {
            while let Ok(newer) = camera.try_recv() {
                frame = newer;
            }
            let rate = kbps.load(Ordering::Relaxed);
            let fits = encoder.as_ref().is_some_and(|(e, at)| {
                e.width == frame.width && e.height == frame.height && *at == rate
            });
            if !fits {
                match Encoder::new(frame.width, frame.height, rate, FPS * 3) {
                    Ok(made) => encoder = Some((made, rate)),
                    Err(why) => {
                        warn!(%why, "video cannot be sent");
                        return;
                    }
                }
                keyframe.store(true, Ordering::Relaxed);
            }
            let Some((encoder, _)) = encoder.as_mut() else {
                return;
            };
            let time = (started.elapsed().as_micros() * 9 / 100) as u64;
            let key = keyframe.swap(false, Ordering::Relaxed);
            match encoder.encode(&frame, time as i64, u64::from(90_000 / FPS), key) {
                Ok(packets) => {
                    for packet in packets {
                        if out
                            .send(Encoded {
                                data: packet.data,
                                time,
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                }
                Err(why) => warn!(%why, "a frame could not be encoded"),
            }
        }
    }

    /// The other side's frames being decoded on a thread of their own, onto
    /// `screen`. A frame that will not decode asks for a keyframe.
    pub(crate) struct Decoding {
        input: sync::Sender<Vec<u8>>,
        wants_keyframe: Arc<AtomicBool>,
    }

    impl Decoding {
        pub(crate) fn start(peer: String, screen: mpsc::Sender<Shown>) -> Decoding {
            let (input, compressed) = sync::channel::<Vec<u8>>();
            let wants_keyframe = Arc::new(AtomicBool::new(false));
            let wants = wants_keyframe.clone();
            let _ = thread::Builder::new()
                .name("ircx-video-in".into())
                .spawn(move || {
                    let mut decoder = match Decoder::new() {
                        Ok(decoder) => decoder,
                        Err(why) => {
                            warn!(%why, "video cannot be shown");
                            return;
                        }
                    };
                    while let Ok(data) = compressed.recv() {
                        match decoder.decode(&data) {
                            Ok(frames) => {
                                for frame in frames {
                                    // A window that is behind skips frames
                                    // rather than queueing them.
                                    let shown = Shown {
                                        peer: peer.clone(),
                                        frame,
                                    };
                                    if let Err(mpsc::error::TrySendError::Closed(_)) =
                                        screen.try_send(shown)
                                    {
                                        return;
                                    }
                                }
                            }
                            Err(_) => wants.store(true, Ordering::Relaxed),
                        }
                    }
                });
            Decoding {
                input,
                wants_keyframe,
            }
        }

        pub(crate) fn decode(&self, data: Vec<u8>) {
            let _ = self.input.send(data);
        }

        /// Whether a frame failed since this was last asked.
        pub(crate) fn wants_keyframe(&self) -> bool {
            self.wants_keyframe.swap(false, Ordering::Relaxed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_what_cameras_give() {
        // Two pixels of YUYV: Y0 U Y1 V, on two rows.
        let yuyv = [10, 100, 20, 200, 30, 110, 40, 210];
        let frame = from_yuyv(2, 2, &yuyv).unwrap();
        assert_eq!(frame.data, vec![10, 20, 30, 40, 100, 200]);

        let nv12 = [1, 2, 3, 4, 50, 60];
        assert_eq!(
            from_nv12(2, 2, &nv12).unwrap().data,
            vec![1, 2, 3, 4, 50, 60]
        );

        let white = [255u8; 2 * 2 * 3];
        let frame = from_rgb(2, 2, &white).unwrap();
        assert_eq!(
            &frame.data[..4],
            &[235, 235, 235, 235],
            "white is 235 in studio range"
        );
        assert_eq!(&frame.data[4..], &[128, 128], "and has no colour");

        assert_eq!(from_yuyv(2, 2, &yuyv[..4]), None, "too short");
    }

    #[test]
    fn fits_any_camera_to_the_call() {
        for (width, height) in [
            (640, 480),
            (1280, 720),
            (1920, 1080),
            (320, 240),
            (640, 360),
        ] {
            let frame = fit(&test_pattern(width, height, 0));
            assert_eq!((frame.width, frame.height), (WIDTH, HEIGHT));
            assert_eq!(frame.data.len(), Frame::size(WIDTH, HEIGHT));
        }
    }

    #[cfg(feature = "video")]
    #[test]
    fn vp8_round_trips_a_picture() {
        use crate::vpx::{Decoder, Encoder};
        let mut encoder = Encoder::new(WIDTH, HEIGHT, 600, 72).unwrap();
        let mut decoder = Decoder::new().unwrap();
        let mut decoded = Vec::new();
        for step in 0..10 {
            let frame = test_pattern(WIDTH, HEIGHT, step);
            let packets = encoder
                .encode(&frame, i64::from(step) * 3750, 3750, step == 0)
                .unwrap();
            if step == 0 {
                assert!(
                    packets.iter().any(|packet| packet.key),
                    "the first is a keyframe"
                );
            }
            for packet in packets {
                decoded.extend(decoder.decode(&packet.data).unwrap());
            }
        }
        assert_eq!(decoded.len(), 10);
        let last = decoded.last().unwrap();
        assert_eq!((last.width, last.height), (WIDTH, HEIGHT));
        let original = test_pattern(WIDTH, HEIGHT, 9).brightness();
        assert!(
            last.brightness().abs_diff(original) < 8,
            "{} against {original}",
            last.brightness()
        );
        assert!(decoder.decode(b"not vp8 at all").is_err());
    }

    /// What one frame costs to encode and decode at the call's size, for
    /// docs/measurements.md. Ignored: a measurement, not a test. Run with
    /// `--release --ignored --nocapture` on an otherwise quiet machine.
    #[cfg(feature = "video")]
    #[test]
    #[ignore]
    fn measure_vp8_per_frame() {
        use crate::vpx::{Decoder, Encoder};
        use std::time::{Duration, Instant};
        const FRAMES: u32 = 24 * 20;
        let frames: Vec<Frame> = (0..FRAMES)
            .map(|step| test_pattern(WIDTH, HEIGHT, step))
            .collect();
        let mut encoder = Encoder::new(WIDTH, HEIGHT, KBPS, FPS * 3).unwrap();
        let mut decoder = Decoder::new().unwrap();
        let (mut encoding, mut decoding, mut bytes) = (Duration::ZERO, Duration::ZERO, 0);
        for (step, frame) in frames.iter().enumerate() {
            let at = Instant::now();
            let packets = encoder
                .encode(frame, step as i64 * 3750, 3750, step == 0)
                .unwrap();
            encoding += at.elapsed();
            for packet in packets {
                bytes += packet.data.len();
                let at = Instant::now();
                decoder.decode(&packet.data).unwrap();
                decoding += at.elapsed();
            }
        }
        println!(
            "{FRAMES} frames at {WIDTH}x{HEIGHT}: encode {:.2} ms, decode {:.2} ms a frame, {:.0} kbit/s",
            encoding.as_secs_f64() * 1000.0 / f64::from(FRAMES),
            decoding.as_secs_f64() * 1000.0 / f64::from(FRAMES),
            bytes as f64 * 8.0 / (f64::from(FRAMES) / f64::from(FPS)) / 1000.0,
        );
    }
}
