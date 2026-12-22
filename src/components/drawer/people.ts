import { serverMsgid } from "@/store";
import { isHighlight, type HighlightRule } from "@/store/selectors";
import type { ChatMessage, Member } from "@/types";
import { rankOf } from "./members";

/** How far back "In this conversation" and "Joined in the last hour" look. */
export const PEOPLE_WINDOW_MS = 60 * 60 * 1000;

/** How many people "In this conversation" names before it stops. */
const ACTIVITY_LIMIT = 6;
/** The same, for who joined. */
const JOINED_LIMIT = 5;
/** How many members below the operators are listed before "Browse everyone". */
const MEMBERS_LIMIT = 100;

/** Why somebody is listed under "In this conversation", strongest first. */
export type Reason = "replied" | "mentioned" | "talking";

export interface Activity {
  member: Member;
  reason: Reason;
  /** When they last said anything here. */
  at: string;
}

export interface Joined {
  member: Member;
  at: string;
}

export interface Composition {
  ops: number;
  voiced: number;
  members: number;
  away: number;
}

const REASON_ORDER: Record<Reason, number> = { replied: 0, mentioned: 1, talking: 2 };

function said(message: ChatMessage): boolean {
  return message.kind === "privmsg" || message.kind === "notice" || message.kind === "action";
}

function at(message: ChatMessage): number {
  const parsed = Date.parse(message.timestamp);
  return Number.isFinite(parsed) ? parsed : 0;
}

/** The members present, by folded nick, so a line can be matched to who is
 * still here: somebody who spoke and left is not in this channel's list. */
function presentByNick(members: readonly Member[]): Map<string, Member> {
  return new Map(members.map((member) => [member.nick.toLowerCase(), member]));
}

/**
 * Who has been part of this conversation in the last hour, from the messages
 * the window holds: anyone who replied to the reader, said their name, or
 * just spoke. Each person once, under the strongest reason, with the time
 * they last spoke. Replies and mentions come first, then the rest, newest
 * first within each.
 *
 * Only what is loaded is read. A conversation scrolled back from the archive
 * reads further; a fresh one reads what arrived since. That is the honest
 * limit of "in this conversation", and it costs nothing to compute.
 */
export function activityIn(
  messages: readonly ChatMessage[],
  members: readonly Member[],
  rule: HighlightRule,
  now: number,
): { listed: Activity[]; talking: number } {
  const present = presentByNick(members);
  const since = now - PEOPLE_WINDOW_MS;

  // What the reader said, by the id a reply would name.
  const mine = new Set<string>();
  for (const message of messages) {
    if (!message.sender.isSelf) continue;
    const id = serverMsgid(message);
    if (id) mine.add(id);
  }

  const found = new Map<string, Activity>();
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    const message = messages[index]!;
    if (at(message) < since) break;
    if (!said(message) || message.sender.isSelf) continue;
    const folded = message.sender.nick.toLowerCase();
    const member = present.get(folded);
    if (!member) continue;

    const reason: Reason =
      message.replyTo !== null && mine.has(message.replyTo)
        ? "replied"
        : isHighlight(message, rule)
          ? "mentioned"
          : "talking";
    const held = found.get(folded);
    if (!held) {
      found.set(folded, { member, reason, at: message.timestamp });
    } else if (REASON_ORDER[reason] < REASON_ORDER[held.reason]) {
      // An older reply outranks a newer plain line, but the time stays the
      // newest: it says when they were last here, not when they replied.
      found.set(folded, { ...held, reason });
    }
  }

  const everyone = [...found.values()].sort(
    (a, b) =>
      Number(a.reason === "talking") - Number(b.reason === "talking") ||
      Date.parse(b.at) - Date.parse(a.at),
  );
  return { listed: everyone.slice(0, ACTIVITY_LIMIT), talking: everyone.length };
}

/** Who joined in the last hour and is still here, newest first. */
export function joinedRecently(
  messages: readonly ChatMessage[],
  members: readonly Member[],
  now: number,
): { listed: Joined[]; count: number } {
  const present = presentByNick(members);
  const since = now - PEOPLE_WINDOW_MS;
  const seen = new Set<string>();
  const joined: Joined[] = [];
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    const message = messages[index]!;
    if (at(message) < since) break;
    if (message.kind !== "join" || message.sender.isSelf) continue;
    const folded = message.sender.nick.toLowerCase();
    if (seen.has(folded)) continue;
    seen.add(folded);
    const member = present.get(folded);
    if (member) joined.push({ member, at: message.timestamp });
  }
  return { listed: joined.slice(0, JOINED_LIMIT), count: joined.length };
}

/** The channel by rank, and the rest split by whether they are here: an op
 * who is away is still an op, as the operators' row says beside the name. */
export function compositionOf(members: readonly Member[]): Composition {
  const counts: Composition = { ops: 0, voiced: 0, members: 0, away: 0 };
  for (const member of members) {
    const rank = rankOf(member);
    if (rank >= 3) counts.ops += 1;
    else if (rank >= 1) counts.voiced += 1;
    else if (member.away !== null) counts.away += 1;
    else counts.members += 1;
  }
  return counts;
}

/** Operators, A to Z, away ones included: the row is who runs the channel. */
export function operatorsOf(members: readonly Member[]): Member[] {
  return members
    .filter((member) => rankOf(member) >= 3)
    .sort((a, b) => a.nick.localeCompare(b.nick, undefined, { sensitivity: "base" }));
}

/** Everyone below the operators, voiced first, then A to Z. */
export function regularsOf(members: readonly Member[]): { listed: Member[]; count: number } {
  const regulars = members
    .filter((member) => rankOf(member) < 3)
    .sort(
      (a, b) =>
        rankOf(b) - rankOf(a) || a.nick.localeCompare(b.nick, undefined, { sensitivity: "base" }),
    );
  return { listed: regulars.slice(0, MEMBERS_LIMIT), count: regulars.length };
}
