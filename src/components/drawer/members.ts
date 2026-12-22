import type { ChatMessage, Member } from "@/types";

/* The store exports a three-way `MemberGroup` splitting voiced off from plain members. */
type MemberGroup = "operators" | "members";

const GROUP_ORDER: MemberGroup[] = ["operators", "members"];

export const GROUP_LABEL: Record<MemberGroup, string> = {
  operators: "Operators",
  members: "Members",
};

export function groupOf(member: Member): MemberGroup {
  const top = member.prefixes[0];
  return top === "~" || top === "&" || top === "@" ? "operators" : "members";
}

const PREFIX_RANK: Record<string, number> = { "~": 5, "&": 4, "@": 3, "%": 2, "+": 1 };

/** 0 for a plain member. */
export function rankOf(member: Member | undefined): number {
  const top = member?.prefixes[0];
  return top === undefined ? 0 : (PREFIX_RANK[top] ?? 0);
}

/** A case-insensitive substring of the nick, and nothing cleverer. */
export function filterMembers(members: Member[], filter: string): Member[] {
  const needle = filter.toLowerCase();
  if (needle === "") return members;
  return members.filter((member) => member.nick.toLowerCase().includes(needle));
}

interface MemberSection {
  group: MemberGroup;
  members: Member[];
}

export function groupMembers(
  members: Member[],
  recentNicks?: readonly string[],
): MemberSection[] {
  const recency = new Map(
    recentNicks?.map((nick, index) => [nick.toLowerCase(), index]) ?? [],
  );
  const buckets: Record<MemberGroup, Member[]> = { operators: [], members: [] };
  for (const member of members) buckets[groupOf(member)].push(member);
  return GROUP_ORDER.filter((group) => buckets[group].length > 0).map((group) => ({
    group,
    members: buckets[group].sort((a, b) => byRecent(a, b, recency)),
  }));
}

function byRecent(a: Member, b: Member, recency: ReadonlyMap<string, number>): number {
  const left = recency.get(a.nick.toLowerCase());
  const right = recency.get(b.nick.toLowerCase());
  if (left !== undefined || right !== undefined) {
    if (left === undefined) return 1;
    if (right === undefined) return -1;
    if (left !== right) return left - right;
  }
  return byNick(a, b);
}

function byNick(a: Member, b: Member): number {
  const left = a.nick.toLowerCase();
  const right = b.nick.toLowerCase();
  if (left !== right) return left < right ? -1 : 1;
  return a.nick < b.nick ? -1 : a.nick > b.nick ? 1 : 0;
}

export function recentSpeakers(messages: readonly ChatMessage[]): string[] {
  const seen = new Set<string>();
  const speakers: string[] = [];
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    const message = messages[index]!;
    if (message.kind !== "privmsg" && message.kind !== "notice" && message.kind !== "action") {
      continue;
    }
    const folded = message.sender.nick.toLowerCase();
    if (seen.has(folded)) continue;
    seen.add(folded);
    speakers.push(message.sender.nick);
  }
  return speakers;
}

export type MemberRow =
  | { kind: "header"; group: MemberGroup; count: number }
  | { kind: "member"; member: Member };

/** Sections to a flat row list, which is what the virtualiser indexes into. */
export function toRows(sections: MemberSection[]): MemberRow[] {
  const rows: MemberRow[] = [];
  for (const section of sections) {
    rows.push({ kind: "header", group: section.group, count: section.members.length });
    for (const member of section.members) rows.push({ kind: "member", member });
  }
  return rows;
}

interface MemberActions {
  op: boolean;
  voice: boolean;
  kick: boolean;
  ban: boolean;
}

/** What the local user may do to someone else. */
export function actionsFor(self: Member | undefined): MemberActions {
  const rank = rankOf(self);
  return { op: rank >= 3, voice: rank >= 2, kick: rank >= 2, ban: rank >= 3 };
}
