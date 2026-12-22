//! With `video`, bindings to the system's libvpx, generated against the
//! headers installed: libvpx's structs change between versions, and its
//! ABI check refuses a build whose bindings came from another.

fn main() {
    #[cfg(feature = "video")]
    vpx::bind();
}

#[cfg(feature = "video")]
mod vpx {
    use std::env;
    use std::path::PathBuf;

    pub fn bind() {
        println!("cargo:rerun-if-changed=src/vpx/wrapper.h");
        let library = pkg_config::Config::new()
            .atleast_version("1.8")
            .probe("vpx")
            .unwrap_or_else(|error| {
                panic!(
                    "video calls need libvpx and its headers (libvpx-dev, libvpx-devel or \
                     brew's libvpx): {error}. Build ircx-media without its `video` feature \
                     to leave video out."
                )
            });
        let mut builder = bindgen::Builder::default()
            .header("src/vpx/wrapper.h")
            .allowlist_function(
                "vpx_codec_(enc_config_default|enc_init_ver|dec_init_ver|encode|decode|\
                 get_cx_data|get_frame|destroy|control_|error)",
            )
            .allowlist_function("vpx_codec_vp8_(cx|dx)")
            .allowlist_function("vpx_img_wrap")
            .allowlist_type(
                "vpx_codec_enc_cfg_t|vpx_codec_dec_cfg_t|vpx_codec_ctx_t|vpx_codec_cx_pkt_t|\
                 vpx_image_t|vp8e_enc_control_id",
            )
            .allowlist_var(
                "VPX_(ENCODER|DECODER)_ABI_VERSION|VPX_DL_REALTIME|VPX_EFLAG_FORCE_KF|\
                 VPX_FRAME_IS_KEY|VPX_ERROR_RESILIENT_DEFAULT",
            )
            .rustified_enum(
                "vpx_codec_err_t|vpx_codec_cx_pkt_kind|vpx_img_fmt|vpx_rc_mode|vpx_kf_mode",
            )
            .layout_tests(false)
            .generate_comments(false);
        for path in &library.include_paths {
            builder = builder.clang_arg(format!("-I{}", path.display()));
        }
        let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("vpx.rs");
        builder
            .generate()
            .expect("libvpx's headers could not be read")
            .write_to_file(out)
            .expect("the libvpx bindings could not be written");
    }
}
