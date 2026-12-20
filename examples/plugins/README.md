# Example plugins

Each is a Rust crate that builds a WebAssembly component, with the
`plugin.json` that describes it.

- **units** — reads Fahrenheit in Celsius, as a note beside the message. The
  annotator from `docs/plugins.md`, and the smallest thing that shows what an
  extension point is: one hook, one permission, no way to say anything as you.
- **deploys** — interrupts you when a build bot says something failed. The
  notification rule from `docs/plugins.md`: it can raise a message and cannot
  quiet one.

## Building one

You need the `wasm32-wasip2` target once:

```
rustup target add wasm32-wasip2
```

Then, in the example's folder:

```
cargo build --release --target wasm32-wasip2
cp target/wasm32-wasip2/release/units.wasm plugin.wasm
```

(`deploys.wasm` for the other.) The folder now holds `plugin.json` and
`plugin.wasm`, which is what the install dialogue asks for. The built file is
not committed.

The interface they build against is `crates/ircx-plugin/wit/plugin.wit`. A
plugin of your own can start as a copy of either: change the `path` in its
`wit_bindgen::generate!` to wherever you keep that file.

`ircx-tests/crates/ircx-plugin-tests/tests/examples.rs` builds, installs and
runs every plugin here, so an example that stopped working fails the build
rather than the person who trusted it.
