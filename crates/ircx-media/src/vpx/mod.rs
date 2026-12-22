//! VP8 through the system's libvpx: a safe encoder and decoder over the
//! bindings `build.rs` generates.

use std::mem::MaybeUninit;
use std::os::raw::{c_int, c_long, c_uint, c_ulong};
use std::ptr;

use crate::video::Frame;

#[allow(
    non_upper_case_globals,
    non_camel_case_types,
    non_snake_case,
    dead_code,
    unnecessary_transmutes,
    clippy::all
)]
mod ffi {
    include!(concat!(env!("OUT_DIR"), "/vpx.rs"));
}

use ffi::{vpx_codec_err_t, vpx_img_fmt};

fn check(error: vpx_codec_err_t, what: &str) -> Result<(), String> {
    match error {
        vpx_codec_err_t::VPX_CODEC_OK => Ok(()),
        vpx_codec_err_t::VPX_CODEC_ABI_MISMATCH => Err(format!(
            "{what}: this libvpx is not the one ircx was built against"
        )),
        error => Err(format!("{what}: libvpx said {error:?}")),
    }
}

/// One VP8 stream being made, at one size.
pub(crate) struct Encoder {
    // Boxed: libvpx is given the context's address and keeps it.
    ctx: Box<ffi::vpx_codec_ctx_t>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

// The context is only ever touched through `&mut self`.
unsafe impl Send for Encoder {}

/// A frame of the stream, and whether the other side can start from it.
pub(crate) struct Compressed {
    pub(crate) data: Vec<u8>,
    // Only the tests ask: libvpx makes keyframes when it is told to.
    #[allow(dead_code)]
    pub(crate) key: bool,
}

impl Encoder {
    /// Tuned for a call: constant bitrate, no frames held back, a keyframe at
    /// least every `keyframe_every` frames, and as fast as libvpx goes.
    pub(crate) fn new(
        width: u32,
        height: u32,
        kbps: u32,
        keyframe_every: u32,
    ) -> Result<Encoder, String> {
        // SAFETY: the config is filled in by libvpx before use, and the
        // context is initialised by vpx_codec_enc_init_ver before it is kept.
        unsafe {
            let iface = ffi::vpx_codec_vp8_cx();
            let mut cfg = MaybeUninit::<ffi::vpx_codec_enc_cfg_t>::zeroed().assume_init();
            check(
                ffi::vpx_codec_enc_config_default(iface, &mut cfg, 0),
                "the VP8 encoder's defaults",
            )?;
            cfg.g_w = width;
            cfg.g_h = height;
            cfg.g_timebase = ffi::vpx_rational {
                num: 1,
                den: 90_000,
            };
            cfg.g_threads = 2;
            cfg.g_lag_in_frames = 0;
            cfg.g_error_resilient = ffi::VPX_ERROR_RESILIENT_DEFAULT;
            cfg.rc_end_usage = ffi::vpx_rc_mode::VPX_CBR;
            cfg.rc_target_bitrate = kbps;
            cfg.rc_min_quantizer = 4;
            cfg.rc_max_quantizer = 56;
            cfg.rc_dropframe_thresh = 25;
            cfg.kf_mode = ffi::vpx_kf_mode::VPX_KF_AUTO;
            cfg.kf_max_dist = keyframe_every;
            let mut ctx = Box::new(MaybeUninit::<ffi::vpx_codec_ctx_t>::zeroed().assume_init());
            check(
                ffi::vpx_codec_enc_init_ver(
                    &mut *ctx,
                    iface,
                    &cfg,
                    0,
                    ffi::VPX_ENCODER_ABI_VERSION as c_int,
                ),
                "the VP8 encoder",
            )?;
            let mut encoder = Encoder { ctx, width, height };
            // The fastest of the realtime speeds; a call cannot wait.
            ffi::vpx_codec_control_(
                &mut *encoder.ctx,
                ffi::vp8e_enc_control_id_VP8E_SET_CPUUSED as c_int,
                10 as c_int,
            );
            Ok(encoder)
        }
    }

    /// One frame of this encoder's size; `time` in 90 kHz ticks.
    pub(crate) fn encode(
        &mut self,
        frame: &Frame,
        time: i64,
        duration: u64,
        key: bool,
    ) -> Result<Vec<Compressed>, String> {
        if frame.width != self.width || frame.height != self.height {
            return Err("a frame of another size".into());
        }
        // SAFETY: the image only borrows `frame.data`, which outlives it and
        // is the I420 layout its size says; libvpx reads it in vpx_codec_encode
        // and keeps nothing of it after.
        unsafe {
            let mut image = MaybeUninit::<ffi::vpx_image_t>::zeroed().assume_init();
            let wrapped = ffi::vpx_img_wrap(
                &mut image,
                vpx_img_fmt::VPX_IMG_FMT_I420,
                frame.width,
                frame.height,
                1,
                frame.data.as_ptr() as *mut u8,
            );
            if wrapped.is_null() {
                return Err("the frame could not be handed to libvpx".into());
            }
            let flags = if key {
                ffi::VPX_EFLAG_FORCE_KF as c_long
            } else {
                0
            };
            check(
                ffi::vpx_codec_encode(
                    &mut *self.ctx,
                    &image,
                    time,
                    duration as c_ulong,
                    flags as _,
                    ffi::VPX_DL_REALTIME as c_ulong,
                ),
                "encoding a frame",
            )?;
            let mut out = Vec::new();
            let mut iter = ptr::null();
            loop {
                let packet = ffi::vpx_codec_get_cx_data(&mut *self.ctx, &mut iter);
                if packet.is_null() {
                    break;
                }
                if (*packet).kind == ffi::vpx_codec_cx_pkt_kind::VPX_CODEC_CX_FRAME_PKT {
                    let frame = (*packet).data.frame;
                    out.push(Compressed {
                        data: std::slice::from_raw_parts(frame.buf as *const u8, frame.sz).to_vec(),
                        key: frame.flags & ffi::VPX_FRAME_IS_KEY != 0,
                    });
                }
            }
            Ok(out)
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: initialised in `new`, destroyed once.
        unsafe {
            ffi::vpx_codec_destroy(&mut *self.ctx);
        }
    }
}

/// The other side's VP8 stream, whatever size it comes at.
pub(crate) struct Decoder {
    ctx: Box<ffi::vpx_codec_ctx_t>,
}

unsafe impl Send for Decoder {}

impl Decoder {
    pub(crate) fn new() -> Result<Decoder, String> {
        // SAFETY: as for the encoder.
        unsafe {
            let cfg = ffi::vpx_codec_dec_cfg_t {
                threads: 1,
                w: 0,
                h: 0,
            };
            let mut ctx = Box::new(MaybeUninit::<ffi::vpx_codec_ctx_t>::zeroed().assume_init());
            check(
                ffi::vpx_codec_dec_init_ver(
                    &mut *ctx,
                    ffi::vpx_codec_vp8_dx(),
                    &cfg,
                    0,
                    ffi::VPX_DECODER_ABI_VERSION as c_int,
                ),
                "the VP8 decoder",
            )?;
            Ok(Decoder { ctx })
        }
    }

    /// The pictures one compressed frame makes, as tightly packed I420.
    pub(crate) fn decode(&mut self, data: &[u8]) -> Result<Vec<Frame>, String> {
        // SAFETY: libvpx reads `data` during the call; each image it returns
        // is valid until the next decode and is copied out before then.
        unsafe {
            check(
                ffi::vpx_codec_decode(
                    &mut *self.ctx,
                    data.as_ptr(),
                    data.len() as c_uint,
                    ptr::null_mut(),
                    0,
                ),
                "decoding a frame",
            )?;
            let mut frames = Vec::new();
            let mut iter = ptr::null();
            loop {
                let image = ffi::vpx_codec_get_frame(&mut *self.ctx, &mut iter);
                if image.is_null() {
                    break;
                }
                let image = &*image;
                if image.fmt != vpx_img_fmt::VPX_IMG_FMT_I420 {
                    continue;
                }
                let (width, height) = (image.d_w, image.d_h);
                let mut data = Vec::with_capacity(Frame::size(width, height));
                for plane in 0..3 {
                    let (w, h) = if plane == 0 {
                        (width as usize, height as usize)
                    } else {
                        (width.div_ceil(2) as usize, height.div_ceil(2) as usize)
                    };
                    let stride = image.stride[plane] as usize;
                    for row in 0..h {
                        let start = image.planes[plane].add(row * stride);
                        data.extend_from_slice(std::slice::from_raw_parts(start, w));
                    }
                }
                frames.push(Frame {
                    width,
                    height,
                    data,
                });
            }
            Ok(frames)
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: initialised in `new`, destroyed once.
        unsafe {
            ffi::vpx_codec_destroy(&mut *self.ctx);
        }
    }
}
