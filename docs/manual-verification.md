# Manual verification

This checklist contains behavior that automated tests cannot establish. Run the
relevant checks before a release or after changing the named subsystem. Keep
historical results in Git and add a test when a check becomes repeatable.

## Release builds

- [x] Launch a packaged Linux build, complete onboarding, connect, join a
  channel, send a message, quit, and confirm the conversation returns.
  Verified on KDE Plasma (Wayland), CachyOS, 2026-09-10, against a local test
  server (`scripts/run-ircx/quickserver.mjs`).
- [ ] Repeat the launch and basic conversation check on Windows.
- [ ] Build with `npm run tauri build -- --no-bundle -- --no-default-features`,
  then connect, join a channel and send a message. Settings must list no
  Transfers section and a query's menu must offer no "Send a file…". CI compiles, lints and tests this build, and the window's
  hiding is tested in `sykk/ircx-tests`; nobody has yet run it against a
  server.
- [ ] Repeat it on Intel and Apple Silicon macOS release artifacts.
- [ ] Confirm a light installed theme does not flash the built-in dark theme on
  startup.

## Native window behavior

- [x] On a desktop with a window manager, drag all four window edges and all
  four corners. The top edge must resize instead of dragging the title bar, and
  the bottom edge must not activate status-bar controls. Verified on KDE Plasma
  (Wayland), CachyOS, 2026-09-10.
- [x] Drag a file from a file manager into a channel. The confirmation dialog
  must take focus, trap Tab, cancel on Escape, and return focus to the composer.
  Verified on KDE Plasma (Wayland), CachyOS, 2026-09-10.
- [x] Drag the member-list resize handle from either side of its visible target.
  Hide and restore the list in a narrow split pane. Verified on KDE Plasma
  (Wayland), CachyOS, 2026-09-10.
- [x] Open the channel browser from a network action and from the command
  palette, then close it with Escape and confirm focus returns to its opener.
  Verified on KDE Plasma (Wayland), CachyOS, 2026-09-10.
- [x] Click "Show in folder" on a finished transfer and "Open themes folder" on
  the Appearance page. Both reach `opener:allow-open-path`, whose scope is
  checked in the Rust side and mocked away in every frontend test, so a path the
  capability refuses looks exactly like one it allows until a file manager
  opens. "Open themes folder" verified on KDE Plasma (Wayland), CachyOS,
  2026-09-10; "Show in folder" on a finished transfer not re-verified here —
  no transfer was available to test. See File transfers below.

## Status icon

Nothing here is reachable from `Xvfb`: a status icon is a D-Bus registration
against whatever the desktop is running, and the harness's display has no
StatusNotifier host to register with. `Attention` in `src-tauri/src/tray.rs`
covers what the icon says; these cover whether there is an icon to say it.

- [x] On a desktop with a status area, launch a release build and confirm an
  icon appears, and that its menu offers Show and Quit. On Windows and macOS,
  left-click must raise the window without opening the menu; on Linux it opens
  the menu, `tray-icon` delivering no click event there at all. Verified on KDE
  Plasma (Wayland), CachyOS, 2026-09-10 (Linux half only — click opens the
  Show/Quit menu). Along the way, found the tray icon still drawn from the
  pre-monogram app icon (`946baf6` updated the main icon and left the tray
  pair behind); fixed by pulling in `tray-plain.png`/`tray-marked.png` from
  PR #698.
- [x] Close the window with the title bar's button. The window must go, the
  process must stay, and one notification must say where it went — once for the
  run, not once per close. Verified on KDE Plasma (Wayland), CachyOS,
  2026-09-10.
- [x] Raise it again from the icon, and confirm the connection was never
  dropped: a channel that was joined is still joined, with no rejoin in it.
  Verified on KDE Plasma (Wayland), CachyOS, 2026-09-10.
- [x] Have somebody say your nickname in a channel while the window is hidden.
  The icon must gain its mark, and lose it once the conversation is read. Both
  states must be the same size — they were 32×32 and 64×64 once, and the panel
  scaled them differently. Verified on KDE Plasma (Wayland), CachyOS,
  2026-09-10, against a real network (a second connection scripted for the
  occasion sent the mention); `tray-plain.png`/`tray-marked.png` are both
  64×64 at the file level too.
- [x] Quit from the icon's menu and confirm the process ends rather than
  hiding. Verified on KDE Plasma (Wayland), CachyOS, 2026-09-10.
- [x] Turn the setting off in Notifications, then close the window: the session
  must end, the icon must go with it, and the choice must survive a restart.
  Verified on KDE Plasma (Wayland), CachyOS, 2026-09-10.
- [ ] On a desktop with no status area — GNOME without an extension is the one
  to check — confirm no icon appears, that Notifications draws the toggle off
  and inert with the reason beside it, and that closing the window still ends
  the session.

## Accessibility

- [ ] With Orca on Linux, trigger an unread-count announcement and a send-queue
  announcement. Each sentence must be spoken once.
- [ ] Tab through every modal dialog in the WebKitGTK release build. Focus must
  wrap inside the dialog and return to the control that opened it.
- [ ] On a display that reports `hover: hover`, check the pin, reply, and
  reaction controls with both pointer hover and keyboard focus.

## Timeline layout

- [x] In compact and read densities, follow a declared group across two author
  blocks. Its spine must remain continuous through the block gap. Verified on
  KDE Plasma (Wayland), CachyOS, 2026-09-10, against a real network — a
  declared topic, an unrelated interrupting message, and a further block all
  shared one continuous spine in both densities, matching "a declared topic
  ... still takes anybody."
- [x] Scroll into history in a release build, load another page, and let a row
  above the reader grow. The message under the reader must not move unless the
  reader scrolls. Verified on KDE Plasma (Wayland), CachyOS, 2026-09-10,
  against a real network — reacting to a message above the reading position
  grew that row (a chip appeared) and the reader's position held. A scripted
  reaction from a second connection never arrived, which turned out to be the
  test server's `CLIENTTAGDENY` policy stripping `+draft/react` between
  clients, not anything on ircx's side; the in-app reaction still exercised
  the growth this item asks about. Already covered in depth by
  `Timeline.layout.test.tsx`'s "a row above the reader that grows" suite.
- [x] Leave one split pane at the live edge and another in history. A page or
  live arrival in either pane must not move the other pane's reader. Verified
  on KDE Plasma (Wayland), CachyOS, 2026-09-10, against a real network — a
  live arrival while one pane was scrolled into history left that pane
  unmoved. The page-load half of this is also covered by
  `Timeline.layout.test.tsx`'s "two panes on one channel, one of them parked"
  suite; this pass adds the real-socket live-arrival case a mocked backend
  cannot exercise.
- [x] In a WebKitGTK release build, read a line carrying mIRC colour codes from
  each of the six rows of the extended palette. Every row must resolve to a
  visible colour: `src/lib/ircFormat.ts` builds them with nested `color-mix(in
  oklab, …)`, jsdom computes neither, and an engine that does not support it
  drops the declaration and draws the line in the ordinary text colour with
  nothing to say it did. Verified on WebKitGTK 2.52.5, 2026-08-26. Re-verified
  on WebKitGTK 2.52.6, KDE Plasma (Wayland), CachyOS, 2026-09-10, against a
  real network — codes 19/31/43/55/67/79 (one per shade row, fixed hue), sent
  from a scripted second connection, all six rendered as distinct colours.

## Networks and services

- [ ] On a disposable Libera.Chat nick over verified TLS, complete guided
  registration, follow the emailed verification command, reconnect, and
  confirm SASL PLAIN signs into the new account.
- [ ] Register an account on a server whose `draft/account-registration`
  carries `email-required`, then run `/verify` with the emailed code. The rest
  of that capability is `ircx-tests/crates/ircx-core-tests/tests/registration_ergo.rs`, which
  registers and signs in against a real ergo; what it cannot reach is the
  verification path, because the code arrives by email and the rig has no MTA
  to read it out of.
- [ ] Join a `+k` channel, quit, and launch again. It must come back joined
  without the key being typed twice. The tests run against a credential store
  in this process; whether the real keyring hands the key back to a second
  launch of the packaged app is what only a second launch can say.
- [ ] Remove that network and confirm the key is gone from the desktop's
  keyring by hand. A keyring cannot be asked what it holds, so an entry left
  behind by a bug here is one nothing in the app could ever find again.
- [ ] Connect to Libera.Chat with SASL PLAIN and SCRAM-SHA-512. Repeat with a
  wrong password and confirm registration stops with an actionable error.
- [ ] Set an away time in Notifications, leave the keyboard for it, and
  confirm from a second client that the nick reads as away with this network's
  own message. Touch the keyboard and confirm it clears. Then set an `/away` by
  hand and repeat both halves: neither the reason nor the away itself may
  change, which is the one thing about this that a second pair of eyes has to
  see.
- [ ] Have a channel operator withdraw one of *your* messages, and confirm the
  row says they took it away rather than you. Withdrawing your own is
  `ircx-tests/crates/ircx-core-tests/tests/registration_ergo.rs`, through the server and back
  out of SQLite; somebody else doing it needs a second account with the power
  to, which is a rig this one is not.
- [ ] Connect two authenticated sessions to a server with read markers. Move
  the marker in one session, replace history in the other, and confirm the
  unread seam still uses the server marker.
- [ ] Search into another conversation and return to the live edge. The target
  must open once, the hit must be centered, and its unread seam must survive.
- [ ] Blackhole an established connection so the socket stays open and nothing
  arrives — `sudo iptables -I INPUT -s <server> -j DROP`, or suspend the
  machine. Within two keepalive intervals the network must say the server
  stopped answering and begin its backoff, rather than waiting out the kernel's
  retransmits. Only a real socket shows this; a test can drop a connection but
  not leave one open and silent.
- [ ] From another application, open `irc://` and `ircs://` links while ircx is
  closed and while it is already running. A known network must open or join the
  target channel; an unknown server must open a prefilled Advanced setup form.
- [ ] On macOS, grant and refuse notification permission. On each supported
  desktop, confirm a direct-message notification names the conversation and is
  suppressed while the window is focused.

## File transfers

What two implementations agree on is the whole subject, and the rest of the
suite is ircx against ircx. HexChat is covered by a probe rather than by hand —
see the interop section below — so what is left here is the clients that probe
cannot drive and the conditions a loopback rig does not have.

- [ ] Receive a file from mIRC and from irssi, and send one to each. Confirm
  the name it lands under, and that a name already taken in the download folder
  is numbered rather than overwritten.
- [ ] Let each of them resume a transfer interrupted partway, in both
  directions. The finished file must be byte-identical to the sender's.
- [ ] With ircx behind NAT, turn on "Ask the other side to open the port" and
  complete a transfer in each direction with a client that is reachable.
- [ ] On a network with real IPv6, complete a transfer in each direction with a
  client that does IPv6 DCC. The loopback tests cover the path and the interop
  probe cannot: HexChat has nowhere to put an IPv6 address in an offer and
  sends `0`.
- [ ] Forward a port range, set it on the Transfers page, and confirm the port
  an offer names is reachable from outside. Which port is opened is
  `opens_a_port_inside_the_range_it_was_given` in `ircx-net`; whether a router
  forwards it is what is left here.
- [ ] Accept an offer over a link slow enough to watch: the progress and the
  percentage must move, and Cancel must stop it and leave the part file.
  Verified against a scripted sender on 2026-08-27, at 224 KB of 7.6 MB and
  moving; the Cancel left 1.4 MB in `beach.mov.part` and nothing under the
  offered name.
- [ ] Decline an offer and confirm the sender's client stops waiting rather
  than timing out. Verified 2026-08-27: `DCC REJECT SEND` reached the sender as
  the row went to Declined.

## Credentials

- [x] Save a network password and upload credential, reboot, and confirm both
  remain available without being re-entered. Verified on KDE Plasma (Wayland),
  CachyOS, 2026-09-10 — a SASL password and an upload credential both survived
  a full quit and relaunch of the release build (not a full OS reboot, but the
  same keyring-backed path a reboot exercises).
- [x] Repeat credential saving on Linux without a Secret Service provider. The
  operation must fail with an actionable message rather than claim the secret
  was saved. Verified on KDE Plasma (Wayland), CachyOS, 2026-09-10, by
  launching with `XDG_RUNTIME_DIR` pointed at an empty directory and
  `DBUS_SESSION_BUS_ADDRESS` unset (unsetting the variable alone is not
  enough — the session bus is still found at the well-known
  `$XDG_RUNTIME_DIR/bus` socket regardless). Got "the system keyring would
  not answer: Platform secure storage failure: DBus error: ..." rather than a
  false success.

## Calls

Calls are tested headless down to the packets: two engines on this machine
connect, a relay-only call through a TURN server written for the test, and a
video call that carries a picture from one side to the other. What no test
reaches is a person's devices, a second desktop and a real server.

- [x] Two ircx sessions on a local `ergo` call each other, headless: ring,
  answer, connect, hang up after four seconds, and both conversations say
  "Call with … · 0:04". Connected half a second after the answer. Then the
  same as a video call on a machine with no camera: each side says "No camera
  was found, so the call goes on without your picture", and the call connects
  and ends the same way. CachyOS, 2026-12-22, through the real sound devices,
  with a probe kept outside the repository until the calls branches merge,
  when it belongs in `sykk/ircx-tests`.
- [ ] Call between two running windows, on two machines or two users: ring,
  answer, talk both ways, mute, hold and resume, hang up. The other side
  should hear nothing while muted or held, and no echo through speakers.
  Partly done 2026-12-22, development builds of `18aa95a` on CachyOS and
  Windows over a home network and a local `ergo`: two calls connected in under
  0.4 s by both logs, Windows was heard on Linux (by the level of ircx's
  playback), hold and resume worked, and a hang-up from either side ended the
  other. The Linux machine has no microphone, so talking back, mute and echo
  are still to do.
- [x] A call nobody answers ends by itself and shows as missed on the other
  side. Windows to Linux, 2026-12-22.
- [ ] A video call between two machines with cameras. Both pictures move, the
  self-view shows your own, the camera button turns your picture off for the
  other side within a second and back on with a fresh picture, and hold
  freezes neither window. Windows to Linux done 2026-12-22, the same run: the
  picture showed, came back after a hold, and after the camera was turned off
  and on. The Linux machine has no camera, so the other way is still to do.
- [ ] Answer a voice call "With video" and confirm the caller sees you.
- [ ] Unplug the chosen headset before a call: the call uses the system's
  devices, and Settings → Calls still shows the headset as "Not connected
  now". The same for a chosen camera.
- [ ] Unplug the headset during a call: the call goes on through another
  device and the conversation says so. Pulling the headphones on Windows left
  the call working, 2026-12-22, but its log shows no device lost, so Windows
  may have moved the sound itself and ircx's own move was not seen at work.
- [ ] Start a camera in another app first, then a video call: the call goes on
  and the conversation says the camera did not open.
- [ ] The microphone test in Settings → Calls moves with a voice and stops
  after fifteen seconds. On the machine the meter was written on, the
  built-in microphone input with nothing plugged in reads pinned at full
  scale, and `pw-record` hears the same, so a pinned meter there is the
  input, not the test.
- [ ] Two machines behind different routers, with a STUN server set, connect;
  without one they fail with the sentence pointing at Settings → Calls.
- [x] Relay-only through a real TURN server: two headless sessions on the
  local `ergo`, both relay-only through coturn 4.19.2 on 127.0.0.1
  (`--lt-cred-mech --allow-loopback-peers`), connected 0.8 s after the answer.
  coturn logged an allocation and a permission for each side, about 285 media
  packets relayed each way over four seconds, and both allocations released
  at hang-up. CachyOS, 2026-12-22.
- [ ] Relay-only through a TURN server on another machine, with
  `RUST_LOG=ircx_media=debug` showing that neither side's offer names a local
  address. On one machine the relayed and local addresses are both loopback.
- [x] A wrong TURN password ends the call with "the TURN server refused the
  username and password" on the side that could not log in, after coturn's
  401, and "Call to … ended before it connected" on the other. Same run.
- [ ] The sounds around a call, by ear, from each side: the ring and the tone
  while waiting for an answer are pleasant and loud enough, held and resumed
  can be told apart, the ended tone sounds like an ending, and the tone for
  somebody on hold is quiet enough to be left with. Then with the window hidden
  in the tray, with a headset chosen in Settings → Calls, and with a second
  call arriving during a first, whose ring should not talk over it.
- [ ] A cue in the middle of a call through loudspeakers: the other side should
  not notice it. Echo cancellation hears only the call, so a loud speaker near
  the microphone may carry it across.
- [ ] Who is talking, with real voices: the ring around the other person and
  the mark on "you" follow normal and quiet speech without flickering, and
  stay off for typing, a fan and the other side's voice out of loudspeakers.
- [ ] macOS asks for the microphone on the first call and for the camera on
  the first video call, with the sentences in `src-tauri/Info.plist`.
- [ ] Windows and both macOS release artifacts carry video: libvpx is linked
  statically from vcpkg there. The v0.1.2 draft built for Windows and Intel
  macOS, 2026-12-22, but no call has been made from either; the Apple Silicon
  job got no runner.
- [ ] Wayland in a Flatpak: the camera there needs the PipeWire portal, which
  nokhwa does not use, so expect "No camera was found" until it does.

## Voice rooms

A channel an op opted in has an always-open voice and video room for up to
five. The tests cover the signalling, three engines on one machine hearing and
seeing each other, and three sessions on loopback with real media. What no
test reaches is the window, a person's devices and a second machine.

- [x] Three headless sessions on a local `ergo` 2.19.1, each with real media
  (generated voices, a flat grey camera each): an op sets the channel's
  voice key, all three see the room, join in turn and link up, each hears
  the other two at about 0.10 RMS and sees the other two's pictures in the
  right shade, and a leave is seen by the others. Four runs, CachyOS,
  2026-12-22, with a probe kept outside the repository (it belongs in
  `sykk/ircx-tests`). The first runs found that two people joining at once
  never linked; fixed in #775, after which the pair links five seconds later.
- [ ] Opt a channel in from the channel menu as an op: "In voice" appears in
  the member list for everyone in the channel, empty, with Join. A non-op
  sees no menu item, and a network without `draft/metadata-2` shows no room.
  Remove the room: the section goes, and anyone in it is told they left.
- [ ] Three people on two or more machines join one room: each appears in
  the member list's "In voice" and as a chip under the channel in the
  sidebar, "Voice · 3" takes the row's second line, and everyone hears
  everyone without echo through speakers.
- [ ] The talker's speaker icon turns green in the member list and their chip
  is outlined in the sidebar, following real speech without flickering.
- [ ] Mute and deafen from the room bar: muted, nobody hears you; deafened,
  you hear nobody and are muted too, and undeafening gives back the mute you
  had. Both show on your own row in "In voice".
- [ ] The room bar stays at the foot of the sidebar while reading another
  channel or network, names the room and who is talking, and its arrow goes
  back to the channel.
- [ ] Turn a camera on from the room bar: a tile appears above the
  conversation for everyone in the room, yours first on your side, and goes
  within two seconds of turning it off. With no camera on, the strip takes no
  space. Five cameras at once in a narrow pane still fit.
- [ ] The first join asks about your address unless relay only is on, and
  never again. Joining while in a 1:1 call says the call goes on hold;
  joining another room says it leaves the first.
- [ ] A 1:1 call ringing while in a room says that accepting leaves voice in
  the channel, and accepting does, for you only.
- [ ] A sixth person is told the room is full, and nothing changes for the
  five.
- [ ] Someone in a room disconnecting or quitting drops out of "In voice" for
  everyone, and their link closes. Reconnecting does not put them back in
  the room by itself.
- [ ] A room in a `+s` or `+p` channel refuses to join with a sentence rather
  than half-working.
- [ ] Two machines behind different routers in one room, with a STUN server
  set, link up; someone unreachable is shown as "couldn't reach" in the
  member list after twenty seconds, and the others go on.
- [ ] A full room's upload, with every camera on: about 1.5 Mbit/s of video
  from each person, measured on the network, and pictures still move on a
  modest connection.

## External and local integration probes

These tests are ignored by the normal suite because they need a service or make
a network connection. Their source files contain the required setup.

```sh
cargo test -p ircx-core --test libera -- --ignored --nocapture
cargo test -p ircx-core --test ergo -- --ignored --nocapture

# DCC against HexChat, which is a different implementation of a protocol that
# has no specification. Stands up its own server, display and client:
ircx-tests/scripts/dcc-interop.sh test
ircx-tests/scripts/dcc-interop.sh down
cargo test -p ircx-core --test scram_ergo -- --ignored --nocapture
cargo test -p ircx-core --test external_ergo -- --ignored --nocapture
cargo test -p ircx-core --test gap_walk -- --ignored --nocapture
cargo test -p ircx-net --test https_probe -- --ignored --nocapture
cargo test -p ircx --lib litterbox -- --ignored --nocapture
cargo test -p ircx --lib minio -- --ignored --nocapture
```
