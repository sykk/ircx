import type { ChatMessage, MessageKind } from "@/types";
import type { ClockFormat } from "@/lib/theme";
import { isHighlight, NO_HIGHLIGHT, type HighlightRule } from "@/store/selectors";
import type { Group } from "./groups";

/** Bounds a run of system messages. */
export const BUCKET_MS = 60 * 1000;

/** How long one person may go on before their run is broken and their name and
 * the time are stated again. */
export const RUN_MS = 5 * 60 * 1000;

/** One virtualised item. */
export type TimelineRow =
  | {
      kind: "block";
      id: string;
      messages: ChatMessage[];
      /** What this run belongs to, which is what colours its spine. */
      group: Group | null;
      /** First block of that group: the one that draws the name or the dismiss
       * chip, and the only one whose spine starts rather than continues. */
      opensGroup: boolean;
    }
  | { kind: "system"; id: string; messages: ChatMessage[] }
  | { kind: "date"; id: string; at: string }
  | { kind: "unread"; id: string; seam: Seam }
  /** Where what the server replayed begins, and where it gives way to what
   * this client heard said. */
  | { kind: "history"; id: string; opens: boolean }
  /** Where the window a search jump opened stops and the present resumes. */
  | { kind: "gap"; id: string };

/** Which lines failed together, and whether this is the one that says so. */
export interface FailureRun {
  /** Every message of the run, in the order they were said, shared by each
   * row of it — the notice retries all of them. */
  run: ChatMessage[];
  /** The last of the run, which is where the one notice goes. */
  last: boolean;
}

function failureReason(message: ChatMessage): string | null {
  return message.delivery.state === "failed" ? message.delivery.detail : null;
}

/** Consecutive messages that failed for the same reason, which are one event. */
export function failureRuns(messages: ChatMessage[]): (FailureRun | null)[] {
  const marks: (FailureRun | null)[] = new Array(messages.length).fill(null);

  let start = 0;
  while (start < messages.length) {
    const reason = failureReason(messages[start]!);
    if (reason === null) {
      start += 1;
      continue;
    }
    let end = start + 1;
    while (end < messages.length && failureReason(messages[end]!) === reason) end += 1;

    const run = messages.slice(start, end);
    for (let at = start; at < end; at += 1) marks[at] = { run, last: at === end - 1 };
    start = end;
  }

  return marks;
}

/** What the reader missed, stated at the unread rule rather than left to a skim. */
export interface Seam {
  messages: number;
  people: number;
  spanMs: number;
  mentions: number;
}

const SYSTEM_KINDS = new Set<MessageKind>([
  "join",
  "part",
  "quit",
  "kick",
  "nick",
  "topic",
  "mode",
  "server",
  "client",
]);

/** Comings and goings: weather, and the only kinds the digest may fold away. */
const PRESENCE_KINDS = new Set<MessageKind>(["join", "part", "quit", "nick", "mode"]);

/** What the client and the server print. */
const CONSOLE_KINDS = new Set<MessageKind>(["server", "client"]);

/** Events that change who can read or speak. */
const LOUD_KINDS = new Set<MessageKind>(["kick"]);

/** Kinds that print their own nick in the body: `* nick` and `-nick-`. */
const OWN_NICK_KINDS = new Set<MessageKind>(["action", "notice"]);

function isSystemKind(kind: MessageKind): boolean {
  return SYSTEM_KINDS.has(kind);
}

export function writesOwnNick(kind: MessageKind): boolean {
  return OWN_NICK_KINDS.has(kind);
}

function bucketOf(timestamp: string): number | null {
  const at = Date.parse(timestamp);
  return Number.isFinite(at) ? Math.floor(at / BUCKET_MS) : null;
}

/** Local calendar day, which is what a date separator divides. */
function dayOf(timestamp: string): string | null {
  const at = new Date(timestamp);
  if (Number.isNaN(at.getTime())) return null;
  return `${at.getFullYear()}-${at.getMonth() + 1}-${at.getDate()}`;
}

/** Whether `message` belongs to the run already open. */
function continuesRun(
  open: Extract<TimelineRow, { kind: "block" | "system" }>,
  message: ChatMessage,
  group: Group | null = null,
): boolean {
  const head = open.messages[0]!;

  const start = Date.parse(head.timestamp);
  const at = Date.parse(message.timestamp);
  if (!Number.isFinite(start) || !Number.isFinite(at)) return false;

  if (open.kind === "system") {
    // Console output keeps the minute, which is the whole reason BUCKET_MS
    // exists.
    if (CONSOLE_KINDS.has(head.kind)) {
      const bucket = bucketOf(head.timestamp);
      return bucket !== null && bucket === bucketOf(message.timestamp);
    }
    return at - start <= RUN_MS;
  }

  return (
    head.sender.nick === message.sender.nick &&
    writesOwnNick(head.kind) === writesOwnNick(message.kind) &&
    at - start <= RUN_MS &&
    // One block draws one spine, so a run that spans two groups can only show
    // one of them.
    group === open.group
  );
}

export function buildRows(
  messages: readonly ChatMessage[],
  unreadFrom: string | null,
  highlight: HighlightRule = NO_HIGHLIGHT,
  groups: ReadonlyMap<string, Group> = new Map(),
  present?: ReadonlySet<string>,
  detachedAt: string | null = null,
): TimelineRow[] {
  const rows: TimelineRow[] = [];
  let open: Extract<TimelineRow, { kind: "block" | "system" }> | null = null;
  let openDay: string | null = null;
  // The group the block above belonged to.
  let openGroupId: string | null = null;
  let inHistory = false;

  for (let i = 0; i < messages.length; i++) {
    const message = messages[i]!;

    // Above the date rule, because it is the outermost fact there is about the
    // two messages either side of it.
    if (detachedAt !== null && i > 0 && messages[i - 1]!.id === detachedAt) {
      open = null;
      openGroupId = null;
      rows.push({ kind: "gap", id: `g:${message.id}` });
    }

    // A rule across the pane ends the group's rule with it.
    const day = dayOf(message.timestamp);
    if (day !== null && day !== openDay) {
      openDay = day;
      open = null;
      openGroupId = null;
      rows.push({ kind: "date", id: `d:${day}`, at: message.timestamp });
    }

    // Under the date and above the seam: the day is the outermost fact about a
    // message and the seam is the innermost, being the one thing the reader has
    // to act on.
    const history = message.source === "serverHistory";
    if (history !== inHistory) {
      inHistory = history;
      open = null;
      openGroupId = null;
      rows.push({ kind: "history", id: `h:${message.id}`, opens: history });
    }

    if (unreadFrom !== null && message.id === unreadFrom) {
      open = null;
      openGroupId = null;
      rows.push({
        kind: "unread",
        id: "unread",
        seam: measureSeam(messages.slice(i), highlight, present),
      });
    }

    const system = isSystemKind(message.kind);
    const wanted = system ? "system" : "block";
    const group = system ? null : (groups.get(message.id) ?? null);

    if (open !== null && open.kind === wanted && continuesRun(open, message, group)) {
      open.messages.push(message);
      continue;
    }

    // Named for the message that opened the run, message ids being unique
    // already.
    if (system) {
      // The group is not over: `assignGroups` never saw this line, because
      // nobody said it.
      open = { kind: "system", id: `s:${message.id}`, messages: [message] };
    } else {
      // Every message in the block shares this group: `continuesRun` will not
      // add one that does not.
      open = {
        kind: "block",
        id: `b:${message.id}`,
        messages: [message],
        group,
        opensGroup: group !== null && group.id !== openGroupId,
      };
      openGroupId = group?.id ?? null;
    }
    rows.push(open);
  }

  return rows;
}

/** Rows that carry messages. */
export function rowMessages(row: TimelineRow): readonly ChatMessage[] {
  return row.kind === "block" || row.kind === "system" ? row.messages : [];
}

/** Presence is not counted: the seam measures what people said. */
function measureSeam(
  unread: readonly ChatMessage[],
  highlight: HighlightRule,
  present?: ReadonlySet<string>,
): Seam {
  const speech = unread.filter((m) => !isSystemKind(m.kind));
  const first = speech[0];
  const last = speech[speech.length - 1];
  return {
    messages: speech.length,
    people: new Set(speech.map((m) => m.sender.nick)).size,
    spanMs: first && last ? Math.max(0, Date.parse(last.timestamp) - Date.parse(first.timestamp)) : 0,
    mentions: speech.filter((m) => isHighlight(m, highlight, present)).length,
  };
}

/** The time in the viewer's timezone, in the format they chose, without
 * locale-dependent separators. */
export function formatClock(timestamp: string, format: ClockFormat): string | null {
  if (format === "off") return null;
  const at = new Date(timestamp);
  if (Number.isNaN(at.getTime())) return "--:--";

  const minutes = String(at.getMinutes()).padStart(2, "0");
  if (format === "12h" || format === "12h-bare") {
    const twelve = `${at.getHours() % 12 || 12}:${minutes}`;
    return format === "12h-bare" ? twelve : `${twelve} ${at.getHours() < 12 ? "AM" : "PM"}`;
  }

  const clock = `${String(at.getHours()).padStart(2, "0")}:${minutes}`;
  if (format === "24h") return clock;
  return `${clock}:${String(at.getSeconds()).padStart(2, "0")}`;
}

function startOfDay(at: Date): number {
  return new Date(at.getFullYear(), at.getMonth(), at.getDate()).getTime();
}

/** The label on a date rule: near days by name, older ones by date. */
export function describeDay(timestamp: string, now: Date = new Date()): string {
  const at = new Date(timestamp);
  if (Number.isNaN(at.getTime())) return "Undated";
  const days = Math.round((startOfDay(now) - startOfDay(at)) / 86_400_000);
  if (days === 0) return "Today";
  if (days === 1) return "Yesterday";
  const sameYear = at.getFullYear() === now.getFullYear();
  return at.toLocaleDateString("en-GB", {
    weekday: sameYear ? "short" : undefined,
    day: "numeric",
    month: "long",
    year: sameYear ? undefined : "numeric",
  });
}

/** Row index holding `messageId`, or -1. */
export function rowIndexOfMessage(rows: readonly TimelineRow[], messageId: string): number {
  return rows.findIndex((row) => rowMessages(row).some((m) => m.id === messageId));
}

interface SystemRun {
  /** Access changes. */
  loud: ChatMessage[];
  /** Comings and goings, foldable into one line. */
  presence: ChatMessage[];
  /** Topics and server output: neither weather nor access, so always shown. */
  plain: ChatMessage[];
}

export function partitionSystemRun(messages: readonly ChatMessage[]): SystemRun {
  const run: SystemRun = { loud: [], presence: [], plain: [] };
  for (const message of messages) {
    if (LOUD_KINDS.has(message.kind)) run.loud.push(message);
    else if (PRESENCE_KINDS.has(message.kind)) run.presence.push(message);
    else run.plain.push(message);
  }
  return run;
}

const VERBS: Partial<Record<MessageKind, string>> = {
  join: "joined",
  part: "left",
  quit: "quit",
  nick: "renamed",
};

/** What one of these did, in the words the digest counts by. */
function presenceVerb(message: ChatMessage): string {
  if (message.kind !== "mode") return VERBS[message.kind] ?? "changed";
  const verb = message.text.trim();
  if (verb === "blocked messages from outside the channel") return "blocked outside";
  if (verb === "allowed messages from outside the channel") return "allowed outside";
  return verb === "" ? "changed the channel" : verb;
}

const PRESENCE_NAMES_LIMIT = 3;

/** One line of prose for a run of comings and goings. */
export function describePresence(
  messages: readonly ChatMessage[],
  ownNick: string | null = null,
): string {
  return summarizePresence(messages)
    .map((summary) => describePresenceSummary(summary, ownNick))
    .join(", ");
}

interface PresenceSummary {
  kind: MessageKind;
  verb: string;
  count: number;
  messages: ChatMessage[];
}

export function summarizePresence(messages: readonly ChatMessage[]): PresenceSummary[] {
  const counts = new Map<string, PresenceSummary>();
  for (const message of messages) {
    const verb = presenceVerb(message);
    const current = counts.get(verb);
    if (current === undefined) {
      counts.set(verb, { kind: message.kind, verb, count: 1, messages: [message] });
    } else {
      current.count += 1;
      current.messages.push(message);
    }
  }
  return [...counts.values()];
}

export function describePresenceSummary(
  summary: PresenceSummary,
  ownNick: string | null,
): string {
  if (summary.count > PRESENCE_NAMES_LIMIT) return `${summary.count} ${summary.verb}`;

  const subjects = summary.messages.map((message) => {
    const self =
      message.sender.isSelf ||
      (ownNick !== null && message.sender.nick.toLowerCase() === ownNick.toLowerCase());
    return self ? "You" : message.sender.nick;
  });
  if (new Set(subjects.map((subject) => subject.toLowerCase())).size < summary.count) {
    return `${summary.count} ${summary.verb}`;
  }

  if (summary.kind === "nick" && summary.messages.length === 1) {
    const message = summary.messages[0]!;
    const next = message.text.match(/ is now known as (.+)$/)?.[1];
    if (next !== undefined) {
      const self =
        message.sender.isSelf ||
        (ownNick !== null && message.sender.nick.toLowerCase() === ownNick.toLowerCase());
      return `${self ? "You are" : `${message.sender.nick} is`} now ${next}`;
    }
  }

  const detail = sharedPresenceDetail(summary.messages);
  return `${subjects.join(", ")} ${summary.verb}${detail === null ? "" : ` — ${detail}`}`;
}

function sharedPresenceDetail(messages: readonly ChatMessage[]): string | null {
  if (!messages.every((message) => message.kind === "part" || message.kind === "quit")) {
    return null;
  }
  const details = messages.map((message) => message.text.split(" — ")[1]?.trim() ?? "");
  return details[0] !== "" && details.every((detail) => detail === details[0])
    ? details[0]!
    : null;
}

/** How long the run covered, or null when that is not worth a reader's time. */
export function describePresenceSpan(messages: readonly ChatMessage[]): string | null {
  const first = Date.parse(messages[0]?.timestamp ?? "");
  const last = Date.parse(messages[messages.length - 1]?.timestamp ?? "");
  if (!Number.isFinite(first) || !Number.isFinite(last)) return null;
  const span = describeSpan(Math.max(0, last - first));
  return span === "under a minute" ? null : `Over ${span}`;
}

/** How many clauses concern the reader, including their own presence event. */
export function presenceInvolving(
  messages: readonly ChatMessage[],
  ownNick: string | null,
): number {
  // The nick alone, not the words beside it, and nobody hushed.
  return messages
    .filter((m) => m.sender.isSelf || isHighlight(m, { nick: ownNick, words: [], hushed: [] }))
    .length;
}

/** The whole digest: how long, what happened, and whether it was about you. */
export function describePresenceRun(
  messages: readonly ChatMessage[],
  ownNick: string | null,
): string {
  const span = describePresenceSpan(messages);
  return `${span === null ? "" : `${span}: `}${describePresence(messages, ownNick)}.`;
}

export function describeSpan(ms: number): string {
  const minutes = Math.round(ms / 60_000);
  if (minutes < 1) return "under a minute";
  if (minutes < 60) return `${minutes} minute${minutes === 1 ? "" : "s"}`;
  const hours = Math.round(minutes / 60);
  if (hours < 48) return `${hours} hour${hours === 1 ? "" : "s"}`;
  return `${Math.round(hours / 24)} days`;
}
