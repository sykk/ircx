import type { ChatMessage, MessageKind } from "@/types";

/** The conversation the appearance preview is set in. */

const PREVIEW_NETWORK = "ircx";
export const PREVIEW_TARGET = "#ircd-dev";
export const PREVIEW_TOPIC = "ircd development";

/** Who is in the channel. */
export const PREVIEW_MEMBERS: readonly string[] = [
  "alex",
  "mira",
  "sam",
  "ircx",
  "volt",
  "zane",
  "kiwi",
  "nova",
  "quill",
  "byte",
  "luna",
  "opal",
];

/** The reader, so the preview can show a line that names them. */
export const PREVIEW_OWN_NICK = "sam";

/** The message the unread line is drawn above, where a page asks for one. */
export const PREVIEW_UNREAD = "preview-5";

interface Line {
  /** Local wall clock, `HH:MM:SS`. */
  at: string;
  nick: string;
  text: string;
  kind?: MessageKind;
  user?: string;
  host?: string;
}

const SCRIPT: readonly Line[] = [
  { at: "10:22:14", nick: "alex", text: "shipped the new build" },
  {
    at: "10:22:41",
    nick: "alex",
    text: "the \x02/who\x02 and \x02/list\x02 lag is \x0309gone\x0f",
  },
  { at: "10:23:08", nick: "mira", text: "tries it on staging", kind: "action" },
  { at: "10:24:02", nick: "sam", text: "mira: was that the cache change?" },
  { at: "10:24:37", nick: "mira", text: "sam: mostly — the rest was the parser" },
  { at: "10:31:19", nick: "alex", text: "[sasl] EXTERNAL still wants a real certificate" },
  { at: "10:32:05", nick: "sam", text: "a staging cert works, the live one does not" },
  { at: "10:34:12", nick: "mira", text: "set +n", kind: "mode" },
  { at: "10:36:50", nick: "opal", text: "joined", kind: "join", user: "opal", host: "example.org" },
];

/** The script as messages, dated today. */
export function previewMessages(now: Date = new Date()): ChatMessage[] {
  return SCRIPT.map(({ at, nick, text, kind, user, host }, index) => ({
    id: `preview-${index}`,
    idIsLocal: true,
    via: null,
    network: PREVIEW_NETWORK,
    target: PREVIEW_TARGET,
    kind: kind ?? "privmsg",
    sender: {
      nick,
      user: user ?? null,
      host: host ?? null,
      account: null,
      isSelf: nick === PREVIEW_OWN_NICK,
    },
    timestamp: stamp(now, at),
    timestampIsLocal: false,
    text,
    tags: [],
    replyTo: null,
    batch: null,
    delivery: { state: "delivered" },
    attachments: [],
    encryption: "plaintext",
    raw: "",
    source: "live",
  }));
}

/** `HH:MM:SS` today, as the RFC 3339 UTC a message carries. */
function stamp(now: Date, at: string): string {
  const [hours = 0, minutes = 0, seconds = 0] = at.split(":").map(Number);
  return new Date(
    now.getFullYear(),
    now.getMonth(),
    now.getDate(),
    hours,
    minutes,
    seconds,
  ).toISOString();
}
