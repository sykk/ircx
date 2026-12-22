import { useMemo } from "react";
import { useShallow } from "zustand/react/shallow";
import type { Channel, ChatMessage, Member, Network, Query, Transfer } from "@/types";
import { sameTarget, splitTargetKey, targetKey, type TargetKey } from "./keys";
import { EMPTY_TIMELINE, serverMsgid, useAppStore } from "./index";
import type { ActiveTarget, AppState, ChatView, TimelineState, ViewId } from "./types";

/** Shared so an absent lookup returns one stable reference, not a fresh literal. */
const EMPTY: never[] = [];

// Every selector below derives a new array.

export function useNetworks(): Network[] {
  return useAppStore(
    useShallow((s) => s.networkOrder.map((id) => s.networks[id]).filter(Boolean) as Network[]),
  );
}

export function useNetwork(id: string | undefined): Network | undefined {
  return useAppStore((s) => (id ? s.networks[id] : undefined));
}

export function useChannelsFor(network: string): Channel[] {
  return useAppStore(useShallow((s) => selectChannelsFor(s, network)));
}

/** Where the reader is looking, off a state rather than through a
 * subscription — for the callers that are not components. */
export function selectActiveTarget(s: AppState): ActiveTarget | null {
  const view = s.activeViewId ? s.views[s.activeViewId] : undefined;
  if (!view || !view.network) return null;
  return { network: view.network, target: view.target };
}

/** Where the reader is looking. */
export function useActiveTarget(): ActiveTarget | null {
  return useAppStore(useShallow(selectActiveTarget));
}

export function useView(id: ViewId | null | undefined): ChatView | undefined {
  return useAppStore((s) => (id ? s.views[id] : undefined));
}

export function useTimelineForView(id: ViewId | null | undefined): TimelineState {
  return useAppStore((s) => {
    const view = id ? s.views[id] : undefined;
    if (!view || !view.network) return EMPTY_TIMELINE;
    return s.timelines[targetKey(view.network, view.target)] ?? EMPTY_TIMELINE;
  });
}

export function useChannelForView(id: ViewId | null | undefined): Channel | undefined {
  return useAppStore((s) => {
    const view = id ? s.views[id] : undefined;
    if (!view || !view.network) return undefined;
    return s.channels[targetKey(view.network, view.target)];
  });
}

export function useQueryForView(id: ViewId | null | undefined): Query | undefined {
  return useAppStore((s) => {
    const view = id ? s.views[id] : undefined;
    if (!view || !view.network) return undefined;
    return s.queries[targetKey(view.network, view.target)];
  });
}

/** One network's protocol transcript, oldest first, as the store capped it. */
export function useRawLog(network: string): string[] {
  return useAppStore((s) => s.rawLog[network] ?? EMPTY);
}

export function useMembers(network: string, channel: string): Member[] {
  return useAppStore((s) => s.members[targetKey(network, channel)] ?? EMPTY);
}

/** Nicks whose indicator has not expired. */
export function useTypingNicks(network: string, target: string): string[] {
  return useAppStore(
    useShallow((s) => {
      const entries = s.typing[targetKey(network, target)];
      if (!entries) return EMPTY;
      const now = Date.now();
      return Object.entries(entries)
        .filter(([, expiry]) => expiry > now)
        .map(([nick]) => nick);
    }),
  );
}

/** What the composer is about to answer: the staged msgid, and the message it
 * names if that message is still in the loaded window. */
export function useReplyTarget(
  network: string,
  target: string,
): { msgid: string; parent: ChatMessage | undefined } | null {
  return useAppStore(
    useShallow((s) => {
      const key = targetKey(network, target);
      const msgid = s.replyTo[key];
      if (msgid === undefined) return null;
      const messages = s.timelines[key]?.messages ?? EMPTY;
      return { msgid, parent: messages.find((m) => serverMsgid(m) === msgid) };
    }),
  );
}

/** Lines already sent in this conversation, newest first. */
export function useInputHistory(network: string, target: string): string[] {
  return useAppStore((s) => s.inputHistory[targetKey(network, target)] ?? EMPTY);
}

/** How many of our own lines in this conversation are still waiting for the socket. */
export function selectQueued(s: AppState, network: string, target: string): number {
  const messages = s.timelines[targetKey(network, target)]?.messages ?? EMPTY;
  let queued = 0;
  for (let i = messages.length - 1; i >= 0; i--) {
    const message = messages[i]!;
    if (!message.sender.isSelf) continue;
    if (message.delivery.state !== "pending") break;
    queued++;
  }
  return queued;
}

export function useQueued(network: string, target: string): number {
  return useAppStore((s) => selectQueued(s, network, target));
}

function selectChannelsFor(s: AppState, network: string): Channel[] {
  return Object.values(s.channels).filter((c) => c.network === network);
}

function selectQueriesFor(s: AppState, network: string): Query[] {
  return Object.values(s.queries).filter((q) => q.network === network);
}

/** The conversation at the top of the sidebar, which is the one an empty window opens. */
export function selectFirstConversation(s: AppState): ActiveTarget | null {
  const byName = (a: string, b: string) => a.localeCompare(b, undefined, { sensitivity: "base" });

  for (const network of s.networkOrder) {
    const channel = selectChannelsFor(s, network).sort((a, b) => byName(a.name, b.name))[0];
    if (channel) return { network, target: channel.name };
    const query = selectQueriesFor(s, network).sort((a, b) => byName(a.nick, b.nick))[0];
    if (query) return { network, target: query.nick };
  }
  return null;
}


/** A character no nick can contain. */
const BOUNDARY = "[^\\w\\[\\]\\\\^{}|-]";

/** What is known of one person on a network: their record in a channel shared
 * with them, less their rank there, or what their query knows without one.
 * `status` stands in for whether they are away, which only a channel tells. */
export function usePerson(network: string, nick: string): { member: Member; status?: string } {
  const shared = useAppStore((s) => {
    let found: Member | undefined;
    for (const [key, members] of Object.entries(s.members)) {
      if (splitTargetKey(key as TargetKey).network !== network) continue;
      const member = members.find((m) => sameTarget(m.nick, nick));
      // The channels learn the same things at different times.
      if (member && (!found || known(member) > known(found))) found = member;
    }
    return found;
  });
  const query = useAppStore((s) => s.queries[targetKey(network, nick)]);
  const account = shared?.account ?? query?.account ?? null;
  const member = useMemo(
    () => ({
      nick,
      account,
      prefixes: [],
      away: shared?.away ?? null,
      realname: shared?.realname ?? null,
    }),
    [nick, shared, account],
  );
  if (shared !== undefined) return { member };
  return { member, status: query?.online === false ? "not on the network" : "online" };
}

function known(member: Member): number {
  return Number(member.account !== null) + Number(member.realname !== null);
}

/** What makes a line loud: the reader's nickname, and the words they added
 * beside it on the settings window's Notifications page. */
export interface HighlightRule {
  /** Null before the session has registered, when nothing is addressed to you
   * yet because you have no name to be addressed by. */
  nick: string | null;
  words: readonly string[];
  /** Names whose lines are never loud, whatever they say. */
  hushed: readonly string[];
}

/** The rule with nothing in it. */
export const NO_HIGHLIGHT: HighlightRule = { nick: null, words: [], hushed: [] };

function termsOf(rule: HighlightRule): string[] {
  const terms = rule.words.filter((word) => word !== "");
  if (rule.nick) terms.push(rule.nick);
  // Longest first, so a line holding both `deploy` and `deployment` marks the
  // longer one rather than the prefix the alternation reached first.
  return terms.sort((a, b) => b.length - a.length);
}

/** The trailing boundary is a lookahead rather than a match. */
/** Keyed by the whole term list, so it holds one pattern per distinct rule — a
 * handful, and one more each time the words are edited. */
const highlightPatterns = new Map<string, RegExp | null>();

/** Null where there is nothing to match, which an empty alternation would
 * otherwise turn into a pattern matching every position in the line. */
function highlightPattern(terms: readonly string[], flags: string): RegExp | null {
  const key = `${flags}\0${terms.join("\0")}`;
  const held = highlightPatterns.get(key);
  if (held !== undefined) return held;
  const pattern =
    terms.length === 0
      ? null
      : new RegExp(
          `(^|${BOUNDARY})(${terms.map(escapeTerm).join("|")})(?=${BOUNDARY}|$)`,
          flags,
        );
  highlightPatterns.set(key, pattern);
  return pattern;
}

/** A word is a word and not a pattern: somebody who works on `c++` may say so. */
function escapeTerm(term: string): string {
  return term.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** Whether `text` is loud under `rule`: the nick, or any of the words, each on
 * a nickname boundary. */
export function matchesHighlight(text: string, rule: HighlightRule): boolean {
  return highlightPattern(termsOf(rule), "i")?.test(text) ?? false;
}

interface TextRun {
  text: string;
  /** True for what made the line loud — the reader's own nick, or one of their words. */
  mine: boolean;
}

/** `text` split into runs, marking the ones the rule matched. */
export function splitOnHighlight(text: string, rule: HighlightRule): TextRun[] {
  const pattern = highlightPattern(termsOf(rule), "gi");
  if (!pattern) return [{ text, mine: false }];

  const runs: TextRun[] = [];
  let at = 0;
  for (const match of text.matchAll(pattern)) {
    const start = match.index + match[1]!.length;
    const end = start + match[2]!.length;
    if (start > at) runs.push({ text: text.slice(at, start), mine: false });
    runs.push({ text: text.slice(start, end), mine: true });
    at = end;
  }
  if (at < text.length) runs.push({ text: text.slice(at), mine: false });
  return runs;
}

/** Whether this message wants the reader's attention. */
/** Whether this sender's lines are allowed to be loud. */
export function isHushed(nick: string, rule: HighlightRule): boolean {
  const folded = nick.toLowerCase();
  return rule.hushed.some((hushed) => hushed.toLowerCase() === folded);
}

export function isHighlight(
  message: ChatMessage,
  rule: HighlightRule,
  present?: ReadonlySet<string>,
): boolean {
  if (message.sender.isSelf) return false;
  if (isHushed(message.sender.nick, rule)) return false;
  if (present && present.size > 0 && !present.has(message.sender.nick.toLowerCase())) {
    return false;
  }
  return matchesHighlight(message.text, rule);
}

/** The transfer a system row announced, while it is still held. */
export function useTransferFor(message: string): Transfer | undefined {
  return useAppStore((s) => Object.values(s.transfers).find((t) => t.message === message));
}

/** Every transfer on one network, newest first. */
export function useTransfers(network: string | null): Transfer[] {
  return useAppStore(
    useShallow((s) =>
      network === null
        ? []
        : Object.values(s.transfers)
            .filter((transfer) => transfer.network === network)
            .sort((a, b) => (a.started < b.started ? 1 : -1)),
    ),
  );
}

export { targetKey };
export type { TargetKey };
