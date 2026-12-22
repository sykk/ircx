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
      member("walker"),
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
      capsEnabled: ["message-tags", "echo-message", "server-time", "chathistory"],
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
  const picture = (own, width, height, tick) => {
    const cw = width >> 1;
    const ch = height >> 1;
    const bytes = new Uint8Array(5 + width * height + 2 * cw * ch);
    bytes[0] = own ? 1 : 0;
    bytes[1] = width >> 8;
    bytes[2] = width & 255;
    bytes[3] = height >> 8;
    bytes[4] = height & 255;
    for (let row = 0; row < height; row++)
      for (let column = 0; column < width; column++)
        bytes[5 + row * width + column] = 40 + ((column + tick * 4) % 160);
    const u = 5 + width * height;
    for (let at = 0; at < cw * ch; at++) {
      const band = Math.floor(((at % cw) + tick * 2) / 40) % 2;
      bytes[u + at] = own ? 90 : band ? 160 : 100;
      bytes[u + cw * ch + at] = own ? 170 : band ? 100 : 150;
    }
    return bytes.buffer;
  };
  const watching = {};

  const drafts = {};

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
    watch_call_video: ({ onPicture }) => {
      const watcher = onPicture.id;
      let index = 0;
      watching[watcher] = setInterval(() => {
        const send = window["_" + onPicture.id];
        if (!send) return;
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
