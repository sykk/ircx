# Plugins

A plugin is a WebAssembly component with a manifest. It runs in its own
wasmtime instance on its own thread and reaches the client only through the
functions its grants allow. A component imports everything it can touch, and
ircx hands it no filesystem, no socket and no environment, so the host can
enforce every permission by refusing the corresponding function. A native subprocess would retain the user's filesystem
and network access.

The interface is `crates/ircx-plugin/wit/plugin.wit`, package
`ircx:plugin@0.2.4`. Anything that breaks a plugin changes the minor version;
adding a host function changes only the patch. ircx loads a plugin built for any
0.2.x up to its own, because an older one imports a subset of what the host
offers — `settings.rs::a_plugin_built_for_an_earlier_patch_version_still_runs`
holds it to that with a plugin built from a copy of 0.2.0. A component built
for another minor version is refused at load and says so. Any language that targets the component model
works. The examples are Rust, built with `wit-bindgen` for `wasm32-wasip2`.

The extension points built are the **custom slash command**, the **annotator**,
the **notification rule**, the **composer action** and the **outgoing
transform**. Message renderers, link and attachment providers
and protocol capability adapters are the same shape — the host hands a value
over, the plugin returns one, the host applies a deadline — and are follow-up
work.

## What a plugin looks like

```
greeter/
  plugin.json
  plugin.wasm
```

```json
{
  "id": "greeter",
  "name": "Greeter",
  "version": "1.0.0",
  "description": "Says hello for you",
  "entry": "plugin.wasm",
  "commands": [{ "name": "greet", "summary": "Greet the channel" }],
  "permissions": ["add-commands", "send-messages", "access-channels", "render-content"],
  "channels": ["#ircx"]
}
```

```rust
wit_bindgen::generate!({ path: "wit", world: "plugin" });

struct Greeter;

impl Guest for Greeter {
    fn run_command(call: CommandRequest) -> Result<Option<String>, String> {
        let who = if call.args.is_empty() { "everyone" } else { &call.args };
        ircx::plugin::host::send(&call.target, &format!("hello {who}"))?;
        Ok(Some(format!("greeted {who}")))
    }
    // Every plugin exports all three hooks; the manifest says which ones are
    // used, and ircx never calls the others.
    fn annotate(_: Batch) -> Result<Vec<Note>, String> { Ok(Vec::new()) }
    fn notify(_: Batch) -> Result<Vec<String>, String> { Ok(Vec::new()) }
}

export!(Greeter);
```

The manifest is what the plugin **asks for**. What it **gets** is a separate
file the user writes through the install dialogue, in the same shape, and only
that one is enforced. Nothing can be granted that was not asked for; anything
asked for can be granted less, and revoking is granting less again.

Commands are declared in the manifest, not discovered by running the plugin, so
typing `/greet` can find the plugin that owns it without compiling anything.
Built-in commands always win: a plugin declaring `quit` never sees it.

## Installing one from the application

The command palette's **plugins** action opens the library. Installing asks for
a folder — the one holding a `plugin.json` and the file of code it names — and
copies those two files, and only those two, into `app_data_dir()/plugins/<id>`.
A plugin cannot arrive with its own `grants.json`. The code must begin with the
component header, so a core module, a script or anything else is refused at
install rather than at first use, and so is anything over 8 MiB.

Installing grants nothing, so the permissions screen follows immediately with
what the manifest asked for, each line written by `Permission::summary`. The
two scoped permissions ask where they apply: channels for `access-channels`,
hosts for `network-requests`, and the dialogue will not save a permission that
reaches nothing — a scope left empty, or sending and reading without a
conversation to do it in. That rule is the dialogue's; the library's floor is
`Grants::within`, which refuses anything the manifest never asked for.

**A plugin that asked for `*` is narrowed by picking rather than by spelling.**
The conversations scope draws what the manifest named, then the conversations
the reader is in — every channel and query in the client, out of the store the
sidebar reads. The box beside them covers the one case a picker cannot: a
conversation the reader is not in yet and means to hand over anyway. Only a
manifest asking for every conversation gets either, because one that listed its
channels has already said which ones and `Grants::within` refuses the rest.

A row is a name and never a network, which is what a grant holds: `#ircx` on two
networks is one row to tick and one grant reaching both.

**The two scopes do not spell "any" the same way, and only one of them can.**
`"channels": ["*"]` means every conversation, which is what the shipped examples
ask for and what `Grants::reaches` reads. `"hosts": ["*"]` means nothing:
`Grants::reaches_host` matches a host by name and has no wildcard, because the
permission the user is shown says *"Fetch data from the websites it names"* and
a wildcard is the opposite of naming them.

A manifest asking for it is refused at parse now, rather than installing,
granting, and then turning down every request one at a time with nothing
pointing back at the manifest — which is what it did until #384.

**Installing over a plugin that is already there grants nothing either.** The
grants belong to the code the user was shown, and an id is only a folder name
that any manifest can claim, so a second install starts the question again
rather than inheriting the first one's answer.

The same screen is how a grant is taken back — `set_grants` writes exactly what
it is handed, so revoking is granting less. It takes effect on the next call: a
running session holds the runtime rather than a copy of the grants, and the
plugin's own thread is thrown away whenever they change.

## A plugin from an earlier ircx

Plugins were JavaScript until ircx moved to WebAssembly. One already installed
is kept exactly as it was — its folder, its grants and its saved data — and
never runs. The library lists it with *Needs an update*, offers no permissions
screen for it, and routes nothing to it: typing its command says it needs an
update, and it annotates and raises nothing. Installing a WebAssembly version
over it is the update, and starts the grants again like any install; removing
it is the user's to do.

Nothing deletes it, because the data is the user's and a plugin's author may
ship a WebAssembly version that reads the same `data.json`. Installing a new
JavaScript plugin is refused with a sentence saying why.

## The host surface

Everything a plugin can reach, and nothing else. The WASI imports a component
built for `wasm32-wasip2` expects are linked, so it loads, but behind them is
an empty context: no preopened directory, no environment, no arguments, and
sockets and name lookup switched off —
`permissions.rs::a_plugin_reaches_no_files_sockets_or_environment` tries each
from inside a plugin.

| export or import | needs |
|---|---|
| `run-command` | `add-commands`, and the name declared in the manifest |
| `host.send(target, text)` | `send-messages`, and `target` among the granted channels |
| `command-request.messages` | `read-messages`, and the conversation among the granted channels |
| `annotate` | `annotate-messages`, and `annotates` in the manifest |
| `notify` | `raise-notifications`, and `notifies` in the manifest |
| `host.store-get/set/remove/keys` | `store-local-data` |
| `host.fetch(url)` | `network-requests`, and the URL's host among the granted hosts |
| `host.config-get(key)`, an ordinary setting | nothing: the plugin declared it, and the user filled it in for it |
| `host.config-get(key)`, a secret setting | `use-secrets` |
| `on-action` | `add-actions`, and the action declared in the manifest |
| `host.file-read(handle, offset, length)` | `read-picked-files`, and a handle this instance was given |
| `host.start-request(request)` | `network-requests` and the URL's host among the granted hosts or an address the user entered in a setting that reaches; `read-picked-files` as well for a file body |
| `host.start-request-parts(request, parts)` | the same, with `read-picked-files` for any file among the parts |
| `on-http-done` | nothing more: it answers a request the plugin was allowed to start |
| `on-outgoing` | `transform-outgoing`, `transforms` in the manifest, and the conversation among the granted channels |
| `run-command`'s answer | `render-content` |

`run-command` is given `{ command, args, target, nick, messages }` and answers
with text, or none. Every call is synchronous: the host calls in, the plugin
returns, and the deadline covers all of it.

A plugin's answer is drawn as a client note, named with the plugin's id above
it. That name is the only thing separating it from `/help`'s output, which is
set identically, so it is not decoration: it is how a reader tells what the
client said from what somebody else's code said in their conversation. The
message carries the id in `ChatMessage.via`, which is archived, so a restart
does not turn a plugin's answer back into the client's.

A refusal comes back as an error from the host function, so the plugin can
handle it and do less rather than fail — the same shape the client uses when a
server is missing an IRCv3 capability. It is a sentence, so a plugin that
degrades can say why it did:

```rust
match host::fetch(&url) {
    Ok(body) => Ok(Some(body)),
    Err(refused) => Ok(Some(format!("carried on without it: {refused}"))),
}
```

A plugin that passes the refusal up instead, with `?`, has it reported as the
refusal it was — *not granted*, or *too many messages* — rather than as the
plugin's own error, because the host remembers what it refused during the
call.

## Settings

A plugin that needs to be set up — an address, a token, a choice between two
services — declares its fields in the manifest, and the plugins page draws
them. The plugin draws nothing: it never puts HTML or script in the window, and
everything on the page is the host's, the way a plugin's notes are.

```json
"permissions": ["add-commands", "use-secrets"],
"settings": [
  { "key": "endpoint", "label": "Endpoint", "type": "text", "default": "https://s3.example.com" },
  { "key": "secret-key", "label": "Secret key", "type": "secret" },
  { "key": "public", "label": "Public links", "type": "toggle", "default": true },
  { "key": "method", "label": "Method", "type": "select",
    "options": [{ "value": "s3", "label": "S3" }, { "value": "form", "label": "A form upload" }] },
  { "key": "days", "label": "Days kept", "type": "number", "min": 1, "max": 365, "default": 30 }
]
```

Five kinds: `text`, `secret`, `toggle`, `select` and `number`. Each may carry a
`help` line. A key is shaped like a command name, at most 32 fields, and a
manifest that declares a field the page could not draw — a select without
options, a default the field would refuse, a range holding no number — is
refused at install.

**The plugin reads; only the user writes.** `config-get(key)` answers with what
the user entered, as text — `true` or `false` for a toggle, a number in its
shortest form — or the default, or none. Ordinary values are kept in
`settings.json` in the plugin's folder, which the host writes and the plugin
cannot reach: its own writing goes to `data.json`. A plugin therefore cannot
change its settings behind the user's back. Every value is checked against its
field when it is kept, and again when it is read back, so a value a new version
of the plugin no longer accepts is forgotten rather than handed over.

**A secret lives in the keyring and nowhere else.** It is written to the
operating system's keyring under the plugin's id, the same store a network's
password uses. The window is never sent it back: the field starts empty, says
whether one is set, and replaces it when something is typed; Clear removes it.
`settings.json` notes which secrets are set, by name only, so that listing the
plugins never asks the keyring — which can put an unlock prompt on screen at
launch for nothing — and a secret never entered is not asked for either.

Reading a secret needs `use-secrets`, granted like any permission, and asked for
exactly when the manifest declares a secret field: asking for it without one, or
declaring one without asking, is refused at install. The user can enter a
secret before granting the permission, and the page says the plugin cannot read
it yet.

**An address the user enters can be a host it may reach.** A `text` field with
`"reach": true` takes only an `https://` address, and once the user has entered
one, `network-requests` reaches that address's host as if the manifest had
named it. It is for a service the user chooses — their own upload server, their
own bucket — which no manifest can name in advance. Entering the address is the
grant, and the page says so under the field; `network-requests` must still be
granted. A default does not count: the manifest names its own hosts in `hosts`,
where the install dialogue shows them. A manifest that declares a field that
reaches without asking for `network-requests` is refused at install, and one
asking for `network-requests` may name no host if a field can.

Settings outlive installing over the plugin, as its data does: they are what the
user typed. Its grants do not, for the reason given above. Removing the plugin
removes its secrets from the keyring with it.

## What each permission means, and what enforces it

| permission | in plain terms | enforced by |
|---|---|---|
| read messages | Read the recent messages in the conversation it is used in | The host reads the archive only for a plugin that holds it, and the sandbox drops `call.messages` if handed any without it |
| send messages | Send messages under your nick, which nobody else can tell from your own | `host.send` refuses; nothing else can reach the socket |
| add commands | Add slash commands you can type | Routing ignores plugins without it, so the command does not exist |
| store local data | Keep its own settings and data on this computer | `host.store-*` refuses; it is the only writing a plugin can do, and only inside its own folder |
| access selected channels | Work in the channels you choose, and no others | Scopes both `host.send` and `command-request.messages`; `*` is every conversation and is a choice the user makes explicitly |
| make external network requests | Fetch data from the websites it names | `host.fetch` refuses without the grant or off the granted hosts; only `http` and `https` are addresses |
| render message content | Show text in your conversations | A returned answer is refused without it, and sanitised with it |
| annotate messages | Read every message as it arrives in the channels you choose, and show its own note beside them | `Sandbox::annotate` refuses without it, and `annotators` does not offer the plugin at all |
| raise notifications | Read every message as it arrives in the channels you choose, and mark ones worth interrupting you for | `Sandbox::notify` refuses without it, and `notifiers` does not offer the plugin at all |
| use secrets | Read the passwords and keys you enter in its settings, which ircx keeps in your keyring | `host.config-get` refuses a secret without it; the secret is in the keyring and nowhere the plugin can reach |
| add buttons | Add buttons beside where you type | `PluginRuntime::actions` draws none without it, and `press` refuses an action it does not hold or the manifest does not declare |
| read picked files | Read the files you pick or drop for it, and no others, and send them where it may fetch from | `host.file-read` and a file body refuse without it; a handle names only a file the user picked for this instance, and the path never reaches the plugin |
| change what you send | Read what you send in the channels you choose before it is sent, and change it or stop it | `transformers` does not offer the plugin without it, and `Sandbox::outgoing` refuses; what it hands back is sent as your line and never read as a command |

Sanitising the answer is the host's job under **every** isolation mechanism:
control characters go, and the output is cut to 40 lines and 8 KiB. Nothing
about a sandbox makes a returned string safe to put on screen.

## Composer actions and long requests

A plugin may add buttons beside the composer. It declares them, and the host
draws them; the plugin draws nothing:

```json
"permissions": ["add-actions", "read-picked-files", "network-requests"],
"hosts": ["uploads.example.com"],
"actions": [{ "id": "upload", "label": "Upload", "picks-files": true, "icon": "upload" }]
```

**An icon is named, never supplied.** `icon` is optional, and is one of
`paperclip`, `upload`, `image`, `link`, `code`, `smile` and `clock`. ircx draws
each one in its own stroke, and any other name is refused at install. With
one, the button is the glyph and its label becomes the tooltip; without one,
the button is the label. A plugin cannot hand over an image of its own: one
could draw a padlock or ircx's own controls beside the composer, and an SVG is
a document rather than a picture. A new glyph is a change to ircx.

At most eight actions. An action that picks files needs `read-picked-files`,
and asking for it without one is refused at install, as a secret field without
`use-secrets` is. The tooltip names the plugin, because two plugins may both
offer "Upload" and the reader should know whose code a press runs.

**Pressing one** opens the file picker first if it picks files — cancelling it
presses nothing — then calls `on-action` with the conversation, the user's
nick, and each file's name, size and handle. The plugin never learns where a
file is. It reads one through `file-read`, at most 1 MiB at a time, or names
its handle as a request body. Handles last for the instance, so the next part
of a multipart upload can be sent from `on-http-done`; a fresh instance holds
none. Files dropped on the window are offered to an action that picks files, as
if the user had pressed it and picked them: a dialogue confirms which files go,
to which conversation, through which plugin's action, and asks which action
when more than one could take them.

**A request outlives the call.** `start-request` is checked in the sandbox —
grant, host, method, and none of `Host`, `Content-Length` or the other framing
headers — and returns an id at once. The host sends it after the call
returns, on a task of its own, streaming a file body from disk, and draws a
progress line with Cancel in the conversation the action was pressed in. When
it ends, `on-http-done` is called with the answer whatever its status (a 403
is the plugin's to explain), or with why there is none: cancelled, refused,
unreachable. That call may send, show text, and start the next request. A
request gives up only when the far end has said nothing for 60 seconds: an
upload of a large file is not held to a deadline it cannot meet.

A body can also be sent in pieces, with `start-request-parts`: text the plugin
built, a picked file, more text. A form upload is that shape, and the file in
the middle is streamed from disk like any other file body, so the plugin never
holds it.

What it cannot do: follow a redirect, reach the user's own network (a host the
manifest names that resolves to a local address is refused; one the user typed
into a setting that reaches may be local, because self-hosted storage behind
their own router is theirs to send to), start more than four
requests in one call, build a body over 16 MiB in its own memory, or start a
request from an annotator or a notification rule. Every one of those is a
refusal the plugin sees.

A plugin built for an earlier 0.2.x has no `on-action`. Its buttons are drawn
if its manifest declares them, and pressing one says it has no actions; the
host does not take the manifest's word for what the code exports.

## What a broken plugin costs

The requirement in #13 is that a broken plugin does not take the connection or
the application with it. `tests/failure_modes.rs` asserts it rather than
describing it: every failure mode is followed by a working plugin answering in
the same process.

| what it does | what happens |
|---|---|
| returns an error | reported in its own words against the plugin's name, instance kept |
| panics or traps | reported as a crash, instance thrown away, started fresh next time |
| loops | interrupted on the deadline, same |
| allocates without end | stopped at the memory limit (8 MiB of linear memory), same |
| sends without end | stopped at eight messages a command, and none are sent |
| is not a component, or is built for another version of this interface | refused at load, and says which |
| does not come back at all | the host stops waiting after the deadline and the grace, abandons the thread, and carries on |

The last row is the backstop for the one thing epoch interruption cannot see: a
host function that does not return. See the standing constraints below.

Compiling a component is the expensive step — about 220 ms for a 190 KiB
plugin, 80 ms for the 75 KiB units example — so it happens once per plugin's
code, on the first call, and is kept by the runtime. A crashed or interrupted
instance is started again from the compiled code in a fraction of a
millisecond. The first call is not on the plugin's deadline: a deadline is for
what the plugin does, and compiling is what the host does.

## Standing constraints

Four properties hold only as long as the host surface keeps them. They are
constraints on future work, not things already banked.

- **A plugin may not change what somebody else said.** It can add to a
  conversation and its addition is named — `ChatMessage.via` carries the plugin
  and the timeline draws it — but no hook takes a message somebody else sent and
  returns a different one. The text beside a nick is what that person sent.

  What a plugin may change is what *you* are about to send, with
  `transform-outgoing`: your own line, before it leaves, in the channels you
  granted. That is your text handed to code you allowed to edit it, and what is
  drawn beside your nick is what was sent.

  This is a decision rather than an accident, and it is what the
  permissions are worth. A plugin that can rewrite a message can make someone
  appear to have said anything, and no sandbox helps: the isolation is sound and
  the lie is in what it was legitimately allowed to return. `render-content`
  governs what a plugin may show **of its own**, and nothing more.

  It bounds the unbuilt work as much as the built. A message renderer could
  return spans over the sender's text from a closed host-defined style set; it
  could not return replacement text, links, or a style that makes text vanish.
  A protocol adapter could request a capability and annotate unhandled parsed
  lines, but could not write to the socket. Neither extension point is part of
  this milestone.
- **Hooks are synchronous.** The world exports plain functions, and wasmtime runs
  them on the plugin's own thread under an epoch deadline. Async exports would
  mean a deadline around whatever drives them.
- **`host.fetch` is the one host function that waits.** Before it existed, "a
  plugin can spin but cannot hang" was a property of the mechanism. It is now a
  property of a timeout: the request is given what is left of the call's
  deadline and no more, so a call still ends when it was supposed to, but the
  guarantee rests on whoever makes the request honouring that budget rather
  than on nothing being able to wait at all. Any further host function that
  waits owes the same discipline, and `config-get` is the second: reading a
  secret asks the keyring, which can wait on an unlock prompt for as long as
  it stays on screen, so the read runs on its own thread and is given what is
  left of the call. A keyring that does not answer in time is an error the
  plugin sees, not a plugin held past its deadline.

  The request itself is `ircx-net`'s, under the policy an attachment preview
  gets — size cap, redirect limits, no fetching the user's own network — because
  `ircx-net` is the only crate that opens an outbound socket. `ircx-plugin` is
  handed the ability as a function and can only spend it after the grant and
  the host list have been checked.
- **Termination is epoch interruption.** A clock thread advances wasmtime's
  epoch every 5 ms and each call is armed with its deadline in ticks, so any
  loop in guest code traps when the time is up. It cannot interrupt the host's
  own code, which is why every host function is bounded on its own: `fetch` by
  the time left, the store by its size, `send` by its count.

## The annotator

The second extension point. An annotator is handed a message that arrived and
answers with its own text, drawn beside that message and named with the plugin's
id. It is the command shape under a different trigger: the host hands a value
over, the plugin returns one, the host applies a deadline.

**Built**, end to end: the permission, the manifest flag, the batch call, what
the handler cannot reach, the sanitising, the host handing arrivals over on the
batch that drew them, the note drawn under the message and named with the
plugin, and the note surviving a restart.

```json
{
  "id": "units",
  "name": "Units",
  "version": "1.0.0",
  "description": "Reads Fahrenheit in Celsius",
  "entry": "plugin.wasm",
  "annotates": true,
  "permissions": ["annotate-messages", "access-channels"],
  "channels": ["#ircx"]
}
```

```rust
impl Guest for Units {
    fn annotate(batch: Batch) -> Result<Vec<Note>, String> {
        Ok(batch
            .messages
            .into_iter()
            .filter_map(|message| {
                let celsius = celsius(&message.text)?;
                Some(Note { message: message.id, text: format!("{celsius} °C") })
            })
            .collect())
    }
    // run_command and notify as in the greeter above.
}
```

`celsius` finds a number followed by an optional space and degree sign and an F
that ends a word; it is in the example's source.

Installable once built: `examples/plugins/units`, whose README says how. That
directory is what `ircx-tests/crates/ircx-plugin-tests/tests/examples.rs` builds,
installs and runs, so an example that
stopped working fails the build rather than the person who trusted it. The one
difference from the manifest above is `"channels": ["*"]`, which makes the
install dialogue ask which conversations it may watch.

`annotates` is declared for the reason commands are: a conversation where no
installed plugin annotates costs nothing, because nothing has to be compiled or
started to find that out.

### It runs on arrival, not on draw

Three properties, and the first is what makes the other two affordable.

- **The message is drawn before any annotator runs.** An annotation arrives
  afterwards, as an update to a message already on screen. A slow annotator
  delays its own note and never the conversation, so the deadline stays a
  question about the plugin rather than about message latency.
- **It runs once per message.** The answer is stored beside the message, keyed by
  the message and the plugin, so scrolling redraws it instead of recomputing it,
  and a restart still has it — an `annotations` table keyed by the network, the
  message and the plugin, alongside the one reactions use. The 0.0125 ms in
  `docs/measurements.md` is per slash command, something a person types; calling
  into a plugin while a timeline scrolls is not an option at any figure.
- **An annotator never sees your own messages.** A line you sent is handed back
  to the caller that submitted it rather than appended, and its echo arrives as
  an update to that copy, so neither path reaches an annotator. This is not a
  rule that was decided; it falls out of how a sent message is delivered, and
  `ircx-tests/crates/ircx-core-tests/tests/ergo.rs` is what established it. Anything that wants
  to annotate what you said would have to change that path first.
- **Messages are handed over in batches.** A netsplit rejoin or a history
  backfill is hundreds of messages, and one call per batch keeps the call count
  near the command path's rather than multiplying it by the channel's traffic.
  Measured: fifty messages cost 0.056 ms together against about 0.63 ms one at
  a time, and a conversation nothing annotates costs the 0.0014 ms map lookup
  and no plugin at all. `docs/measurements.md` has the method.

### What an annotate handler cannot reach

| host function | inside an annotate handler |
|---|---|
| `host.send` | refuses, whatever the grants say |
| `host.fetch` | refuses, whatever the grants say |
| `host.store-*` | works |

`host.send` refuses because an annotator that can send **is** the reactive send,
and the bound that makes a plugin's sends safe is the keystroke: `MAX_SENDS` is
eight a command because a command is one thing a person asked for. A send caused
by an arrival has no such unit. Two plugins answering each other's messages pass
every check in `tests/failure_modes.rs` individually while the pair never stops,
and nothing in this crate can see that, because every bound it has is inside a
single call. Opening this means a loop-breaker first — a send caused by an
arrival marked as such, and arrival hooks not firing on a marked message — which
is provenance rather than a rate, and is not designed here.

`host.fetch` refuses because a fetch per arriving message is the client reaching a
remote URL on its own, which is the rule attachments already keep: a preview
loads when the user asks for one. An annotator that wants a fetch is asking for
the one exclusion this milestone made deliberately.

`host.store-*` works, and is the only way an annotator remembers anything — that
this link has been posted before, say. It is a write per message rather than per
command, which is the one cost the permission's own floor does not already
bound.

### It annotates and does not transform

The handler is handed the message and answers with its own text. No signature in
the host surface takes a message somebody else sent and returns a different one,
which is the standing constraint above holding as a type rather than as a
convention. The
annotation is drawn beside what it is about and carries the plugin's id, for the
reason a command's answer does: it is how a reader tells what somebody else's
code said from what the person said.

Sanitising is the host's, as everywhere else: control characters go, newlines
with them, and the answer is cut to 200 characters. The message id a note names
is checked against the batch the plugin was handed, for the reason *It answers
whether, and only about what it was handed* gives below: msgids are not secret,
and without the check a plugin granted one channel could hang a note on a
message in another. A command's 40-line ceiling
is the wrong shape for a note that sits beside one line.

### The permission

`annotate-messages` — *Read every message as it arrives in the channels you
choose, and show its own note beside them*. Scoped by `access-channels`, the way
`host.send` and `command-request.messages` are.

It is a new permission rather than `read-messages` widened, because
`read-messages` says "the conversation it is used in" and means it: the archive
is read for one call, on demand, and not at all otherwise. Reading on arrival is
continuous and has no conversation it was used in, so widening the grant would
leave the install dialogue's sentence describing something smaller than what the
user agreed to.

It is also the eighth. The spec's list is "such as", so an eighth is not a
departure from it, and neither is the ninth below.

### What a broken annotator costs

| what it does | what happens |
|---|---|
| returns an error or crashes | no annotation for that batch, logged once against the plugin's name |
| fails every time | the annotator is dropped for the session after three batches in a row, and the server console says so |
| overruns the deadline | instance thrown away, as for a command; drawn messages are untouched |

The second row is the one a command does not need. A command reports its failure
to the person who typed it, and there is one of those. An annotator that fails on
every message would report as often as the channel talks, so only two moments
are said at all: the first failure, which carries what the plugin said, and the
drop.

The drop is the one the user is told about, in the server console rather than
only in a log. A plugin that has been switched off looks from the outside
exactly like a plugin with nothing to say, and the user installed it expecting
the first. The sentence names the plugin, what stopped, and the repair.

The repair is installing the plugin again. The strikes belong to the connection
and nothing in the plugin itself clears them, so the library tells every running
network when a plugin's entry is installed, granted or removed, and the network
forgets what that plugin did before. Both of its hooks are forgiven at once,
because which one was broken is not something the user was ever shown.

Installing over a plugin resets its grants, so a repair is two steps and the
second one clears the strikes as surely as the first. Until this was built the
only cure was restarting the client, which is the repair nobody tries first.

## The notification rule

The third extension point. A rule is handed a message that arrived and answers
whether it is worth interrupting the user for. Same trigger as the annotator and
a different consent — it reads on arrival and shows nothing — so it owns a
permission of its own rather than borrowing `annotate-messages`.

**Built**, end to end: the permission, the manifest flag, the batch call, what
the handler cannot reach, the check that a rule may only speak about the batch
it was handed, the host asking rules on arrival, the raise surviving a restart,
and the channel going loud.

Installable as it stands: `examples/plugins/deploys`, which
`ircx-tests/crates/ircx-plugin-tests/tests/examples.rs` installs and runs, and which
`ircx-tests/crates/ircx-core-tests/tests/ergo.rs` drives against a real server.

```json
{
  "id": "deploys",
  "name": "Deploys",
  "version": "1.0.0",
  "description": "Raises the build bot when a deploy fails",
  "entry": "plugin.wasm",
  "notifies": true,
  "permissions": ["raise-notifications", "access-channels"],
  "channels": ["#ops"]
}
```

```rust
fn notify(batch: Batch) -> Result<Vec<String>, String> {
    Ok(batch
        .messages
        .into_iter()
        .filter(|message| message.nick == "buildbot" && message.text.contains("failed"))
        .map(|message| message.id)
        .collect())
}
```

The example matches a few bot names and a few words for breaking, as whole
words and ignoring case, which is the only difference.

### What a raise does

The channel goes as loud as it would for the user's own nick — the badge the
sidebar already draws for a mention, which is the only interruption this client
has. The message carries which rule raised it, archived beside it, so a
conversation reopened tomorrow still says why it went loud.

In the conversation, the run takes the accent on its spine, as a mention does,
and the message says `raised by <rule>` beneath it. Both halves are needed: the
spine is what a reader sees while scrolling, and the name is how they decide
whether the rule should have. Without the name the badge is a mystery — a
channel marked as loudly as a mention with nothing in it that mentions them.

Led by the verb rather than by the name, so it cannot be read as an annotation.
A note is the plugin's own words about a message; this is the client's words
about the plugin, and on a message with both they sit one above the other.

A raise arrives *after* the message is drawn, because a rule runs on arrival
rather than on draw and nothing waits for a plugin. The badge therefore moves a
beat later than the message. That is the cost of the conversation never
stalling on somebody else's code, and it is the same trade the annotator makes.

Two places a raise reaches the archive and the message and no badge. In a
**query**, because a query has no loud badge to reach: its badge already means
somebody opened a conversation with the reader and nobody else, and a second
colour would say the same thing twice. In a **muted** conversation, because
that is what the reader asked for — and the rule is still asked, and what it
raised is still written down, because mute is a statement about being
interrupted rather than about the record.

A rule cannot tell the difference and is not meant to: it answers what was
worth reading, and where that lands is the client's.

### Which messages a rule is asked about

Less than an annotator gets. On top of the joins and server chatter neither one
sees, a rule is not handed:

| what | why |
|---|---|
| the user's own lines | interrupting somebody with their own words is not a rule's to decide |
| anything already mentioning their nick, or holding a word they added beside it | the host raised it, and a rule cannot lower it, so the call could not change the answer |
| a history backfill | a backfill is not an interruption: it already happened, and the user asked to see it |

The last one is the difference between a rule and an annotator worth knowing:
an annotator is handed history, because a note about an old message is still
worth having. A raise about an old message is a notification for something that
happened yesterday.

### It raises and cannot lower

The reply carries the messages to raise and has no field for a message the
plugin wants quiet. So a rule cannot take back what the user's own nick raised,
and cannot take back what another rule raised.

This is deliberate and it is the same constraint the annotator holds as a type,
said about attention rather than about text. A plugin that could silence could
hide a person talking to you, and the person would have no way to know it
happened: an interruption that does not arrive leaves nothing behind. Muting a
noisy bot is the use this gives up, and it is the user's setting to make rather
than a plugin's.

Leaving a message out is therefore not "silence this" but "I have nothing to
say about it".

### It answers whether, and only about what it was handed

The answer is a list of ids, and the host drops any the batch did not contain —
the same check `annotate` does, and for the same reason. Without it, a plugin
granted one channel could raise a message in a channel it was never allowed to
read. An id named twice is raised once.

A rule that fails is struck and dropped exactly as an annotator is, and the
console says so in the same words. The two counts are separate: a rule that
fails must not cost the same plugin its annotator, or a working note is lost to
a broken decision.

### What a rule cannot reach

The same three as an annotator, for the same reasons: `host.send` is closed
because the bound that makes a plugin's sends safe is the keystroke, `host.fetch`
is closed because a fetch per arriving message is the client reaching a remote
URL on its own, and `host.store-*` works — it is the only way a rule can be about
more than the message in front of it, such as the third failure this hour.

## Changing what you send

A plugin granted `transform-outgoing` is handed each line you send in the
channels it was granted, before it is sent, and answers with one of three:

```wit
variant outgoing { keep, replace(string), stop(string) }
export on-outgoing: func(message: outgoing-message) -> result<outgoing, string>;
```

`outgoing-message` is `{ target, nick, text, action }`: where it is going, your
nick, the text, and whether you typed it with `/me`. A plugin that does this
targets the world `plugin-that-transforms`, or `plugin-with-actions-that-transforms`
if it also has buttons. The manifest says so:

```json
"transforms": true,
"permissions": ["transform-outgoing", "access-channels"],
"channels": ["*"]
```

### Which lines

What you type into a conversation: plain text, a line started with `//`, and
`/me`. Not `/msg`, `/notice` or `/query` with text, which address someone other
than the conversation the plugin was granted for; not a slash command; and not
a message a plugin sends, because a plugin changing another plugin's message is
a chain nobody chose. A line you type in a conversation no granted plugin
reaches is sent without waiting on anything — `transformers` answers from the
library, as `annotators` does.

### In what order, and what comes back

Every granted plugin is asked in turn, by id, each handed what the one before
left. A `replace` is still your line: it is sent the way what you typed would
have been — split to fit, or a multiline batch where the server allows one —
and never read as a command, so a plugin that answers `/quit` has the
conversation read `/quit`. The null byte and the carriage return are taken out,
and a line longer than 8 KiB is refused rather than sent.

`stop` keeps the line from being sent and puts it back in the composer with the
plugin's reason. So does a line the plugin empties.

### When it fails

A plugin that errors, overruns its deadline or crashes **stops the line**, the
way `stop` does, and the composer says which plugin and that Settings → Plugins
can turn it off. Letting the line through unchanged would be the other choice,
and it is the wrong one: a plugin granted this may be the one keeping something
out of what you send, and when it breaks you should find out before the line
leaves, not after.

The line waits on the connection task, as a plugin command does, so each
plugin's deadline bounds how long sending takes.

### What it cannot reach

The same as an annotator: `host.send`, `host.fetch` and `host.start-request`
are closed — it runs on every line you send, and a send or a fetch caused by
your typing is not one you made — and `host.store-*` and `host.config-get` work.

## Plugins ircx ships with

**Uploads** (`plugins/uploads`) sends a file you pick or drop to a server you
choose — a form upload host such as Catbox, storage that takes a `PUT` or
`POST`, or S3-compatible storage, signed — and posts the link. It is an
ordinary plugin: `src-tauri/build.rs` builds it for `wasm32-wasip2` from its
source on every build, so the component in the app is always the one in the
repository, and ircx offers it to the library at every start.

- It is installed the first time, granted nothing, like any install.
- While it is still the one ircx installed, a newer ircx updates it in place
  and keeps what the user granted it, narrowed to what the new version asks
  for. `bundled.json` at the root of the library keeps the manifest ircx
  installed, byte for byte: a `plugin.json` that differs from it is not ircx's,
  whatever its id and version say.
- One the user removed stays removed, and a plugin of their own under the id
  `uploads` is theirs: ircx touches neither.

An upload is signed with `UNSIGNED-PAYLOAD`, because the plugin never holds the
file to hash it: the signature covers the request, and TLS covers the bytes.
The address field reaches, so the plugin may send only to the server the user
entered, or to Catbox, which its manifest names for the setup that needs no
account. After an upload to the server it was sent to, it asks that server
whether the link opens (a `HEAD`) and holds back a link to a private bucket
rather than sending one nobody else can read. Its signing and provider logic is
plain Rust with its own tests, including the example AWS publishes.

**Moving from an earlier ircx.** An upload provider configured before uploads
became a plugin is moved into Uploads' settings on the first start, its secret
from one keyring entry to the other, and then forgotten. A provider that moves
whole is granted what Uploads asks for, because uploads worked before the
upgrade and should after it. One that does not (an `http://` address, which
the plugin refuses) is granted nothing, and the plugins page shows what is left
to fix. `ircx-core::uploads` does the move.

## What is not built

- **Three plugin extension points.** Message renderers, link and attachment
  providers, and protocol adapters are outside this milestone.
- **A second plugin's marginal cost.** Every figure in `docs/measurements.md` is
  one plugin.
