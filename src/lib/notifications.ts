import {
  isPermissionGranted,
  requestPermission,
  sendNotification,
} from "@tauri-apps/plugin-notification";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { insideTauri, ipc } from "@/lib/ipc";
import { useAppStore } from "@/store";
import { splitTargetKey, targetKey, type TargetKey } from "@/store/keys";
import { isHighlight, type HighlightRule } from "@/store/selectors";
import { SERVER_TARGET, type ChatMessage, type IrcxEvent } from "@/types";

/** Beside the appearance settings, and for their reason: what may interrupt the
 * reader is a preference the backend has no use for. */
const STORAGE_KEY = "ircx.notifications";

/** What is worth raising a desktop notification for. */
export interface Notifications {
  /** Your nickname, or one of your words, in a channel. */
  highlights: boolean;
  /** Any line in a query, which carries no keyword and needs none: somebody
   * opened a conversation with you and nobody else. */
  directMessages: boolean;
  /** Local wall-clock range during which desktop notifications stay quiet. */
  quietHours: QuietHours | null;
  /** Per-conversation overrides, keyed the same way as the store. */
  conversations: Record<string, ConversationAttention>;
  /** A watched nick coming online. */
  watchPresence: boolean;
}

interface QuietHours {
  start: string;
  end: string;
}

type ConversationAttention = "inherit" | "all" | "highlights" | "mute";

export const DEFAULT_NOTIFICATIONS: Notifications = {
  highlights: false,
  directMessages: false,
  quietHours: null,
  conversations: {},
  watchPresence: false,
};

const ATTENTION_MODES = new Set<ConversationAttention>([
  "inherit",
  "all",
  "highlights",
  "mute",
]);

function clockTime(value: unknown): value is string {
  if (typeof value !== "string" || !/^\d{2}:\d{2}$/.test(value)) return false;
  const hour = Number(value.slice(0, 2));
  const minute = Number(value.slice(3, 5));
  return hour < 24 && minute < 60;
}

/** localStorage is a text file the reader can edit, so this is untrusted input
 * rather than what was written. */
export function sanitiseNotifications(raw: unknown): Notifications {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) {
    return DEFAULT_NOTIFICATIONS;
  }
  const held = raw as Record<string, unknown>;
  const rawQuiet = held.quietHours;
  const quietHours =
    typeof rawQuiet === "object" &&
    rawQuiet !== null &&
    !Array.isArray(rawQuiet) &&
    clockTime((rawQuiet as Record<string, unknown>).start) &&
    clockTime((rawQuiet as Record<string, unknown>).end)
      ? {
          start: (rawQuiet as Record<string, unknown>).start as string,
          end: (rawQuiet as Record<string, unknown>).end as string,
        }
      : null;
  const conversations: Record<string, ConversationAttention> = {};
  if (
    typeof held.conversations === "object" &&
    held.conversations !== null &&
    !Array.isArray(held.conversations)
  ) {
    for (const [key, mode] of Object.entries(held.conversations)) {
      if (typeof mode === "string" && ATTENTION_MODES.has(mode as ConversationAttention)) {
        conversations[key] = mode as ConversationAttention;
      }
    }
  }
  return {
    highlights:
      typeof held.highlights === "boolean"
        ? held.highlights
        : DEFAULT_NOTIFICATIONS.highlights,
    directMessages:
      typeof held.directMessages === "boolean"
        ? held.directMessages
        : DEFAULT_NOTIFICATIONS.directMessages,
    quietHours,
    conversations,
    watchPresence:
      typeof held.watchPresence === "boolean"
        ? held.watchPresence
        : DEFAULT_NOTIFICATIONS.watchPresence,
  };
}

export function storedNotifications(): Notifications {
  try {
    const held = localStorage.getItem(STORAGE_KEY);
    return held === null ? DEFAULT_NOTIFICATIONS : sanitiseNotifications(JSON.parse(held));
  } catch {
    return DEFAULT_NOTIFICATIONS;
  }
}

/** Writes the switches. */
export function storeNotifications(next: Notifications): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  } catch {
    /* A window that cannot remember the setting still obeys it while it runs. */
  }
  sendRingRules(next);
}

/** Tells the backend, which plays a call's sounds, when a ring is to be quiet:
 * it goes on ringing while this window is hidden, and cannot read what is kept
 * here. It knows of mutes and hushed nicks already. */
function sendRingRules(settings: Notifications): void {
  if (!insideTauri()) return;
  const silenced = Object.entries(settings.conversations)
    .filter(([, attention]) => attention === "mute")
    .map(([key]) => splitTargetKey(key as TargetKey));
  void ipc
    .setRingRules({ quietHours: settings.quietHours, silenced })
    .catch((reason: unknown) => {
      console.warn("ircx could not say when a call is to ring quietly", reason);
    });
}

/** Start is inclusive and end is exclusive. */
export function isQuietAt(quiet: QuietHours | null, now: Date): boolean {
  if (quiet === null || quiet.start === quiet.end) return false;
  const minute = now.getHours() * 60 + now.getMinutes();
  const startHour = Number(quiet.start.slice(0, 2));
  const startMinute = Number(quiet.start.slice(3, 5));
  const endHour = Number(quiet.end.slice(0, 2));
  const endMinute = Number(quiet.end.slice(3, 5));
  const start = startHour * 60 + startMinute;
  const end = endHour * 60 + endMinute;
  return start < end ? minute >= start && minute < end : minute >= start || minute < end;
}

export function attentionFor(
  settings: Notifications,
  network: string,
  target: string,
): ConversationAttention {
  return settings.conversations[targetKey(network, target)] ?? "inherit";
}

/** Asks the desktop for permission, if it has not been asked. */
export async function allowedToNotify(): Promise<boolean> {
  if (!insideTauri()) return false;
  try {
    if (await isPermissionGranted()) return true;
    return (await requestPermission()) === "granted";
  } catch (reason) {
    console.warn("ircx could not ask about notification permission", reason);
    return false;
  }
}

/** Whether the client window has the desktop's focus. */
let windowFocused = true;

/** Raises a desktop notification for anything in these events worth one. */
export async function startNotifications(): Promise<() => void> {
  if (!insideTauri()) return () => {};
  sendRingRules(storedNotifications());
  try {
    windowFocused = await getCurrentWindow().isFocused();
    return await getCurrentWindow().onFocusChanged(({ payload }) => {
      windowFocused = payload;
    });
  } catch (reason) {
    // Assume focused, which is the quieter of the two: a client that cannot
    // tell should not interrupt somebody who is looking straight at it.
    windowFocused = true;
    console.warn("ircx could not follow whether its window has focus", reason);
    return () => {};
  }
}

/** Whether this conversation is the one the reader is looking at. */
function watching(network: string, target: string, focused: boolean): boolean {
  if (!focused) return false;
  const state = useAppStore.getState();
  const view = state.activeViewId ? state.views[state.activeViewId] : undefined;
  if (!view || view.network !== network) return false;
  return view.target.toLowerCase() === target.toLowerCase();
}

/** The rule as the timeline would apply it, for the network this message is
 * on. */
function ruleFor(network: string): HighlightRule {
  const state = useAppStore.getState();
  return {
    nick: state.networks[network]?.currentNick ?? null,
    words: state.highlightWords,
    hushed: state.hushedNicks,
  };
}

/** Whether this sender is one the reader hushed. */
function hushed(nick: string): boolean {
  const folded = nick.toLowerCase();
  return useAppStore.getState().hushedNicks.some((held) => held.toLowerCase() === folded);
}

/** Whether the conversation, or the network it is on, was muted. */
function muted(network: string, target: string): boolean {
  const state = useAppStore.getState();
  const key = targetKey(network, target);
  return state.channels[key]?.muted ?? state.queries[key]?.muted ?? false;
}

/** A channel message, or a query. */
function isQuery(network: string, target: string): boolean {
  return useAppStore.getState().queries[targetKey(network, target)] !== undefined;
}

/** What one arriving message is worth, or null for nothing. */
export function worthNotifying(
  event: Extract<IrcxEvent, { type: "messagesAppended" }>,
  message: ChatMessage,
  settings: Notifications,
  focused: boolean,
  now = new Date(),
): { title: string; body: string } | null {
  if (message.sender.isSelf) return null;
  // Beside `isSelf` because it is the same kind of question.
  if (hushed(message.sender.nick)) return null;
  if (event.target === SERVER_TARGET || event.target === "") return null;
  // A backfill is not an interruption: it already happened, and the reader
  // asked to see it.
  if (message.source !== "live") return null;
  if (isQuietAt(settings.quietHours, now)) return null;
  if (muted(event.network, event.target)) return null;
  if (watching(event.network, event.target, focused)) return null;

  const attention = attentionFor(settings, event.network, event.target);
  if (attention === "mute") return null;
  if (attention === "all") {
    return isQuery(event.network, event.target)
      ? { title: message.sender.nick, body: message.text }
      : { title: `${message.sender.nick} in ${event.target}`, body: message.text };
  }

  const highlighted = isHighlight(message, ruleFor(event.network));
  if (attention === "highlights") {
    return highlighted
      ? { title: `${message.sender.nick} in ${event.target}`, body: message.text }
      : null;
  }

  if (isQuery(event.network, event.target)) {
    if (!settings.directMessages) return null;
    return { title: message.sender.nick, body: message.text };
  }

  if (!settings.highlights) return null;
  if (!highlighted) return null;
  return { title: `${message.sender.nick} in ${event.target}`, body: message.text };
}

const WATCH_ONLINE_PREFIX = "ircx-watch-online:";

export function watchNotification(
  event: Extract<IrcxEvent, { type: "notice" }>,
  settings: Notifications,
  now: Date,
): { title: string; body: string } | null {
  if (!settings.watchPresence || isQuietAt(settings.quietHours, now)) return null;
  if (!event.detail?.startsWith(WATCH_ONLINE_PREFIX) || event.network === null) return null;
  const nick = event.detail.slice(WATCH_ONLINE_PREFIX.length);
  if (nick === "") return null;
  const network = useAppStore.getState().networks[event.network]?.name ?? event.network;
  return { title: `${nick} is online`, body: network };
}

/** Calls already announced, so an update to one that is still ringing does
 * not raise it again. */
const announcedCalls = new Set<string>();

/** A call ringing here is worth a notification whether or not the window has
 * focus: the panel may be in a pane nobody is looking at. Quiet hours hold. */
export function callNotification(
  event: Extract<IrcxEvent, { type: "callUpdated" }>,
  settings: Notifications,
  now: Date,
): { title: string; body: string } | null {
  const call = event.call;
  if (call.direction !== "incoming" || call.state !== "incoming") return null;
  if (announcedCalls.has(call.id)) return null;
  announcedCalls.add(call.id);
  if (isQuietAt(settings.quietHours, now)) return null;
  const network = useAppStore.getState().networks[call.network]?.name ?? call.network;
  return { title: `${call.peer} is calling`, body: network };
}

/** Raises whatever these events are worth. */
export function notifyForEvents(events: readonly IrcxEvent[]): void {
  if (!insideTauri()) return;
  const settings = storedNotifications();

  for (const event of events) {
    const ringing =
      event.type === "callUpdated" ? callNotification(event, settings, new Date()) : null;
    if (ringing !== null) {
      try {
        sendNotification(ringing);
      } catch (reason) {
        console.warn("ircx could not raise a notification", reason);
      }
      continue;
    }
    const presence = event.type === "notice" ? watchNotification(event, settings, new Date()) : null;
    if (presence !== null) {
      try {
        sendNotification(presence);
      } catch (reason) {
        console.warn("ircx could not raise a notification", reason);
      }
      continue;
    }
    if (event.type === "messagesAppended") {
      for (const message of event.messages) {
        const worth = worthNotifying(event, message, settings, windowFocused);
        if (!worth) continue;
        void ipc
          .showMessageNotification(
            worth.title,
            worth.body,
            event.network,
            event.target,
            message.id,
          )
          .catch((reason: unknown) => {
            console.warn("ircx could not raise a notification", reason);
          });
      }
    }
  }
}
