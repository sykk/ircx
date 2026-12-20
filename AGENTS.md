# ircx

Desktop IRCv3 client. Rust core, Tauri 2 shell, React 19 frontend.
Product spec: `ircclient.md`. Visual reference: `docs/mockup.png`.

`docs/mockup.png` is the visual authority and is deliberately minimal: flat
sidebar, icon-only header actions, members-only context panel, no chrome that
does not earn its space. When adding UI, the question is whether the mockup
would have drawn it.

How the conversation *reads* — grouping, gutter timestamps, nick colour,
presence digests, the unread seam, typography — follows
`readability/READABILITY.md`, which supersedes the mockup on those points. The
code and tests remain authoritative for constants: the nick palette stays
inside 186-335deg, asserted by `src/styles/tokens.test.ts`.

## Design notes

Why things are the way they are lives in `docs/design/`. Read the one for the
area you are changing before changing it:

- `timeline.md`: grouping and the spine, presentation settings, mIRC colours
  and markdown, faces, presets, panes
- `settings.md`: the settings dialog, its sections and its Escape rules
- `themes.md`: one theme system with modern and classic kinds (proposed)
- `ignore-and-redaction.md`: ignore, mute, redaction, and the ergo probe
- `dcc.md`: DCC transfers, their three layers, and the HexChat probe

## Measurements and manual checks

When a PR claims something about startup, memory or size, the figure goes in
`docs/measurements.md` with its method and what it excludes; do not cite a
number only from a PR description. `docs/manual-verification.md` lists what no
test can establish: keep historical results in Git, add a test when a check
becomes repeatable, and do not let an unverified path pass for a verified one.
Neither is a duty on every change.

## Layer boundaries

Dependencies point one direction. A layer may use the one below it, never above.

```
src/                 React UI
src-tauri/           Tauri commands, event pump, app wiring
crates/ircx-core     caps, SASL, session state, command dispatch
crates/ircx-plugin   plugin manifest, permission grants, WebAssembly sandbox
crates/ircx-store    SQLite archive, FTS5, drafts, config, keyring
crates/ircx-net      TLS transport, line framing, reconnect, the preview fetch
crates/ircx-proto    line parsing and serialisation
crates/ircx-ipc      types crossing the Tauri boundary
```

`ircx-proto` has no I/O and no async. `ircx-net` knows where a line ends and
nothing about what it means. Neither depends on `ircx-ipc`. `ircx-plugin` knows
nothing about IRC: it takes a command and gives back what the plugin asked the
host to do, and `ircx-core` is what turns that into messages. `docs/plugins.md`
is the permission model. Message renderers, link and attachment providers, and
protocol adapters are outside this milestone; the same document records the
constraints future implementations must keep.

## The IPC contract

`crates/ircx-ipc` is the single source of truth. Rust types there generate
`src/types/generated/*.ts` via ts-rs during `cargo test -p ircx-ipc`
(`npm run bindings`).

Changing a type in `ircx-ipc` means regenerating and committing the TypeScript
in the same commit. CI fails otherwise. Never hand-edit `src/types/generated`.

Frontend code imports types from `@/types` and calls the backend through
`@/lib/ipc`, never `invoke` directly.

## Conventions

- Colours come from the theme in force. `src/styles/tokens.css` states the
  contract, `src/styles/themes/<id>/` holds the values, and `src/lib/theme`
  loads them. A hardcoded colour, shadow, scrim or opacity in a component is a
  bug: a theme is a set of token values and cannot patch anything else.
- Every Tauri command returns `Result<T, String>` where the error is written for
  a user, not a log. "Nickname already in use on irc.libera.chat" — not
  "ERR_NICKNAMEINUSE (433)".
- Unsupported IRCv3 capabilities degrade to plain IRC. A missing capability
  changes what the UI offers; it never produces an error.
- `unwrap()` and `expect()` are for invariants that cannot fail, not for cases
  you have not handled yet. A panic in a connection task kills the session.

## Scope for the current milestone

Not in scope, but keep the extension points clean: custom encryption,
file hosting, threads, cloud sync. Voice and video are planned for later, not
this milestone. `EncryptionState` stays `Plaintext`; no encryption UI ships
even though the mockup shows it.

Attachments are render-only. Previews load on explicit user action; the client
never fetches a remote URL on its own.

## Working agreement

One issue, one branch, one PR. Branch names: `feat/<area>-<slug>`,
`fix/<area>-<slug>`. Keep PRs reviewable — if a change touches more than its
issue describes, split it.

Before pushing:

```
cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm run typecheck && npm run lint
```

Inline `#[cfg(test)]` modules stay here, and these checks are all CI runs.

Integration and UI tests live in `sykk/ircx-tests`, a development checkout
beside this one that `scripts/checkout-tests.sh` clones and links. It exists so
test files do not weigh down this repository. Nothing here depends on it: a
change is done when the checks above pass, it never needs a PR in ircx-tests,
and CI here never runs it. Run it when it helps; when it falls behind a change
here, it is fixed there, afterwards.

Write tests for parsing, state transitions, and anything with an edge case a
server can trigger. Do not write tests that assert a mock was called.
