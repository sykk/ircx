//! Capability negotiation, SASL, session state, and command dispatch.

mod archive;
#[cfg(feature = "calls")]
pub mod call;
#[cfg(feature = "calls")]
mod call_video;
#[cfg(feature = "calls")]
mod calls;
mod caps;
mod casemap;
mod client;
#[cfg(feature = "dcc")]
pub mod dcc;
mod dispatch;
mod history;
mod isupport;
mod message;
mod multiline;
mod numeric;
pub mod plugins;
mod read_marker;
mod sasl;
mod scram;
mod session;
mod sts;
mod task;
mod text;
#[cfg(feature = "dcc")]
mod transfers;
pub mod uploads;
mod who;

pub use caps::SUPPORTED as SUPPORTED_CAPS;
pub use casemap::CaseMapping;
pub use client::version_reply;
pub use isupport::ISupport;
pub use plugins::{
    chosen_grants, describe_action, describe_permissions, describe_plugin, network_for_plugins,
    press_action, run_plugin, spoken, transform_line, PluginCall,
};
pub use session::{
    Action, PageBack, Restored, SaslCredentials, SessionConfig, SessionState, SERVER_TARGET,
};
pub use task::{
    spawn_network, spawn_network_with_plugins, ArchiveWrites, NetworkHandle, SessionCommand,
};
#[cfg(feature = "dcc")]
pub use transfers::{TransferEndpoint, TransferJob};

/// The plugin system, re-exported so the application installs and grants
/// through the same types the session enforces against.
pub use ircx_plugin::{
    ActionSpec, CommandSpec, Grants, Installed, LibraryError, Limits as PluginLimits, Manifest,
    Offered, OutgoingAnswer, OutgoingRequest, Permission, PluginFailure, PluginRuntime,
    SecretStore, Secrets, Transformer,
};

#[cfg(feature = "calls")]
pub use call_video::{stop_watching_call_video, watch_call_video, CallPicture};

/// The microphones and speakers a call can use. Asking can take a moment
/// while the system wakes its devices, so not on a runtime thread.
#[cfg(feature = "calls")]
pub fn audio_devices() -> ircx_ipc::AudioDevices {
    let devices = ircx_media::devices::list();
    let convert = |devices: Vec<ircx_media::devices::Device>| {
        devices
            .into_iter()
            .map(|device| ircx_ipc::MediaDevice {
                id: device.id,
                name: device.name,
            })
            .collect()
    };
    ircx_ipc::AudioDevices {
        inputs: convert(devices.inputs),
        outputs: convert(devices.outputs),
    }
}

/// The cameras a video call can use.
#[cfg(feature = "calls")]
pub fn cameras() -> Vec<ircx_ipc::MediaDevice> {
    ircx_media::camera::list()
        .into_iter()
        .map(|device| ircx_ipc::MediaDevice {
            id: device.id,
            name: device.name,
        })
        .collect()
}

/// A microphone open on its own for Settings' test; dropping it closes it.
#[cfg(feature = "calls")]
pub use ircx_media::devices::Listening;

/// Opens the microphone, by id or the system's choice, to show its level.
#[cfg(feature = "calls")]
pub fn listen_to_microphone(input: Option<String>) -> Result<Listening, String> {
    ircx_media::devices::listen(input).map_err(|error| error.to_string())
}
