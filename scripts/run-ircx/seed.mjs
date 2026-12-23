// A fake backend for the driver, as a script the page runs before the app.
//
// `vite.browser.config.mjs` rejects every `invoke`, which is what the shell and
// the sheets that need nothing from Rust should be walked against. This answers
// instead, so the timeline, the composer, the panes, the roster and the sheets
// that read something all draw. Everything below is fixed: two channels, a
// query, a long channel with a middle to park in, and a few members.
//
// Things to know before adding a handler:
//
//   - Key it off the *Rust* parameter names. `submit_input` takes `input`, not
//     `text`. A wrong name throws inside the stub and reads like a frontend bug.
//   - Tauri's own plugin commands arrive as `plugin:<name>|<command>`, and `listen` has to
//     answer with a number or nothing subscribes.
//   - Answer with states the backend can actually produce.
//   - No backticks past this line, comments included: the seed is one template
//     literal, so one ends it and Vite reports a parse error in this file
//     rather than anything about the seed.
//
// Anything with no handler rejects by name, so a walk that reaches past what is
// here says so rather than failing silently.
export const SEED = `
(() => {
  const now = Date.parse("2026-08-01T12:00:00Z");
  const at = (seconds) => new Date(now + seconds * 1000).toISOString();
  const NICKS = ["sable", "marrow", "nyx", "kade", "cinder", "vex"];

  let minted = 0;
  const message = (target, nick, text, offset) => ({
    id: "m" + ++minted,
    idIsLocal: false,
    network: "net1",
    target,
    kind: "privmsg",
    sender: { nick, user: nick, host: "example.net", account: null, isSelf: nick === "walker" },
    timestamp: at(offset),
    timestampIsLocal: false,
    text,
    tags: [],
    replyTo: null,
    batch: null,
    delivery: { state: "delivered" },
    reactions: [],
    attachments: [],
    encryption: "plaintext",
    raw: "",
    source: "live",
    redactedBy: null,
  });

  // Stands in for what the previewer returns, which is a PNG. Any bytes the
  // window can draw answer the only question the walk asks of it, which is
  // where the peek lands and what it covers. The hashes are percent-encoded
  // because a raw one ends the data URI.
  const PREVIEW =
    "data:image/svg+xml;utf8," +
    "<svg xmlns='http://www.w3.org/2000/svg' width='900' height='600'>" +
    "<rect width='900' height='600' fill='%23223344'/>" +
    "<circle cx='450' cy='300' r='210' fill='%23e0a0c0'/>" +
    "<text x='450' y='318' font-size='60' text-anchor='middle' fill='%23ffffff'>preview</text>" +
    "</svg>";

  const attached = (target, nick, offset) => ({
    ...message(target, nick, "https://files.example/burp-req.png", offset),
    attachments: [{
      url: "https://files.example/burp-req.png",
      filename: "burp-req.png",
      mime: "image/png",
      sizeBytes: 1153433n,
      preview: null,
    }],
  });

  // On the real clock rather than the seed's, because the people-first roster
  // lists only who spoke or joined in the last hour.
  const ago = (minutes) => new Date(Date.now() - minutes * 60000).toISOString();
  const recent = (nick, text, minutes, extra) => ({
    ...message("#people", nick, text, 0),
    timestamp: ago(minutes),
    ...extra,
  });
  const asked = recent("walker", "who has the release notes?", 9);
  const history = {
    "#people": [
      recent("orbit", "", 50, { kind: "join" }),
      recent("tilde", "-Syu went fine here", 40),
      recent("lumen", "", 26, { kind: "join" }),
      asked,
      recent("ferro", "the borrow checker was right, again", 14),
      recent("kade", "walker: can you look at the pane branch?", 6),
      recent("sable", "they are in the wiki", 3, { replyTo: asked.id }),
      recent("gnu_kat", "", 2, { kind: "join" }),
      recent("marrow", "pushed the roster fix", 1),
    ],
    "#ircx": [
      message("#ircx", "sable", "morning", 0),
      message("#ircx", "marrow", "sable: did the pane branch land?", 30),
      message("#ircx", "sable", "marrow: yes, closes from the header now", 60),
      message("#ircx", "nyx", "[topic] release notes", 90),
      attached("#ircx", "nyx", 105),
      message("#ircx", "kade", "i can take those", 120),
      message("#ircx", "walker", "i'll review them", 150),
      message("#ircx", "marrow", "walker: thanks", 180),
    ],
    "#rust": [
      message("#rust", "cinder", "anyone seen the borrow checker error on main?", 0),
      message("#rust", "vex", "cinder: which one", 40),
    ],
    // Long enough to have a middle, which is what parking in history needs.
    "#long": Array.from({ length: 300 }, (_, i) =>
      message("#long", NICKS[i % NICKS.length], "line " + i + " of the backlog", i * 20),
    ),
    // An archive of nothing but presence, which the digest folds into about one
    // row however much of it is read back. A pane with nothing to scroll never
    // asks for the next page, so this is the channel that only reaches the end
    // of its history if the reader goes on asking unprompted — #331.
    // Inside one RUN_MS window on purpose, so the whole archive is a single
    // digest row rather than one per five minutes. That is what a netsplit
    // looks like, and it is the shape that leaves a pane with nothing to
    // scroll however many pages it reads.
    "#split": Array.from({ length: 1200 }, (_, i) => ({
      ...message("#split", "crowd" + i, "*.net *.split", i * 0.05),
      kind: "quit",
    })),
    // One person talking for long enough that the block is taller than the
    // pane, which is the only shape that draws the sticky author band: the
    // band appears when a block's head has gone past the top and the rest of
    // it has not. Two chips in the middle of it, adjacent, because what the
    // band does to a control underneath is the question and "the pointer fell
    // between two chips" is the other answer it has to be told apart from.
    "#band": Array.from({ length: 60 }, (_, i) => ({
      ...message("#band", "sable", "line " + i + " of one person talking", i * 3),
      reactions:
        i === 30
          ? [
              { emoji: "\u{1F44D}", nicks: ["marrow"] },
              { emoji: "\u{1F389}", nicks: ["nyx", "kade"] },
            ]
          : [],
    })),
    sable: [
      message("sable", "sable", "got a minute?", 0),
      message("sable", "walker", "sure", 20),
    ],
  };

  const member = (nick, prefixes = [], away = null) => ({
    nick,
    account: null,
    prefixes,
    away,
  });
  const members = {
    // A voiced member, an away member and a nick long enough to reach the
    // roster's ceiling, because the column's width is arithmetic off these.
    "#ircx": [
      member("sable", ["@"]),
      member("marrow", ["+"]),
      member("nyx"),
      member("kade", [], "back later"),
      // ?op=1 makes the reader an op here, for the channel's op-only actions.
      member("walker", new URLSearchParams(location.search).get("op") === "1" ? ["@"] : []),
      member("wallabywombat"),
    ],
    "#rust": [member("cinder", ["@"]), member("vex"), member("walker")],
    // Enough of everyone for the people-first roster to have each section.
    "#people": [
      member("sable", ["@"]),
      member("bitwise", ["@"]),
      member("kip", ["@"], "lunch"),
      member("ChanServ", ["@"]),
      member("marrow", ["+"]),
      member("ferro", ["+"]),
      member("kade"),
      member("tilde"),
      member("lumen"),
      member("orbit"),
      member("gnu_kat"),
      member("walker"),
      member("idle_one", [], "gone"),
      ...Array.from({ length: 40 }, (_, i) => member("lurker" + i)),
    ],
    "#long": NICKS.map((nick) => member(nick)),
    "#band": [member("sable"), member("marrow"), member("nyx"), member("kade"), member("walker")],
  };

  const channel = (name, unread, topic) => ({
    network: "net1",
    name,
    topic: topic === undefined ? null : { text: topic, setBy: "sable", setAt: at(-3600) },
    modes: "+nt",
    joined: true,
    memberCount: (members[name] ?? []).length,
    unread,
    highlights: 0,
    muted: false,
  });

  const snapshot = {
    networks: [{
      id: "net1",
      name: "ergo",
      host: "127.0.0.1",
      port: 6667,
      tls: false,
      status: { state: "connected" },
      configuredNick: "walker",
      currentNick: "walker",
      sasl: { state: "authenticated", detail: { account: "walker", refused: null } },
      capsEnabled: ["message-tags", "echo-message", "server-time", "chathistory", "draft/metadata-2"],
      lagMs: 12,
    }],
    channels: [
      channel("#ircx", 0, "the client"),
      channel("#rust", 2),
      channel("#long", 0),
      channel("#split", 0),
      channel("#band", 0),
      channel("#people", 0, "people first"),
    ],
    queries: [{ network: "net1", nick: "sable", account: "sable", unread: 0, online: true, muted: false }],
    drafts: [],
    // What the archive would answer: the newest thing said in each.
    lastLines: Object.values(history)
      .map((lines) =>
        [...lines].reverse().find((m) => ["privmsg", "notice", "action"].includes(m.kind)),
      )
      .filter((line) => line !== undefined),
  };

  // \`&video=1\` makes it a video call, its pictures a moving test pattern.
  const videoCall = new URLSearchParams(location.search).get("video") === "1";
  // \`&trust=unverified\`, \`verified\` or \`keyChanged\` gives the other end's key.
  const trust = new URLSearchParams(location.search).get("trust");
  const code = trust ? "04213 77920 51836 09472" : null;
  const call = (network, peer, direction, state) => ({
    id: "call-" + peer,
    network,
    peer,
    direction,
    media: videoCall ? "audioVideo" : "audio",
    state,
    ended: null,
    answered: state === "connecting" || state === "active" || state === "onHold",
    started: new Date().toISOString(),
    // Four minutes and twelve seconds in, for a clock that reads as one.
    connected:
      state === "active" || state === "onHold"
        ? new Date(Date.now() - 252000).toISOString()
        : null,
    muted: false,
    camera: videoCall,
    peerHeld: false,
    // \`&speaking=me\`, \`them\` or \`both\` has somebody talking.
    speaking: ["me", "both"].includes(new URLSearchParams(location.search).get("speaking")),
    peerSpeaking: ["them", "both"].includes(new URLSearchParams(location.search).get("speaking")),
    trust,
    code,
  });
  const callState = new URLSearchParams(location.search).get("call");
  // And ?missed=1 one sable rang and nobody answered, newer than anything
  // said there, which is what the sidebar's call line is for.
  const missed = new URLSearchParams(location.search).get("missed") === "1";
  const calls = callState
    ? [call("net1", "sable", callState === "incoming" ? "incoming" : "outgoing", callState)]
    : missed
      ? [{ ...call("net1", "sable", "incoming", "ended"), ended: "noAnswer" }]
      : [];

  const roomShown = new URLSearchParams(location.search).get("room");
  const joined = roomShown === "joined";
  // ?server=askingBot|connecting|waitingForKey|encrypted|listening|guest shows
  // the room as a LiveKit server carries it.
  const serverShown = new URLSearchParams(location.search).get("server");
  const server =
    joined && serverShown
      ? {
          stage: ["listening", "guest"].includes(serverShown) ? "encrypted" : serverShown,
          mayTalk: serverShown !== "listening",
          guest: serverShown === "guest",
        }
      : null;
  const voiceRooms = roomShown
    ? [
        {
          network: "net1",
          channel: "#people",
          people: [
            {
              nick: "sable",
              link: "connected",
              speaking: false,
              video: joined ? "l1" : null,
              trust,
              code,
              guest: false,
            },
            {
              nick: "marrow",
              link: "connected",
              speaking: true,
              video: joined ? "l2" : null,
              trust: trust ? "verified" : null,
              code,
              guest: false,
            },
            {
              nick: "kade",
              link: joined ? "connecting" : "none",
              speaking: false,
              video: joined ? "l3" : null,
              trust: null,
              code: null,
              guest: server !== null,
            },
          ],
          joined,
          muted: false,
          deafened: false,
          camera: new URLSearchParams(location.search).get("camera") === "1",
          server,
        },
      ]
    : [];

  // A headset chosen once and since unplugged, to show how the page keeps it.
  let callSettings = {
    stun: null,
    turn: null,
    relayOnly: false,
    input: "alsa:sysdefault:CARD=Headset",
    output: null,
    camera: null,
    sounds: true,
  };

  // One I420 picture as the channel carries it: whose camera, the size, then
  // the planes. Bars that drift, so a frozen picture shows as one.
  const picture = (own, width, height, tick, from = "", shade = 0) => {
    const cw = width >> 1;
    const ch = height >> 1;
    const named = new TextEncoder().encode(from);
    const head = 6 + named.length;
    const bytes = new Uint8Array(head + width * height + 2 * cw * ch);
    bytes[0] = own ? 1 : 0;
    bytes[1] = width >> 8;
    bytes[2] = width & 255;
    bytes[3] = height >> 8;
    bytes[4] = height & 255;
    bytes[5] = named.length;
    bytes.set(named, 6);
    for (let row = 0; row < height; row++)
      for (let column = 0; column < width; column++)
        bytes[head + row * width + column] = 40 + shade + ((column + tick * 4) % (160 - shade));
    const u = head + width * height;
    for (let at = 0; at < cw * ch; at++) {
      const band = Math.floor(((at % cw) + tick * 2) / 40) % 2;
      bytes[u + at] = own ? 90 : band ? 160 : 100;
      bytes[u + cw * ch + at] = own ? 170 : band ? 100 : 150;
    }
    return bytes.buffer;
  };
  const watching = {};

  const drafts = {};

  // ?scene=boards swaps in the people, rooms and lines of the design canvas's
  // chosen boards, so the window and a board can be laid side by side. Its
  // calls are with kip: ?call and ?video work as above, and ?missed=1 is
  // one from sable.
  const params = new URLSearchParams(location.search);
  if (params.get("scene") === "boards") {
    const line = (network, target, nick, text, minutes, extra) => ({
      ...message(target, nick, text, 0),
      network,
      timestamp: ago(minutes),
      sender: { nick, user: nick, host: "example.net", account: null, isSelf: nick.startsWith("wren") },
      ...extra,
    });
    const asked = line("libera", "#ircx", "wren", "is the roster fix in yet?", 15);
    const lines = {
      libera: {
        "#ircx": [
          line("libera", "#ircx", "gnu_kat", "", 48, { kind: "join" }),
          line("libera", "#ircx", "jolt", "does the backoff survive a suspend?", 31),
          line("libera", "#ircx", "orbit", "", 26, { kind: "join" }),
          asked,
          line("libera", "#ircx", "phrack", "the backoff resets when the socket closes cleanly", 14),
          line("libera", "#ircx", "lumen", "", 12, { kind: "join" }),
          line("libera", "#ircx", "pwn-300", "that would explain my logs", 9),
          line("libera", "#ircx", "marrow", "i'll write a test for it", 6),
          line("libera", "#ircx", "kade", "wren: can you look at the pane branch?", 2),
          line("libera", "#ircx", "sable", "pushed the roster fix, can someone test on wayland?", 1, { replyTo: asked.id }),
        ],
        "#linux": [line("libera", "#linux", "kade", "wren do you still have the nvidia notes?", 4)],
        "#rust": [line("libera", "#rust", "ferro", "the borrow checker was right, again", 12)],
        "#archlinux": [line("libera", "#archlinux", "tilde", "-Syu went fine here", 65)],
        "##chat": [line("libera", "##chat", "rzz", "anyone watching the match", 3)],
        kip: [
          line("libera", "kip", "kip", "did you push the fix?", 13),
          line("libera", "kip", "wren", "yes, on the review branch", 12),
          line("libera", "kip", "wren", "the DCC message was wrong too", 12),
          line("libera", "kip", "kip", "quicker to show you, calling", 5),
          line("libera", "kip", "kip", "see, the backoff never resets", 2),
        ],
        sable: [line("libera", "sable", "sable", "can you look at the draft?", 1440)],
      },
      ergo: {
        "#dev": [
          line("ergo", "#dev", "delta9", "merged the sts policy cache, should cut a reconnect or two", 31),
          line("ergo", "#dev", "ci-bot", "build #481 failed: test_reconnect_backoff (3 of 412)", 9),
          line("ergo", "#dev", "bitwise", "wren_ ci is red on main", 8),
        ],
        "#bots": [line("ergo", "#bots", "ci-bot", "build #482 passed", 1)],
      },
      oftc: { "#debian-next": [line("oftc", "#debian-next", "tilde", "freeze starts monday", 120)] },
      rizon: { "#news": [line("rizon", "#news", "kade", "wren look at this", 30)] },
    };
    for (const key of Object.keys(history)) delete history[key];
    for (const rooms of Object.values(lines)) Object.assign(history, rooms);

    const crowd = (count, away) =>
      Array.from({ length: count }, (_, i) => member((away ? "idle" : "lurker") + i, [], away ? "gone" : null));
    const talking = ["kade", "pwn-300", "jolt", "lumen", "orbit", "gnu_kat", "wren"];
    for (const key of Object.keys(members)) delete members[key];
    members["#ircx"] = [
      member("sable", ["@"]), member("bitwise", ["@"]), member("kip", ["@"], "lunch"), member("ChanServ", ["@"]),
      member("marrow", ["%"]), member("phrack", ["+"]), member("ferro", ["+"]), member("tilde", ["+"]),
      ...talking.map((nick) => member(nick)), ...crowd(190 - talking.length, false), ...crowd(14, true),
    ];
    members["#dev"] = [
      member("bitwise", ["@"]), member("wren_", ["@"]), member("ci-bot", ["+"]),
      member("delta9"), member("ferro"), member("kade"), member("tilde"),
    ];

    const net = (id, name, host, lagMs, extra) => ({
      ...snapshot.networks[0], id, name, host, port: 6697, tls: true,
      configuredNick: "wren", currentNick: "wren", lagMs, ...extra,
    });
    const room = (network, name, unread, highlights, extra) => ({
      ...channel(name, unread), network, highlights, ...extra,
    });
    snapshot.networks = [
      net("libera", "Libera.Chat", "irc.libera.chat", 42),
      net("ergo", "Ergo (local)", "ergo.local", 1, { currentNick: "wren_" }),
      net("oftc", "OFTC", "irc.oftc.net", null, { status: { state: "disconnected" }, currentNick: null, capsEnabled: [] }),
      net("rizon", "Rizon", "irc.rizon.net", 61),
    ];
    snapshot.channels = [
      room("libera", "#ircx", 0, 0), room("libera", "#linux", 9, 2), room("libera", "#rust", 142, 0),
      room("libera", "#archlinux", 0, 0), room("libera", "##chat", 0, 0, { muted: true }),
      room("ergo", "#dev", 3, 1), room("ergo", "#bots", 17, 0),
      room("oftc", "#debian-next", 0, 0, { joined: false }), room("rizon", "#news", 12, 4),
    ];
    const talk = (nick, unread, online) => ({ network: "libera", nick, account: nick, unread, online, muted: false });
    snapshot.queries = [talk("kip", callState ? 0 : 3, true), talk("sable", 0, missed)];
    snapshot.drafts = missed ? [] : [{ network: "libera", target: "sable" }];
    if (!missed) drafts.sable = "ok I'll look at it tomorrow";
    snapshot.lastLines = Object.values(history).map((said) => said.findLast((m) => m.kind === "privmsg"));

    calls.length = 0;
    if (callState) {
      const peer = callState === "incoming" ? "sable" : "kip";
      calls.push({
        ...call("libera", peer, callState === "incoming" ? "incoming" : "outgoing", callState),
        ...(callState === "active" || callState === "onHold"
          ? { connected: new Date(Date.now() - 312000).toISOString() }
          : {}),
        camera: false,
      });
    }
    if (params.get("second") === "1") calls.push(call("libera", "kip", "outgoing", "active"));
    if (missed) calls.push({ ...call("libera", "sable", "incoming", "ended"), ended: "noAnswer", started: ago(20) });
  }

  const handlers = {
    get_snapshot: () => snapshot,
    list_network_configs: () => [],
    // A certificate the walk never has to hold: the fingerprint is what the
    // form draws, and reading a real PEM is a test in ircx-net rather than this.
    certificate_fingerprint: ({ path }) =>
      path.endsWith(".pem")
        ? "4c2c2e3f8b8a5d6e7f0a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60"
        : Promise.reject(path + " holds no certificate, so there is nothing to present"),
    list_members: ({ channel }) => members[channel] ?? [],
    // Nothing here offers or accepts a file, so the list is empty — but it has
    // to answer: the window reads it while it is starting.
    list_transfers: () => [],
    // \`?call=<state>\` starts the window with a call with sable in that state,
    // so each of the call panel's faces can be walked without a second client.
    list_calls: () => calls,
    // \`?room=1\` gives #people a voice room with three in it, and
    // \`?room=joined\` puts the reader in it too.
    list_voice_rooms: () => voiceRooms,
    set_channel_voice: () => null,
    join_voice_room: () => null,
    leave_voice_room: () => null,
    set_room_muted: () => null,
    set_room_deafened: () => null,
    set_room_camera: () => null,
    start_call: ({ network, nick }) => call(network, nick, "outgoing", "calling"),
    accept_call: () => null,
    decline_call: () => null,
    hang_up: () => null,
    hold_call: () => null,
    set_call_muted: () => null,
    set_call_camera: () => null,
    list_cameras: () => [{ id: "0", name: "Integrated Camera" }],
    // A voice that rises and falls, so the meter can be watched moving.
    test_microphone: ({ onLevel }) => {
      clearInterval(watching.microphone);
      let index = 0;
      watching.microphone = setInterval(() => {
        const send = window["_" + onLevel.id];
        if (send) send({ index: index, message: Math.abs(Math.sin(index / 6)) * 0.7 });
        index += 1;
      }, 40);
      return null;
    },
    stop_microphone_test: () => {
      clearInterval(watching.microphone);
      return null;
    },
    // A voice room's pictures go by its channel: one from each person whose
    // link carries video, told apart by shade.
    watch_call_video: ({ id, onPicture }) => {
      const watcher = onPicture.id;
      let index = 0;
      const room = voiceRooms.find((one) => one.channel === id);
      watching[watcher] = setInterval(() => {
        const send = window["_" + onPicture.id];
        if (!send) return;
        if (room) {
          room.people.forEach((person, at) => {
            if (!person.video || person.nick === "kade") return;
            send({ index: index, message: picture(false, 640, 360, index, person.video, at * 40) });
            index += 1;
          });
          if (room.camera) {
            send({ index: index, message: picture(true, 640, 360, index) });
            index += 1;
          }
          return;
        }
        send({ index: index, message: picture(false, 640, 360, index) });
        index += 1;
        if (index % 3 === 0) {
          send({ index: index, message: picture(true, 640, 360, index) });
          index += 1;
        }
      }, 80);
      return watcher;
    },
    unwatch_call_video: ({ watcher }) => {
      clearInterval(watching[watcher]);
      return null;
    },
    call_settings: () => callSettings,
    verified_people: () => [{ network: "net1", networkName: "ergo", nick: "marrow" }],
    forget_verified: () => null,
    verify_call_peer: () => null,
    set_ring_rules: () => null,
    set_call_settings: ({ settings }) => {
      if (settings.stun !== null && !/^stun:./i.test(settings.stun))
        return Promise.reject('"' + settings.stun + '" is not a STUN server. It should start with stun:');
      callSettings = settings;
      return null;
    },
    list_audio_devices: () => ({
      inputs: [
        { id: "alsa:pipewire", name: "PipeWire Sound Server" },
        { id: "alsa:sysdefault:CARD=Generic_1", name: "HD-Audio Generic, ALC897 Analog" },
      ],
      outputs: [
        { id: "alsa:pipewire", name: "PipeWire Sound Server" },
        { id: "alsa:hdmi:CARD=Generic,DEV=1", name: "HD-Audio Generic, BenQ XL2420Z" },
      ],
    }),
    // Pages backwards the way the archive does. It used to answer nothing at
    // all to a request carrying "before", so no walk could reach a second page
    // and #331 — a pane that stops asking — could not be seen here.
    load_history: ({ req }) => {
      const all = history[req.target] ?? [];
      const found = req.before ? all.findIndex((m) => m.timestamp >= req.before) : -1;
      const to = req.before ? (found === -1 ? all.length : found) : all.length;
      return all.slice(Math.max(0, to - req.limit), to);
    },
    load_preview: ({ url }) => ({
      url,
      filename: "burp-req.png",
      mime: "image/png",
      sizeBytes: 1153433n,
      preview: { dataUri: PREVIEW, width: 900, height: 600 },
    }),
    get_draft: ({ target }) => drafts[target] ?? null,
    set_draft: ({ target, text }) => ((drafts[target] = text), null),
    mark_read: () => null,
    set_typing: () => null,

    archive_summary: () => ({
      messages: 12_480n,
      bytes: 3_145_728n,
      networkDays: 90,
      targetDays: null,
      targetOverride: false,
      removedOnLaunch: 0n,
    }),
    set_retention: () => null,
    export_archive: () => 12_480n,
    delete_archive: () => null,
    search_history: ({ req }) => {
      const needle = (req.query ?? "").toLowerCase();
      if (needle === "") return [];
      return Object.values(history)
        .flat()
        .filter((m) => m.text.toLowerCase().includes(needle))
        .slice(0, 20)
        .map((m) => ({ message: m, snippet: m.text }));
    },

    // Bookmarks and mutes joined the startup path after this seed was written:
    // loadSnapshot awaits them alongside the snapshot, so a missing handler
    // rejects the pair and the client comes up with no networks at all.
    // "end" rather than a page: the seed's history is the whole of what it has,
    // so there is nothing behind the archive for the server to be asked for.
    page_back: () => "end",
    list_bookmarks: () => [],
    set_bookmark: () => null,
    muted_conversations: () => [],
    set_muted: () => null,
    highlight_words: () => [],
    set_highlight_words: () => null,
    hushed_nicks: () => [],
    set_hushed_nicks: () => null,

    list_themes: () => [],
    submit_input: ({ target, input }) => {
      if (input.startsWith("/")) {
        const name = input.slice(1).split(" ")[0].toLowerCase();
        const known = ["join", "part", "me", "topic", "nick", "query", "react", "unreact"];
        return known.includes(name)
          ? { kind: "handled" }
          : { kind: "rejected", value: "ircx does not know the command /" + name + "." };
      }
      const sent = message(target, "walker", input, 1000 + minted);
      sent.delivery = { state: "sent" };
      (history[target] ??= []).push(sent);
      return { kind: "sent", value: sent };
    },
  };

  window.__TAURI_INTERNALS__ = {
    metadata: {
      currentWindow: { label: "main" },
      currentWebview: { label: "main" },
    },
    transformCallback: (callback) => {
      const id = Math.floor(Math.random() * 1e9);
      window["_" + id] = callback;
      return id;
    },
    invoke: (command, args) => {
      const bare = command.replace(/^plugin:[^|]*\\|/, "");
      if (bare === "listen" || bare === "unlisten") return Promise.resolve(0);
      const handler = handlers[bare];
      if (!handler) return Promise.reject("the seed has no handler for " + command);
      try {
        return Promise.resolve(handler(args ?? {}));
      } catch (reason) {
        return Promise.reject(String(reason));
      }
    },
  };
})();
`;
