//! The part of the plugin system the application talks to: what is installed,
//! what it was granted, which slash command belongs to which plugin, and one
//! call into a plugin that always comes back.
//!
//! Each plugin runs on its own thread and is spoken to over a channel, so the
//! caller never holds a WebAssembly instance and a plugin that will not come
//! back cannot take a caller's thread with it. Threads are spawned on a plugin's
//! first call, so installing a plugin and never using it costs a directory
//! entry, and having none costs nothing at all.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::library::{Installed, Library, LibraryError, Offered};
use crate::manifest::{ActionSpec, Grants, Permission};
use crate::net::Fetcher;
use crate::sandbox::{Compiled, Sandbox};
use crate::settings::{no_secrets, SecretStore, SettingError, Settings};
use crate::{
    ActionRequest, AnnotateReply, AnnotateRequest, CommandReply, CommandRequest, Failure, Limits,
    NotifyReply, NotifyRequest, OutgoingAnswer, OutgoingRequest, PluginFailure, PluginResponse,
    Transformer,
};

/// Which plugin owns a slash command, and what it was granted at the moment
/// the command was typed. Cheap to hand out: routing must not start a runtime.
#[derive(Debug, Clone)]
pub struct Route {
    pub plugin: String,
    pub command: String,
    grants: Grants,
}

impl Route {
    /// Whether this plugin should be handed the recent messages of `target`.
    /// The caller reads the archive only when this says so, so an ungranted
    /// plugin costs no query.
    pub fn reads_messages(&self, target: &str) -> bool {
        self.grants.holds(Permission::ReadMessages) && self.grants.reaches(target)
    }
}

/// A plugin that annotates a conversation. Named rather than a bare id so the
/// caller cannot hand `annotate` the name of a plugin nobody checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Annotator {
    pub plugin: String,
}

/// A button the composer draws, and which plugin it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginAction {
    pub plugin: String,
    /// The plugin's own name, for the button's tooltip: two plugins may both
    /// offer "Upload".
    pub plugin_name: String,
    pub action: ActionSpec,
}

/// A plugin that decides what is worth interrupting the user for in a
/// conversation. Its own type rather than an `Annotator`, so a plugin granted
/// one hook cannot be handed to the other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notifier {
    pub plugin: String,
}

pub struct PluginRuntime {
    library: Mutex<Library>,
    routes: Mutex<HashMap<String, Route>>,
    workers: Mutex<HashMap<String, Arc<Mutex<Worker>>>>,
    /// Each plugin's code compiled, keyed by what the code was, so a worker
    /// that is replaced after a timeout starts from it without compiling
    /// again, and code installed over it is never mistaken for it.
    compiled: Mutex<HashMap<String, (u64, Compiled)>>,
    limits: Limits,
    /// How a plugin granted `network-requests` reaches the network. Handed in,
    /// because `ircx-net` owns every outbound socket. `net::refuses` is the one
    /// for a host that makes no requests.
    fetch: Fetcher,
    /// Where plugins' secret settings are kept. Handed in, because the keyring
    /// belongs to `ircx-store`; `no_secrets` until the host says otherwise.
    secrets: SecretStore,
}

impl PluginRuntime {
    /// Reads what is installed under `root`. A missing directory is the
    /// ordinary case and is not an error.
    pub fn open(root: PathBuf, limits: Limits, fetch: Fetcher) -> Result<Self, LibraryError> {
        let library = Library::open(root)?;
        let routes = routes_of(&library);
        Ok(Self {
            library: Mutex::new(library),
            routes: Mutex::new(routes),
            workers: Mutex::new(HashMap::new()),
            compiled: Mutex::new(HashMap::new()),
            limits,
            fetch,
            secrets: no_secrets(),
        })
    }

    /// Keeps plugins' secret settings in `secrets`: the operating system's
    /// keyring, in the app.
    pub fn with_secrets(mut self, secrets: SecretStore) -> Self {
        self.secrets = secrets;
        self
    }

    /// Keeps what the user entered in one of a plugin's settings, or clears
    /// it when `value` is `None`. A secret goes to the keyring and nowhere
    /// else. The plugin is started again on its next call, because a running
    /// one holds the values it started with.
    pub fn set_setting(
        &self,
        id: &str,
        key: &str,
        value: Option<&str>,
    ) -> Result<Installed, LibraryError> {
        let mut library = hold(&self.library);
        let installed = library
            .get(id)
            .cloned()
            .ok_or_else(|| LibraryError::Unknown(id.to_owned()))?;
        let spec = installed
            .manifest
            .settings
            .iter()
            .find(|spec| spec.key == key)
            .ok_or_else(|| LibraryError::Setting(SettingError::Unknown(key.to_owned())))?;
        let installed = if spec.is_secret() {
            let kept = match value {
                Some(value) => {
                    let value = spec.accept(value).map_err(LibraryError::Setting)?;
                    self.secrets.set(id, key, &value)
                }
                None => self.secrets.delete(id, key),
            };
            kept.map_err(|why| {
                LibraryError::Setting(SettingError::Unkept(spec.label.clone(), why))
            })?;
            library.set_secret_set(id, key, value.is_some())?
        } else {
            library.set_value(id, key, value)?
        };
        self.stop(id);
        Ok(installed)
    }

    pub fn installed(&self) -> Vec<Installed> {
        hold(&self.library).installed()
    }

    /// Copies a plugin into the library. It is granted nothing until
    /// [`PluginRuntime::set_grants`] is called with what the user allowed.
    pub fn install(&self, source: &Path) -> Result<Installed, LibraryError> {
        let mut library = hold(&self.library);
        let installed = library.install(source)?;
        self.stop(installed.id());
        *hold(&self.routes) = routes_of(&library);
        Ok(installed)
    }

    /// Offers a plugin ircx carries inside itself. See
    /// [`Library::offer_bundled`].
    pub fn offer_bundled(&self, manifest: &[u8], code: &[u8]) -> Result<Offered, LibraryError> {
        let mut library = hold(&self.library);
        let offered = library.offer_bundled(manifest, code)?;
        if let Offered::Installed(installed) | Offered::Updated(installed) = &offered {
            self.stop(installed.id());
            hold(&self.compiled).remove(installed.id());
        }
        *hold(&self.routes) = routes_of(&library);
        Ok(offered)
    }

    /// Grants exactly what it is given, so revoking is granting less. The
    /// plugin's runtime is thrown away, because a running one holds the
    /// surface it was loaded with.
    pub fn set_grants(&self, id: &str, grants: Grants) -> Result<Installed, LibraryError> {
        let mut library = hold(&self.library);
        let installed = library.set_grants(id, grants)?;
        self.stop(id);
        *hold(&self.routes) = routes_of(&library);
        Ok(installed)
    }

    /// Its secrets go with it. They were entered for this plugin and nothing
    /// else can read them, so a keyring entry left behind would be a password
    /// kept for nobody.
    pub fn remove(&self, id: &str) -> Result<(), LibraryError> {
        let mut library = hold(&self.library);
        let secrets: Vec<String> = library
            .get(id)
            .map(|installed| {
                installed
                    .manifest
                    .settings
                    .iter()
                    .filter(|spec| spec.is_secret())
                    .map(|spec| spec.key.clone())
                    .collect()
            })
            .unwrap_or_default();
        library.remove(id)?;
        for key in secrets {
            if let Err(why) = self.secrets.delete(id, &key) {
                tracing::warn!(plugin = %id, %key, %why, "a removed plugin's secret stayed in the keyring");
            }
        }
        self.stop(id);
        hold(&self.compiled).remove(id);
        *hold(&self.routes) = routes_of(&library);
        Ok(())
    }

    /// The plugin that owns `/command`, if one does. A command belongs to a
    /// plugin only while that plugin holds `add-commands`: withdrawing the
    /// grant takes the command out of the client.
    pub fn route(&self, command: &str) -> Option<Route> {
        hold(&self.routes)
            .get(&command.to_ascii_lowercase())
            .cloned()
    }

    /// Runs one command in the plugin that owns it. A plugin that needs an
    /// update still owns its commands, so typing one says why it did not run
    /// rather than that no such command exists. Blocking, and bounded: it
    /// returns within the call deadline plus the grace the limits allow,
    /// whatever the plugin does — plus, the first time a version of a plugin
    /// runs, the host compiling it, which is not the plugin's to spend.
    pub fn run(
        &self,
        route: &Route,
        request: CommandRequest,
    ) -> Result<CommandReply, PluginFailure> {
        self.ask(&route.plugin, |reply| Work::Command(request, reply))
    }

    /// Sends one job to a plugin's worker and waits, bounded, for the answer.
    ///
    /// On a timeout, nothing the instance can see is still running, so the
    /// thread is parked somewhere the deadline could not reach — a host
    /// function that did not come back. Quarantine it: the plugin is dropped,
    /// its thread is left to finish on its own, and the next call gets a new
    /// one.
    fn ask<Reply>(
        &self,
        plugin: &str,
        work: impl FnOnce(Sender<Result<Reply, Failure>>) -> Work,
    ) -> Result<Reply, PluginFailure> {
        let named = |failure| PluginFailure {
            plugin: plugin.to_owned(),
            failure,
        };
        let worker = self.worker(plugin).map_err(named)?;
        let (reply, answer) = mpsc::channel();

        let outcome = {
            let worker = hold(&worker);
            match worker.jobs.send(work(reply)) {
                Ok(()) => answer.recv_timeout(self.limits.call + self.limits.grace),
                Err(_) => Err(RecvTimeoutError::Disconnected),
            }
        };

        match outcome {
            Ok(result) => result.map_err(named),
            Err(RecvTimeoutError::Timeout) => {
                self.stop(plugin);
                Err(named(Failure::Unresponsive))
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.stop(plugin);
                Err(named(Failure::Host("its runtime stopped".into())))
            }
        }
    }

    /// The buttons the composer draws, from every plugin granted
    /// `add-actions`, in install order. Read from the library, so drawing them
    /// starts nothing.
    pub fn actions(&self) -> Vec<PluginAction> {
        hold(&self.library)
            .installed()
            .into_iter()
            .filter(|installed| {
                !installed.needs_update() && installed.grants.holds(Permission::AddActions)
            })
            .flat_map(|installed| {
                installed
                    .manifest
                    .actions
                    .iter()
                    .map(|action| PluginAction {
                        plugin: installed.id().to_owned(),
                        plugin_name: installed.manifest.name.clone(),
                        action: action.clone(),
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Runs one pressed action in the plugin that declared it. Blocking and
    /// bounded, as [`PluginRuntime::run`] is.
    ///
    /// The press is checked against the library rather than trusted from the
    /// caller: an action the plugin does not declare, or one pressed after the
    /// grant was withdrawn, does not reach it, and nor do files for an action
    /// that does not pick them.
    pub fn press(
        &self,
        plugin: &str,
        request: ActionRequest,
    ) -> Result<CommandReply, PluginFailure> {
        let named = |failure| PluginFailure {
            plugin: plugin.to_owned(),
            failure,
        };
        let declared = {
            let library = hold(&self.library);
            let installed = library
                .get(plugin)
                .ok_or_else(|| named(Failure::Host("it is not installed".into())))?;
            if !installed.grants.holds(Permission::AddActions) {
                return Err(named(Failure::Denied(Permission::AddActions)));
            }
            installed
                .manifest
                .actions
                .iter()
                .find(|action| action.id == request.action)
                .cloned()
                .ok_or_else(|| {
                    named(Failure::Host(format!(
                        "it has no action {}",
                        request.action
                    )))
                })?
        };
        if !request.files.is_empty() && !declared.picks_files {
            return Err(named(Failure::Host(format!(
                "{} does not take files",
                declared.label
            ))));
        }
        self.ask(plugin, |reply| Work::Action(request, reply))
    }

    /// Tells a plugin one of its requests finished. Blocking and bounded. A
    /// plugin removed or stopped in the meantime is told nothing, and a fresh
    /// instance no longer holds the files the old one was handed.
    pub fn request_done(
        &self,
        plugin: &str,
        id: u64,
        result: Result<PluginResponse, String>,
    ) -> Result<CommandReply, PluginFailure> {
        self.ask(plugin, |reply| Work::RequestDone(id, result, reply))
    }

    /// The plugins that annotate `target`, so the caller can skip a
    /// conversation nothing watches without starting a runtime to find out.
    /// A plugin that declared `annotates` and was not granted it is not one.
    pub fn annotators(&self, target: &str) -> Vec<Annotator> {
        hold(&self.library)
            .installed()
            .into_iter()
            .filter(|installed| installed.manifest.annotates && !installed.needs_update())
            .filter(|installed| {
                installed.grants.holds(Permission::AnnotateMessages)
                    && installed.grants.reaches(target)
            })
            .map(|installed| Annotator {
                plugin: installed.id().to_owned(),
            })
            .collect()
    }

    /// The plugins that decide what is worth interrupting the user for in
    /// `target`, answered from the library without starting a runtime, as
    /// [`PluginRuntime::annotators`] is.
    pub fn notifiers(&self, target: &str) -> Vec<Notifier> {
        hold(&self.library)
            .installed()
            .into_iter()
            .filter(|installed| installed.manifest.notifies && !installed.needs_update())
            .filter(|installed| {
                installed.grants.holds(Permission::RaiseNotifications)
                    && installed.grants.reaches(target)
            })
            .map(|installed| Notifier {
                plugin: installed.id().to_owned(),
            })
            .collect()
    }

    /// The plugins that may change what the user sends in `target`, in the
    /// order a line goes through them: by id, so the order does not change
    /// with the order they were installed in. Answered from the library, as
    /// [`PluginRuntime::annotators`] is, so a conversation no plugin was
    /// granted sends without waiting on anything.
    pub fn transformers(&self, target: &str) -> Vec<Transformer> {
        let mut found: Vec<Transformer> = hold(&self.library)
            .installed()
            .into_iter()
            .filter(|installed| installed.manifest.transforms && !installed.needs_update())
            .filter(|installed| {
                installed.grants.holds(Permission::TransformOutgoing)
                    && installed.grants.reaches(target)
            })
            .map(|installed| Transformer {
                plugin: installed.id().to_owned(),
            })
            .collect();
        found.sort_by(|a, b| a.plugin.cmp(&b.plugin));
        found
    }

    /// Runs a line the user is about to send through one plugin. Blocking and
    /// bounded, as [`PluginRuntime::run`] is.
    pub fn transform(
        &self,
        transformer: &Transformer,
        request: OutgoingRequest,
    ) -> Result<OutgoingAnswer, PluginFailure> {
        self.ask(&transformer.plugin, |reply| Work::Outgoing(request, reply))
    }

    /// Runs one batch through one notification rule. Blocking and bounded, as
    /// [`PluginRuntime::annotate`] is.
    pub fn notify(
        &self,
        notifier: &Notifier,
        request: NotifyRequest,
    ) -> Result<NotifyReply, PluginFailure> {
        self.ask(&notifier.plugin, |reply| Work::Notify(request, reply))
    }

    /// Runs one batch through one annotator. Blocking and bounded, exactly as
    /// [`PluginRuntime::run`] is.
    pub fn annotate(
        &self,
        annotator: &Annotator,
        request: AnnotateRequest,
    ) -> Result<AnnotateReply, PluginFailure> {
        self.ask(&annotator.plugin, |reply| Work::Annotate(request, reply))
    }

    /// The library lock is taken before the worker map's and never the other
    /// way round, so installing while a command runs cannot deadlock the two.
    ///
    /// It is held across the insert as well: reading what a plugin was allowed
    /// and spawning the thread that enforces it are one step. A `set_grants`
    /// landing between them would leave a worker holding withdrawn grants for
    /// every later call to reuse.
    fn worker(&self, id: &str) -> Result<Arc<Mutex<Worker>>, Failure> {
        if let Some(worker) = hold(&self.workers).get(id) {
            return Ok(Arc::clone(worker));
        }
        // Compiled first, holding no lock but the cache's: it is the slow
        // part, and nothing else should wait for it.
        let installed = hold(&self.library)
            .get(id)
            .cloned()
            .ok_or_else(|| Failure::Host("it is not installed".into()))?;
        let compiled = self.compiled(&installed)?;

        let library = hold(&self.library);
        let installed = library
            .get(id)
            .cloned()
            .ok_or_else(|| Failure::Host("it is not installed".into()))?;

        let mut workers = hold(&self.workers);
        let worker = workers.entry(id.to_owned()).or_insert_with(|| {
            let worker = Worker::spawn(
                installed,
                compiled,
                self.limits,
                Arc::clone(&self.fetch),
                Arc::clone(&self.secrets),
            );
            Arc::new(Mutex::new(worker))
        });
        Ok(Arc::clone(worker))
    }

    /// The plugin's code, compiled. Read from disk each time a worker starts,
    /// so what is compiled is what is installed now; compiled only when it is
    /// not what was compiled last.
    ///
    /// Code read just before an install and grants read just after it would
    /// pair the old code with the new install's grants, which are none: the
    /// next call then starts again from both.
    fn compiled(&self, installed: &Installed) -> Result<Compiled, Failure> {
        if installed.needs_update() {
            return Err(Failure::Host(
                "it was written for an earlier version of ircx and needs an update".into(),
            ));
        }
        let wasm = std::fs::read(installed.entry())
            .map_err(|error| Failure::Host(format!("its code could not be read: {error}")))?;
        let mut hasher = DefaultHasher::new();
        wasm.hash(&mut hasher);
        let version = hasher.finish();

        let mut cache = hold(&self.compiled);
        if let Some((cached, compiled)) = cache.get(installed.id()) {
            if *cached == version {
                return Ok(compiled.clone());
            }
        }
        let compiled = Compiled::new(&wasm)?;
        cache.insert(installed.id().to_owned(), (version, compiled.clone()));
        Ok(compiled)
    }

    /// Drops the plugin's worker. The thread ends when it next looks for work,
    /// or never, if it is wedged — either way nothing waits for it here.
    fn stop(&self, id: &str) {
        hold(&self.workers).remove(id);
    }
}

fn routes_of(library: &Library) -> HashMap<String, Route> {
    let mut routes = HashMap::new();
    for installed in library.installed() {
        if !installed.grants.holds(Permission::AddCommands) {
            continue;
        }
        for command in &installed.manifest.commands {
            routes.insert(
                command.name.to_ascii_lowercase(),
                Route {
                    plugin: installed.id().to_owned(),
                    command: command.name.to_ascii_lowercase(),
                    grants: installed.grants.clone(),
                },
            );
        }
    }
    routes
}

/// A lock this crate holds is only ever held around a map or a channel send,
/// and nothing under one can panic, so a poisoned lock means some other thread
/// died holding it and the data behind it is still whole.
fn hold<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Every shape goes down the same channel, because a plugin is one thread and
/// one instance: a command and a batch of arrivals must not run at once.
enum Work {
    Command(CommandRequest, Sender<Result<CommandReply, Failure>>),
    Annotate(AnnotateRequest, Sender<Result<AnnotateReply, Failure>>),
    Notify(NotifyRequest, Sender<Result<NotifyReply, Failure>>),
    Outgoing(OutgoingRequest, Sender<Result<OutgoingAnswer, Failure>>),
    Action(ActionRequest, Sender<Result<CommandReply, Failure>>),
    RequestDone(
        u64,
        Result<PluginResponse, String>,
        Sender<Result<CommandReply, Failure>>,
    ),
}

struct Worker {
    jobs: Sender<Work>,
}

impl Worker {
    fn spawn(
        installed: Installed,
        compiled: Compiled,
        limits: Limits,
        fetch: Fetcher,
        secrets: SecretStore,
    ) -> Self {
        let (jobs, inbox) = mpsc::channel();
        let name = format!("ircx-plugin-{}", installed.id());
        // A thread that cannot be spawned shows up as a send failure on the
        // first job, which is the same path as a plugin whose thread died.
        let _ = std::thread::Builder::new()
            .name(name)
            .stack_size(2 * 1024 * 1024)
            .spawn(move || work(installed, compiled, limits, fetch, secrets, inbox));
        Self { jobs }
    }
}

/// The plugin's whole life. The instance is built here, on this thread, and
/// never leaves it.
fn work(
    installed: Installed,
    compiled: Compiled,
    limits: Limits,
    fetch: Fetcher,
    secrets: SecretStore,
    jobs: Receiver<Work>,
) {
    let settings = Settings {
        plugin: installed.id().to_owned(),
        specs: installed.manifest.settings.clone(),
        values: installed.values.clone(),
        secrets_set: installed.secrets_set.clone(),
        secrets,
    };
    // A dead instance is not asked for more work: dropping it, as the arms
    // below do, is what makes the next call a fresh plugin rather than a
    // dead one.
    let mut sandbox: Option<Sandbox> = None;

    while let Ok(job) = jobs.recv() {
        let loaded = match sandbox.take() {
            Some(ready) => Ok(ready),
            None => Sandbox::start(
                &compiled,
                &installed.grants,
                limits,
                Arc::clone(&fetch),
                installed.data_file(),
            )
            .map(|sandbox| sandbox.with_settings(settings.clone())),
        };
        let gave_up = match (loaded, job) {
            (Ok(mut ready), Work::Command(request, reply)) => {
                let outcome = ready.call(&request);
                if !ready.is_dead() {
                    sandbox = Some(ready);
                }
                reply.send(outcome).is_err()
            }
            (Ok(mut ready), Work::Annotate(request, reply)) => {
                let outcome = ready.annotate(&request);
                if !ready.is_dead() {
                    sandbox = Some(ready);
                }
                reply.send(outcome).is_err()
            }
            (Ok(mut ready), Work::Notify(request, reply)) => {
                let outcome = ready.notify(&request);
                if !ready.is_dead() {
                    sandbox = Some(ready);
                }
                reply.send(outcome).is_err()
            }
            (Ok(mut ready), Work::Outgoing(request, reply)) => {
                let outcome = ready.outgoing(&request);
                if !ready.is_dead() {
                    sandbox = Some(ready);
                }
                reply.send(outcome).is_err()
            }
            (Ok(mut ready), Work::Action(request, reply)) => {
                let outcome = ready.action(&request);
                if !ready.is_dead() {
                    sandbox = Some(ready);
                }
                reply.send(outcome).is_err()
            }
            (Ok(mut ready), Work::RequestDone(id, result, reply)) => {
                let outcome = ready.request_done(id, result);
                if !ready.is_dead() {
                    sandbox = Some(ready);
                }
                reply.send(outcome).is_err()
            }
            (Err(failure), Work::Command(_, reply)) => reply.send(Err(failure)).is_err(),
            (Err(failure), Work::Action(_, reply)) => reply.send(Err(failure)).is_err(),
            (Err(failure), Work::RequestDone(_, _, reply)) => reply.send(Err(failure)).is_err(),
            (Err(failure), Work::Annotate(_, reply)) => reply.send(Err(failure)).is_err(),
            (Err(failure), Work::Notify(_, reply)) => reply.send(Err(failure)).is_err(),
            (Err(failure), Work::Outgoing(_, reply)) => reply.send(Err(failure)).is_err(),
        };
        if gave_up {
            // The caller gave up on this plugin, so it has been quarantined
            // and nothing will read another answer from it.
            return;
        }
    }
}
