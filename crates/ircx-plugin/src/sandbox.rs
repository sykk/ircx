//! One plugin inside one WebAssembly instance.
//!
//! A plugin is a component built against `wit/plugin.wit`. It gets WASI with
//! nothing in it — no files, no sockets, no environment, no arguments — and
//! reaches the client only through the six host functions below, so the
//! permission checks in this file are the whole of what a grant means.
//!
//! Termination rests on epoch interruption: one thread advances the engine's
//! epoch every [`TICK`], and a call that outlives its deadline traps at the
//! next check the compiled code makes. Cranelift puts a check in every loop
//! header and function entry, so there is no instruction sequence a plugin can
//! write that the deadline cannot see, which QuickJS could only promise for
//! its bytecode and the parts of its C that called the handler.
//!
//! The instance is built on the thread that will use it and never moves.

use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Config, Engine, ResourceLimiter, Store, Trap};
use wasmtime_wasi::{WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};

use crate::data::LocalData;
use crate::manifest::{Grants, Permission};
use crate::net::{FetchRequest, Fetcher};
use crate::settings::{SecretStore, Settings};
use crate::{
    ActionRequest, AnnotateReply, AnnotateRequest, ArrivedMessage, CommandReply, CommandRequest,
    Failure, Limits, Note, NotifyReply, NotifyRequest, Outgoing, OutgoingAnswer, OutgoingRequest,
    PluginBody, PluginPart, PluginRequest, PluginResponse,
};

mod bindings {
    wasmtime::component::bindgen!({ path: "wit", world: "plugin" });
}
use bindings::ircx::plugin::{host, types as wit};
use bindings::{Plugin, PluginPre};
use wasmtime::component::Instance;

/// What a command may put into the conversation. A plugin that returns more
/// than this is truncated rather than terminated: the output is the part the
/// user asked for.
const MAX_OUTPUT_BYTES: usize = 8 * 1024;
const MAX_OUTPUT_LINES: usize = 40;
/// Messages one command may send. A slash command is one user action, and a
/// plugin turning it into a flood is the failure mode the spec names.
const MAX_SENDS: usize = 8;
/// A note sits beside one line, so a command's forty-line ceiling is the wrong
/// shape for it.
const MAX_NOTE_CHARS: usize = 200;
/// How often the epoch advances. A deadline is accurate to about this, which
/// is far finer than the two seconds a call is allowed.
const TICK: Duration = Duration::from_millis(5);
/// Table elements a plugin may hold. Rust guests use one small table for
/// indirect calls; this is room for that and a margin, not for a plugin that
/// grows tables to use memory the memory limit would refuse.
const MAX_TABLE_ELEMENTS: usize = 20_000;
/// Requests one call may start. An upload is one, a multipart upload's next
/// part is another from `on-http-done`; a plugin starting dozens per press is
/// the flood `MAX_SENDS` exists for, aimed at a host instead of a channel.
const MAX_REQUESTS: usize = 4;
/// Files one instance may be holding handles to.
const MAX_PICKED: usize = 64;
/// The most `file-read` returns at once, so a plugin reading a large file
/// cannot make the host allocate all of it in one call.
const MAX_FILE_READ: u32 = 1 << 20;
/// A body the plugin builds in its own memory. A picked file is streamed from
/// disk and is not held to this.
const MAX_REQUEST_BYTES: usize = 16 << 20;
/// Pieces in one body. A form upload needs three.
const MAX_PARTS: usize = 64;
/// The most a plugin may turn your line into. A line longer than the server
/// takes is split or sent as a multiline batch, as a long line you typed is;
/// this bounds what one keystroke can become.
const MAX_OUTGOING_BYTES: usize = 8 * 1024;
const MAX_LABEL_CHARS: usize = 80;
const METHODS: [&str; 6] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"];
/// The framing is the host's. Checked again where the request is sent; here so
/// the plugin hears it while it is still running.
const RESERVED_HEADERS: [&str; 7] = [
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "upgrade",
    "te",
    "trailer",
];

/// What `on-action` and `on-http-done` return: text to show, or why not.
type Answer = Result<Option<String>, String>;

/// Request ids, unique for the life of the process.
static NEXT_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The engine and linker every plugin shares. Built on the first load rather
/// than at startup, so a user with no plugins never compiles anything, and
/// never spawns the thread that keeps time.
struct Shared {
    engine: Engine,
    linker: Linker<HostState>,
}

fn shared() -> Result<&'static Shared, Failure> {
    static SHARED: OnceLock<Result<Shared, String>> = OnceLock::new();
    SHARED
        .get_or_init(|| build().map_err(|error| root_cause(&error)))
        .as_ref()
        .map_err(|why| Failure::Host(format!("the plugin runtime could not start: {why}")))
}

fn build() -> wasmtime::Result<Shared> {
    let mut config = Config::new();
    config.epoch_interruption(true);
    let engine = Engine::new(&config)?;
    let mut linker = Linker::new(&engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker)?;
    Plugin::add_to_linker::<_, HasSelf<_>>(&mut linker, |state| state)?;

    // The clock. It holds the engine weakly, so it is never what keeps one
    // alive, though the engine here lives as long as the process.
    let weak = engine.weak();
    std::thread::Builder::new()
        .name("ircx-plugin-clock".into())
        .spawn(move || {
            while let Some(engine) = weak.upgrade() {
                engine.increment_epoch();
                drop(engine);
                std::thread::sleep(TICK);
            }
        })?;
    Ok(Shared { engine, linker })
}

/// Why a host function refused. Recorded on the host's side rather than read
/// back out of the error the plugin returns, so a plugin cannot fake a denial
/// by returning a string that looks like one.
#[derive(Debug, Clone, Copy)]
enum Refusal {
    Denied(Permission),
    Flooded,
}

/// Refuses memory past the plugin's limit, and remembers that it did: a Rust
/// guest that cannot allocate aborts, and the abort is an ordinary trap, so
/// this flag is what tells running out of memory from any other crash.
struct Limiter {
    memory: usize,
    refused: bool,
}

impl ResourceLimiter for Limiter {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let allowed = desired <= self.memory;
        self.refused |= !allowed;
        Ok(allowed)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(desired <= MAX_TABLE_ELEMENTS)
    }

    fn instances(&self) -> usize {
        16
    }

    fn tables(&self) -> usize {
        16
    }

    fn memories(&self) -> usize {
        4
    }
}

/// Everything the host functions share. One plugin, one store, one thread.
struct HostState {
    grants: Grants,
    /// What the plugin is doing, while it is doing something that arrived
    /// rather than something the user typed. `send` and `fetch` read it before
    /// they read the grants, because no grant opens them here. `None` outside
    /// such a call.
    on_arrival: Option<&'static str>,
    outbox: Vec<Outgoing>,
    refusal: Option<Refusal>,
    data: LocalData,
    fetch: Fetcher,
    /// What the plugin declared and what the user entered. Replaced whole:
    /// the runtime starts a new instance when a value changes.
    settings: Settings,
    /// Secrets already read from the keyring by this instance, so a plugin
    /// that asks on every call waits for the keyring once.
    secrets_read: HashMap<String, Option<String>>,
    /// Files the user picked for this plugin's actions, by handle. Held for
    /// the instance's life, so `on-http-done` can send the next part of a
    /// file an action was handed; a fresh instance holds none.
    picked: Vec<PathBuf>,
    /// Requests started during the current call.
    requests: Vec<PluginRequest>,
    /// When the current call started, and what it was given.
    started: Instant,
    budget: Duration,
    limiter: Limiter,
    wasi: WasiCtx,
    table: ResourceTable,
}

impl WasiView for HostState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl HostState {
    /// A host the grant names, or one the user entered in a `reach` setting.
    /// Either way `network-requests` itself has to be granted.
    fn reaches_host(&self, host: &str) -> bool {
        self.grants.reaches_host(host)
            || (self.grants.holds(Permission::NetworkRequests) && self.settings.reaches_host(host))
    }

    fn deny(&mut self, permission: Permission) -> String {
        self.refusal = Some(Refusal::Denied(permission));
        // Returned rather than trapped, so a plugin can handle it and degrade
        // instead of dying — the same shape as a missing IRCv3 capability.
        format!("ircx: {} was not granted", permission.name())
    }

    /// A hook that runs on arrival cannot send, because the bound that makes a
    /// plugin's sends safe is the keystroke, and a send caused by an arrival
    /// has no such unit. It cannot fetch because a fetch per arriving message
    /// is the client reaching a remote URL on its own, the one exclusion this
    /// milestone made deliberately.
    ///
    /// Not recorded as a `Refusal`. A refusal is recorded so a plugin cannot
    /// fake a denial, and no grant opens these, so it surfaces as the
    /// plugin's own error if the plugin passes it on.
    fn closed_on_arrival(&self, what: &str) -> Option<String> {
        self.on_arrival
            .map(|doing| format!("ircx: {what} is not available while {doing}"))
    }

    /// What is left of the current call's budget. A host function that has to
    /// wait for anything waits for at most this, which is what keeps a
    /// blocking call inside the deadline the plugin was given.
    fn remaining(&self) -> Duration {
        self.budget.saturating_sub(self.started.elapsed())
    }
}

impl wit::Host for HostState {}

impl host::Host for HostState {
    fn send(&mut self, target: String, text: String) -> Result<(), String> {
        if let Some(closed) = self.closed_on_arrival("sending") {
            return Err(closed);
        }
        if !self.grants.holds(Permission::SendMessages) {
            return Err(self.deny(Permission::SendMessages));
        }
        if !self.grants.reaches(&target) {
            return Err(self.deny(Permission::AccessChannels));
        }
        if self.outbox.len() >= MAX_SENDS {
            self.refusal = Some(Refusal::Flooded);
            return Err("ircx: one command may not send this many messages".into());
        }
        self.outbox.push(Outgoing { target, text });
        Ok(())
    }

    fn fetch(&mut self, url: String) -> Result<String, String> {
        if let Some(closed) = self.closed_on_arrival("fetching") {
            return Err(closed);
        }
        if !self.grants.holds(Permission::NetworkRequests) {
            return Err(self.deny(Permission::NetworkRequests));
        }
        let host_name = crate::net::host_of(&url).ok_or("ircx: that is not a URL")?;
        if !self.reaches_host(&host_name) {
            return Err(self.deny(Permission::NetworkRequests));
        }
        // The remaining budget, so a request cannot carry the call past the
        // deadline it was given. The epoch cannot interrupt a host function,
        // so this is the only thing bounding the wait.
        let request = FetchRequest {
            url,
            budget: self.remaining(),
        };
        (self.fetch)(request)
            .map(|response| response.body)
            .map_err(|error| format!("ircx: {error}"))
    }

    fn store_get(&mut self, key: String) -> Result<Option<String>, String> {
        if !self.grants.holds(Permission::StoreLocalData) {
            return Err(self.deny(Permission::StoreLocalData));
        }
        Ok(self.data.get(&key))
    }

    fn store_set(&mut self, key: String, value: String) -> Result<(), String> {
        if !self.grants.holds(Permission::StoreLocalData) {
            return Err(self.deny(Permission::StoreLocalData));
        }
        self.data
            .set(key, value)
            .map_err(|error| format!("ircx: {error}"))
    }

    fn store_remove(&mut self, key: String) -> Result<(), String> {
        if !self.grants.holds(Permission::StoreLocalData) {
            return Err(self.deny(Permission::StoreLocalData));
        }
        self.data
            .remove(&key)
            .map_err(|error| format!("ircx: {error}"))
    }

    fn store_keys(&mut self) -> Result<Vec<String>, String> {
        if !self.grants.holds(Permission::StoreLocalData) {
            return Err(self.deny(Permission::StoreLocalData));
        }
        Ok(self.data.keys())
    }

    /// Needs no permission for an ordinary field: the plugin declared it and
    /// the user filled it in for this plugin to read. A secret needs
    /// `use-secrets`, in every hook, because what decides is whose password
    /// it is rather than what the plugin is doing.
    fn config_get(&mut self, key: String) -> Result<Option<String>, String> {
        let Some(spec) = self.settings.spec(&key) else {
            return Err(format!("ircx: {key} is not one of this plugin's settings"));
        };
        if !spec.is_secret() {
            return Ok(self
                .settings
                .values
                .get(&key)
                .cloned()
                .or_else(|| spec.default_value()));
        }
        if !self.grants.holds(Permission::UseSecrets) {
            return Err(self.deny(Permission::UseSecrets));
        }
        if !self.settings.secrets_set.contains(&key) {
            return Ok(None);
        }
        if let Some(read) = self.secrets_read.get(&key) {
            return Ok(read.clone());
        }
        let read = read_secret(
            &self.settings.secrets,
            &self.settings.plugin,
            &key,
            self.remaining(),
        )?;
        self.secrets_read.insert(key, read.clone());
        Ok(read)
    }

    fn file_read(&mut self, handle: u32, offset: u64, length: u32) -> Result<Vec<u8>, String> {
        if let Some(closed) = self.closed_on_arrival("reading a file") {
            return Err(closed);
        }
        if !self.grants.holds(Permission::ReadPickedFiles) {
            return Err(self.deny(Permission::ReadPickedFiles));
        }
        let path = self.picked(handle)?;
        let mut file = std::fs::File::open(&path)
            .map_err(|error| format!("ircx: the file could not be opened: {error}"))?;
        file.seek(SeekFrom::Start(offset))
            .map_err(|error| format!("ircx: the file could not be read: {error}"))?;
        let mut bytes = Vec::new();
        file.take(u64::from(length.min(MAX_FILE_READ)))
            .read_to_end(&mut bytes)
            .map_err(|error| format!("ircx: the file could not be read: {error}"))?;
        Ok(bytes)
    }

    fn start_request(&mut self, request: wit::HttpRequest) -> Result<u64, String> {
        self.queue_request(request, None)
    }

    fn start_request_parts(
        &mut self,
        request: wit::HttpRequest,
        parts: Vec<wit::BodyPart>,
    ) -> Result<u64, String> {
        self.queue_request(request, Some(parts))
    }
}

impl HostState {
    /// Checks a request the plugin asked for and queues it to start once the
    /// call returns. `parts` is the body for `start-request-parts`.
    fn queue_request(
        &mut self,
        request: wit::HttpRequest,
        parts: Option<Vec<wit::BodyPart>>,
    ) -> Result<u64, String> {
        if let Some(closed) = self.closed_on_arrival("starting a request") {
            return Err(closed);
        }
        if !self.grants.holds(Permission::NetworkRequests) {
            return Err(self.deny(Permission::NetworkRequests));
        }
        let host_name = crate::net::host_of(&request.url).ok_or("ircx: that is not a URL")?;
        if !self.reaches_host(&host_name) {
            return Err(self.deny(Permission::NetworkRequests));
        }
        let user_named_host = self.settings.reaches_host(&host_name);
        if !METHODS.contains(&request.method.as_str()) {
            return Err(format!(
                "ircx: {} is not a method ircx sends",
                request.method
            ));
        }
        for (name, _) in &request.headers {
            let token = !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
            if !token {
                return Err(format!("ircx: {name:?} is not a header name"));
            }
            if RESERVED_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
                return Err(format!("ircx: {name} is set by ircx itself"));
            }
        }
        let body = match (request.body, parts) {
            (wit::HttpBody::None, Some(parts)) => self.parts(parts)?,
            (_, Some(_)) => {
                return Err("ircx: a request sent in parts has its body in the parts".into());
            }
            (wit::HttpBody::None, None) => PluginBody::Empty,
            (wit::HttpBody::Bytes(bytes), None) => {
                if bytes.len() > MAX_REQUEST_BYTES {
                    return Err("ircx: that body is larger than a plugin may build in memory: send a picked file instead".into());
                }
                PluginBody::Bytes(bytes)
            }
            // Sending a file is reading it, as far as the user is concerned:
            // its contents leave the machine.
            (wit::HttpBody::File(handle), None) => {
                if !self.grants.holds(Permission::ReadPickedFiles) {
                    return Err(self.deny(Permission::ReadPickedFiles));
                }
                PluginBody::File(self.picked(handle)?)
            }
        };
        if self.requests.len() >= MAX_REQUESTS {
            self.refusal = Some(Refusal::Flooded);
            return Err("ircx: one call may not start this many requests".into());
        }
        let id = NEXT_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let label: String = request
            .label
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_LABEL_CHARS)
            .collect();
        self.requests.push(PluginRequest {
            id,
            label: if label.trim().is_empty() {
                format!("Sending to {host_name}")
            } else {
                label
            },
            method: request.method,
            url: request.url,
            headers: request.headers,
            body,
            user_named_host,
        });
        Ok(id)
    }

    /// A body in pieces, held to the same limits as one in a piece: the
    /// bytes together no more than a plugin may build in memory, and a file
    /// only with `read-picked-files`.
    fn parts(&mut self, parts: Vec<wit::BodyPart>) -> Result<PluginBody, String> {
        if parts.len() > MAX_PARTS {
            return Err(format!("ircx: a body may have at most {MAX_PARTS} parts"));
        }
        let mut built = Vec::with_capacity(parts.len());
        let mut bytes_held = 0usize;
        for part in parts {
            built.push(match part {
                wit::BodyPart::Bytes(bytes) => {
                    bytes_held += bytes.len();
                    if bytes_held > MAX_REQUEST_BYTES {
                        return Err("ircx: that body is larger than a plugin may build in memory: send a picked file instead".into());
                    }
                    PluginPart::Bytes(bytes)
                }
                wit::BodyPart::File(handle) => {
                    if !self.grants.holds(Permission::ReadPickedFiles) {
                        return Err(self.deny(Permission::ReadPickedFiles));
                    }
                    PluginPart::File(self.picked(handle)?)
                }
            });
        }
        Ok(PluginBody::Parts(built))
    }

    fn picked(&self, handle: u32) -> Result<PathBuf, String> {
        self.picked
            .get(handle as usize)
            .cloned()
            .ok_or_else(|| "ircx: that is not a file you were given".to_string())
    }
}

/// Reads one secret, waiting at most `budget` for it.
///
/// The keyring is a service on the other end of a bus, and asking it can
/// block for as long as an unlock prompt stays on screen. The epoch cannot
/// interrupt a host function, so without this a plugin could be held past its
/// deadline by something it never did; with it the read is given what is left
/// of the call, as `fetch` is. A read that runs over is abandoned on its own
/// thread and its answer dropped.
fn read_secret(
    secrets: &SecretStore,
    plugin: &str,
    key: &str,
    budget: Duration,
) -> Result<Option<String>, String> {
    let (answer, answered) = std::sync::mpsc::channel();
    let secrets = std::sync::Arc::clone(secrets);
    let (plugin, wanted) = (plugin.to_owned(), key.to_owned());
    std::thread::Builder::new()
        .name("ircx-plugin-secret".into())
        .spawn(move || {
            let _ = answer.send(secrets.get(&plugin, &wanted));
        })
        .map_err(|_| "ircx: the keyring could not be asked".to_string())?;
    match answered.recv_timeout(budget) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(format!("ircx: {key} could not be read: {error}")),
        Err(_) => Err(format!(
            "ircx: the keyring did not answer in time to read {key}"
        )),
    }
}

/// The ids an on-arrival hook was handed, which is the whole of what it may
/// answer about. What comes back names one of these or is dropped: without
/// this, a plugin granted one channel could hang a note on, or raise, a
/// message in a channel it was never allowed to read. Message ids are not
/// secret.
fn ids(messages: &[ArrivedMessage]) -> BTreeSet<&str> {
    messages.iter().map(|message| message.id.as_str()).collect()
}

/// A plugin compiled to native code and checked against the interface, ready
/// to be instantiated as often as it is needed. Compiling is the host's work
/// rather than the plugin's, and takes a few hundred milliseconds, so it
/// happens once per installed version and never on a plugin's clock.
#[derive(Clone)]
pub struct Compiled {
    pre: PluginPre<HostState>,
}

impl Compiled {
    pub fn new(wasm: &[u8]) -> Result<Self, Failure> {
        let shared = shared()?;
        let component = Component::new(&shared.engine, wasm).map_err(|error| {
            Failure::Host(format!(
                "it is not a WebAssembly component: {}",
                root_cause(&error)
            ))
        })?;
        // Checked here, before anything in it runs: a component that imports
        // what ircx does not offer, or lacks a hook, was built for another
        // interface.
        let pre = shared
            .linker
            .instantiate_pre(&component)
            .and_then(PluginPre::new)
            .map_err(|error| {
                Failure::Host(format!(
                    "it was built for a different version of ircx: {}",
                    root_cause(&error)
                ))
            })?;
        Ok(Self { pre })
    }
}

pub struct Sandbox {
    store: Store<HostState>,
    plugin: Plugin,
    /// For the exports only `plugin-with-actions` has, which the generated
    /// bindings do not know about: looked up by name when they are needed, so
    /// a plugin without actions still loads.
    instance: Instance,
    limits: Limits,
    /// An instance that trapped is in a state the component model promises
    /// nothing about, so the sandbox refuses further calls rather than
    /// pretending it recovered. The runtime above it loads a fresh one.
    poisoned: Option<Failure>,
}

impl Sandbox {
    /// Compiles the component and instantiates it: [`Compiled::new`], then
    /// [`Sandbox::start`].
    pub fn load(
        grants: &Grants,
        limits: Limits,
        fetch: Fetcher,
        wasm: &[u8],
        data_file: PathBuf,
    ) -> Result<Self, Failure> {
        Self::start(&Compiled::new(wasm)?, grants, limits, fetch, data_file)
    }

    /// Instantiates a compiled plugin with these grants, under the same
    /// deadline a call gets.
    pub fn start(
        compiled: &Compiled,
        grants: &Grants,
        limits: Limits,
        fetch: Fetcher,
        data_file: PathBuf,
    ) -> Result<Self, Failure> {
        let shared = shared()?;
        let state = HostState {
            grants: grants.clone(),
            on_arrival: None,
            outbox: Vec::new(),
            refusal: None,
            data: LocalData::open(data_file),
            fetch,
            settings: Settings::none(),
            secrets_read: HashMap::new(),
            picked: Vec::new(),
            requests: Vec::new(),
            started: Instant::now(),
            budget: limits.call,
            limiter: Limiter {
                memory: limits.memory,
                refused: false,
            },
            // No files, environment or arguments, and no sockets: an empty
            // context already refuses every address, and these say so here
            // rather than leaving it to a default.
            wasi: WasiCtxBuilder::new()
                .allow_tcp(false)
                .allow_udp(false)
                .allow_ip_name_lookup(false)
                .build(),
            table: ResourceTable::new(),
        };
        let mut store = Store::new(&shared.engine, state);
        store.limiter(|state| &mut state.limiter);
        store.epoch_deadline_trap();

        // A component can run code as it is instantiated, so that is on the
        // clock too.
        arm(&mut store, limits.call);
        let started = compiled
            .pre
            .instance_pre()
            .instantiate(&mut store)
            .and_then(|instance| Ok((instance, Plugin::new(&mut store, &instance)?)));
        let (instance, plugin) = started.map_err(|error| {
            if store.data().limiter.refused {
                Failure::OutOfMemory
            } else if is_interrupt(&error) {
                Failure::Timeout
            } else {
                Failure::Host(format!("it could not start: {}", root_cause(&error)))
            }
        })?;

        Ok(Self {
            store,
            plugin,
            instance,
            limits,
            poisoned: None,
        })
    }

    /// Gives the plugin its settings: what it declared, what the user entered,
    /// and where its secrets are. Without this it has none, and `config-get`
    /// answers that every key is unknown.
    pub fn with_settings(mut self, settings: Settings) -> Self {
        let state = self.store.data_mut();
        state.settings = settings;
        state.secrets_read.clear();
        self
    }

    /// Whether this instance trapped and will refuse every further call. The
    /// runtime drops a dead sandbox so the next call loads a fresh one.
    pub fn is_dead(&self) -> bool {
        self.poisoned.is_some()
    }

    /// Runs one command hook. The reply carries only what the plugin was
    /// granted: messages it asked to send are already checked, and content is
    /// checked here because the plugin returns it rather than asking for it.
    pub fn call(&mut self, request: &CommandRequest) -> Result<CommandReply, Failure> {
        if let Some(dead) = &self.poisoned {
            return Err(dead.clone());
        }
        self.begin(None);

        // Defence in depth: the runtime above already withholds the history
        // from a plugin that was not granted it.
        let grants = &self.store.data().grants;
        let reads = grants.holds(Permission::ReadMessages) && grants.reaches(&request.target);
        let request = wit::CommandRequest {
            command: request.command.clone(),
            args: request.args.clone(),
            target: request.target.clone(),
            nick: request.nick.clone(),
            messages: match reads {
                true => request
                    .messages
                    .iter()
                    .map(|message| wit::ContextMessage {
                        nick: message.nick.clone(),
                        text: message.text.clone(),
                        time: message.time.clone(),
                    })
                    .collect(),
                false => Vec::new(),
            },
        };

        let outcome = self.plugin.call_run_command(&mut self.store, &request);
        self.reply(outcome)
    }

    /// A button the user pressed. Shaped like a command: it may send, show
    /// text, and start requests, because a press is one thing a person asked
    /// for. The files it picked become handles the plugin can read and send,
    /// and nothing more: it is never told where they are.
    pub fn action(&mut self, request: &ActionRequest) -> Result<CommandReply, Failure> {
        if let Some(dead) = &self.poisoned {
            return Err(dead.clone());
        }
        let Some(export) = self.optional::<(wit::ActionRequest,)>("on-action") else {
            return Err(Failure::Host("it has no actions to press".into()));
        };
        let state = self.store.data_mut();
        if state.picked.len() + request.files.len() > MAX_PICKED {
            return Err(Failure::Host("it has been given too many files".into()));
        }
        let mut files = Vec::with_capacity(request.files.len());
        for path in &request.files {
            let size = std::fs::metadata(path)
                .map(|meta| meta.len())
                .map_err(|error| Failure::Host(format!("a file could not be read: {error}")))?;
            let handle = state.picked.len() as u32;
            state.picked.push(path.clone());
            files.push(wit::PickedFile {
                handle,
                name: path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                size,
            });
        }
        let request = wit::ActionRequest {
            action: request.action.clone(),
            target: request.target.clone(),
            nick: request.nick.clone(),
            files,
        };
        self.begin(None);
        let outcome = export
            .call(&mut self.store, (request,))
            .map(|(answer,)| answer);
        self.reply(outcome)
    }

    /// A request this plugin started has finished, been cancelled, or failed.
    pub fn request_done(
        &mut self,
        id: u64,
        result: Result<PluginResponse, String>,
    ) -> Result<CommandReply, Failure> {
        if let Some(dead) = &self.poisoned {
            return Err(dead.clone());
        }
        let Some(export) =
            self.optional::<(u64, Result<wit::HttpResponse, String>)>("on-http-done")
        else {
            return Err(Failure::Host("it cannot be told a request finished".into()));
        };
        let result = result.map(|response| wit::HttpResponse {
            status: response.status,
            headers: response.headers,
            body: response.body,
        });
        self.begin(None);
        let outcome = export
            .call(&mut self.store, (id, result))
            .map(|(answer,)| answer);
        self.reply(outcome)
    }

    /// An export of `plugin-with-actions`, if the plugin has it.
    fn optional<Params>(
        &mut self,
        name: &str,
    ) -> Option<wasmtime::component::TypedFunc<Params, (Answer,)>>
    where
        Params: wasmtime::component::ComponentNamedList + wasmtime::component::Lower,
    {
        self.instance
            .get_typed_func::<Params, (Answer,)>(&mut self.store, name)
            .ok()
    }

    /// What a command, an action or a finished request came to: the text, the
    /// messages it sent, and the requests it started. On a failure none of
    /// them happen.
    fn reply(
        &mut self,
        outcome: wasmtime::Result<Result<Option<String>, String>>,
    ) -> Result<CommandReply, Failure> {
        let state = self.store.data_mut();
        let sends = std::mem::take(&mut state.outbox);
        let requests = std::mem::take(&mut state.requests);
        let text = self.finish(outcome)?;
        let content = self.content(text.unwrap_or_default())?;
        Ok(CommandReply {
            content,
            sends,
            requests,
        })
    }

    /// One batch through the plugin's annotate hook.
    ///
    /// Unlike a command this needs no `render-content`: the note is the whole
    /// point of the call rather than an optional answer to it, and
    /// `annotate-messages` already says the plugin shows something.
    pub fn annotate(&mut self, request: &AnnotateRequest) -> Result<AnnotateReply, Failure> {
        if let Some(dead) = &self.poisoned {
            return Err(dead.clone());
        }
        self.arrival_allowed(Permission::AnnotateMessages, &request.target)?;
        self.begin(Some("annotating a message"));

        let batch = batch(&request.target, &request.messages);
        let outcome = self.plugin.call_annotate(&mut self.store, &batch);
        let notes = self.finish(outcome)?;

        let handed = ids(&request.messages);
        Ok(AnnotateReply {
            notes: notes
                .into_iter()
                .filter(|note| handed.contains(note.message.as_str()))
                .filter_map(|note| {
                    self.note(Note {
                        message: note.message,
                        text: note.text,
                    })
                })
                .collect(),
        })
    }

    /// One batch through the plugin's notify hook.
    ///
    /// Needs no `render-content`: a rule shows nothing. What it produces is a
    /// list of ids the host already had, so there is no text of the plugin's
    /// to sanitise — the ids are checked against the batch instead, because a
    /// rule may only raise what it was handed.
    pub fn notify(&mut self, request: &NotifyRequest) -> Result<NotifyReply, Failure> {
        if let Some(dead) = &self.poisoned {
            return Err(dead.clone());
        }
        self.arrival_allowed(Permission::RaiseNotifications, &request.target)?;
        self.begin(Some("deciding whether to interrupt you"));

        let batch = batch(&request.target, &request.messages);
        let outcome = self.plugin.call_notify(&mut self.store, &batch);
        let answer = self.finish(outcome)?;

        let handed = ids(&request.messages);
        let mut raised: Vec<String> = Vec::new();
        for id in answer {
            if handed.contains(id.as_str()) && !raised.contains(&id) {
                raised.push(id);
            }
        }
        Ok(NotifyReply { raised })
    }

    /// A line the user is about to send, through the plugin's `on-outgoing`.
    ///
    /// Held like an arrival hook: it may read its settings and data and may
    /// not send, fetch or start requests, because it runs on every line typed
    /// and a send from it would be one the user never made. What it hands back
    /// is still the user's line, so it is cleaned of what could make it more
    /// than one — the null and the carriage return — and kept to a size, and
    /// a line it empties is one it stopped.
    pub fn outgoing(&mut self, request: &OutgoingRequest) -> Result<OutgoingAnswer, Failure> {
        if let Some(dead) = &self.poisoned {
            return Err(dead.clone());
        }
        self.arrival_allowed(Permission::TransformOutgoing, &request.target)?;
        let Ok(export) = self
            .instance
            .get_typed_func::<(wit::OutgoingMessage,), (Result<wit::Outgoing, String>,)>(
                &mut self.store,
                "on-outgoing",
            )
        else {
            return Err(Failure::Host("it cannot change what you send".into()));
        };
        let message = wit::OutgoingMessage {
            target: request.target.clone(),
            nick: request.nick.clone(),
            text: request.text.clone(),
            action: request.action,
        };
        self.begin(Some("changing a line you are sending"));
        let outcome = export
            .call(&mut self.store, (message,))
            .map(|(answer,)| answer);
        match self.finish(outcome)? {
            wit::Outgoing::Keep => Ok(OutgoingAnswer::Keep),
            wit::Outgoing::Replace(text) => {
                let text: String = text.chars().filter(|c| *c != '\0' && *c != '\r').collect();
                if text.trim().is_empty() {
                    return Ok(OutgoingAnswer::Stop("it left nothing to send".into()));
                }
                if text.len() > MAX_OUTGOING_BYTES {
                    return Err(Failure::Raised(format!(
                        "it made your line longer than {} KiB",
                        MAX_OUTGOING_BYTES / 1024
                    )));
                }
                Ok(OutgoingAnswer::Replace(text))
            }
            wit::Outgoing::Stop(reason) => {
                // A reason is shown under the composer, one line, like a note.
                let reason: String = reason
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(MAX_NOTE_CHARS)
                    .collect();
                let reason = reason.trim();
                Ok(OutgoingAnswer::Stop(match reason.is_empty() {
                    true => "it stopped the line without saying why".into(),
                    false => reason.to_owned(),
                }))
            }
        }
    }

    fn arrival_allowed(&self, hook: Permission, target: &str) -> Result<(), Failure> {
        let grants = &self.store.data().grants;
        if !grants.holds(hook) {
            return Err(Failure::Denied(hook));
        }
        if !grants.reaches(target) {
            return Err(Failure::Denied(Permission::AccessChannels));
        }
        Ok(())
    }

    /// Clears what the last call left and starts this one's clock.
    fn begin(&mut self, on_arrival: Option<&'static str>) {
        let call = self.limits.call;
        let state = self.store.data_mut();
        state.on_arrival = on_arrival;
        state.outbox.clear();
        state.requests.clear();
        state.refusal = None;
        state.limiter.refused = false;
        state.started = Instant::now();
        state.budget = call;
        arm(&mut self.store, call);
    }

    /// What a call came to. An error the plugin returned leaves the instance
    /// usable; a trap does not.
    fn finish<T>(&mut self, outcome: wasmtime::Result<Result<T, String>>) -> Result<T, Failure> {
        let state = self.store.data_mut();
        state.on_arrival = None;
        let refusal = state.refusal.take();
        let ran_out = state.limiter.refused;
        match outcome {
            Ok(Ok(answer)) => Ok(answer),
            // The plugin passed a refusal on, or failed on its own. Which one
            // is read from what the host recorded, not from the message.
            Ok(Err(message)) => Err(match refusal {
                Some(Refusal::Denied(permission)) => Failure::Denied(permission),
                Some(Refusal::Flooded) => Failure::Flooded,
                None => Failure::Raised(message),
            }),
            Err(error) => {
                let failure = if ran_out {
                    Failure::OutOfMemory
                } else if is_interrupt(&error) {
                    Failure::Timeout
                } else {
                    Failure::Raised(format!("it crashed ({})", root_cause(&error)))
                };
                self.store.data_mut().outbox.clear();
                self.poisoned = Some(failure.clone());
                Err(failure)
            }
        }
    }

    /// One note, made safe to draw. Newlines go with the other control
    /// characters: this sits beside a line rather than under it.
    fn note(&self, note: Note) -> Option<Note> {
        let mut text: String = note
            .text
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_NOTE_CHARS)
            .collect();
        text.truncate(text.trim_end().len());
        let text = text.trim_start().to_string();
        (!text.is_empty() && !note.message.is_empty()).then_some(Note {
            message: note.message,
            text,
        })
    }

    /// Whatever the plugin returned, made safe to put in the timeline. The
    /// sandbox does not make this safe — the host has to, whatever the
    /// mechanism — so it happens here rather than in the frontend.
    fn content(&self, text: String) -> Result<Option<String>, Failure> {
        if text.trim().is_empty() {
            return Ok(None);
        }
        if !self.store.data().grants.holds(Permission::RenderContent) {
            return Err(Failure::Denied(Permission::RenderContent));
        }
        let mut content = String::new();
        for line in text.lines().take(MAX_OUTPUT_LINES) {
            if content.len() >= MAX_OUTPUT_BYTES {
                break;
            }
            if !content.is_empty() {
                content.push('\n');
            }
            content.extend(line.chars().filter(|c| !c.is_control()));
        }
        let mut end = content.len().min(MAX_OUTPUT_BYTES);
        while !content.is_char_boundary(end) {
            end -= 1;
        }
        content.truncate(end);
        Ok((!content.trim().is_empty()).then_some(content))
    }
}

fn batch(target: &str, messages: &[ArrivedMessage]) -> wit::Batch {
    wit::Batch {
        target: target.to_owned(),
        messages: messages
            .iter()
            .map(|message| wit::ArrivedMessage {
                id: message.id.clone(),
                nick: message.nick.clone(),
                text: message.text.clone(),
                time: message.time.clone(),
            })
            .collect(),
    }
}

/// Sets the deadline `budget` from now, in ticks, rounded up and with one
/// to spare, so a call is never stopped before its budget is spent.
fn arm(store: &mut Store<HostState>, budget: Duration) {
    let ticks = budget.as_nanos().div_ceil(TICK.as_nanos()) + 1;
    store.set_epoch_deadline(u64::try_from(ticks).unwrap_or(u64::MAX));
}

fn is_interrupt(error: &wasmtime::Error) -> bool {
    matches!(error.downcast_ref::<Trap>(), Some(Trap::Interrupt))
}

/// The error and the first thing it was caused by, which is where wasmtime
/// says what was actually wrong.
fn root_cause(error: &wasmtime::Error) -> String {
    let mut said = error.to_string();
    if let Some(cause) = error.chain().nth(1) {
        said = format!("{said}: {cause}");
    }
    said
}
