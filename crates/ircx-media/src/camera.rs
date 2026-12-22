//! The camera, through nokhwa: V4L2 on Linux, AVFoundation on macOS, Media
//! Foundation on Windows. Like the sound devices it runs on a thread of its
//! own, and the call reaches it only through a channel of frames already the
//! call's size.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;

use nokhwa::pixel_format::RgbFormat;
use nokhwa::utils::{
    ApiBackend, CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType,
    Resolution,
};
use tracing::warn;

use crate::devices::Device;
use crate::video::{self, Frame, FPS};
use crate::MediaError;

/// Every camera the system reports.
pub fn list() -> Vec<Device> {
    let backend = nokhwa::native_api_backend().unwrap_or(ApiBackend::Auto);
    nokhwa::query(backend)
        .unwrap_or_default()
        .into_iter()
        .map(|info| Device {
            id: id_of(info.index()),
            name: info.human_name(),
        })
        .collect()
}

fn id_of(index: &CameraIndex) -> String {
    match index {
        CameraIndex::Index(number) => number.to_string(),
        CameraIndex::String(name) => name.clone(),
    }
}

fn index_of(id: &str) -> CameraIndex {
    id.parse()
        .map(CameraIndex::Index)
        .unwrap_or_else(|_| CameraIndex::String(id.to_string()))
}

/// An open camera. Dropping it closes it.
pub struct Camera {
    stop: Arc<AtomicBool>,
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Opens a camera by id, or the first for `None`, and gives back its frames
/// at the call's size. Frames the call has not taken yet are dropped.
pub fn open(id: Option<String>) -> Result<(mpsc::Receiver<Frame>, Camera), MediaError> {
    let cameras = list();
    if cameras.is_empty() {
        return Err(MediaError::Device(
            "No camera was found, so the call goes on without your picture".into(),
        ));
    }
    // A camera chosen once and since unplugged leaves the call with the first,
    // as a missing microphone leaves it with the system's.
    let id = id.filter(|id| cameras.iter().any(|camera| camera.id == *id));
    let (frames, taken) = mpsc::sync_channel(2);
    let (opened, result) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    thread::Builder::new()
        .name("ircx-camera".into())
        .spawn(move || capture(id, frames, opened, stopped))
        .map_err(|_| MediaError::Device("The camera could not be started".into()))?;
    match result.recv() {
        Ok(Ok(())) => Ok((taken, Camera { stop })),
        Ok(Err(error)) => Err(error),
        Err(_) => Err(MediaError::Device("The camera could not be opened".into())),
    }
}

fn capture(
    id: Option<String>,
    frames: mpsc::SyncSender<Frame>,
    opened: mpsc::Sender<Result<(), MediaError>>,
    stop: Arc<AtomicBool>,
) {
    let index = id.as_deref().map(index_of).unwrap_or(CameraIndex::Index(0));
    // Uncompressed first, which needs no decoding; the camera picks what it
    // has closest.
    let wanted = CameraFormat::new(Resolution::new(640, 480), FrameFormat::YUYV, FPS);
    let format = RequestedFormat::new::<RgbFormat>(RequestedFormatType::Closest(wanted));
    let camera = nokhwa::Camera::new(index, format).and_then(|mut camera| {
        camera.open_stream()?;
        Ok(camera)
    });
    let mut camera = match camera {
        Ok(camera) => {
            let _ = opened.send(Ok(()));
            camera
        }
        Err(error) => {
            warn!(%error, "the camera did not open");
            let _ = opened.send(Err(MediaError::Device(
                "Your camera did not open, so the call goes on without your picture. \
                 Another app may be using it"
                    .into(),
            )));
            return;
        }
    };
    while !stop.load(Ordering::Relaxed) {
        let buffer = match camera.frame() {
            Ok(buffer) => buffer,
            Err(error) => {
                warn!(%error, "the camera stopped");
                break;
            }
        };
        let Resolution { width_x, height_y } = buffer.resolution();
        let frame = match buffer.source_frame_format() {
            FrameFormat::YUYV => video::from_yuyv(width_x, height_y, buffer.buffer()),
            FrameFormat::NV12 => video::from_nv12(width_x, height_y, buffer.buffer()),
            FrameFormat::RAWRGB => video::from_rgb(width_x, height_y, buffer.buffer()),
            FrameFormat::MJPEG => from_jpeg(buffer.buffer()),
            FrameFormat::GRAY | FrameFormat::RAWBGR => None,
        };
        let Some(frame) = frame else {
            continue;
        };
        if let Err(mpsc::TrySendError::Disconnected(_)) = frames.try_send(video::fit(&frame)) {
            break;
        }
    }
    let _ = camera.stop_stream();
}

fn from_jpeg(data: &[u8]) -> Option<Frame> {
    use zune_jpeg::zune_core::bytestream::ZCursor;
    let mut decoder = zune_jpeg::JpegDecoder::new(ZCursor::new(data));
    let rgb = decoder.decode().ok()?;
    let (width, height) = decoder.dimensions()?;
    video::from_rgb(width as u32, height as u32, &rgb)
}
