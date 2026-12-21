import type { ChatMessage } from "@/types";

/**
 * Which messages belong together, on the evidence of what people typed.
 *
 * A bracketed topic the sender typed is a fact, IRC's `nick:` convention is
 * near-certain, a reply tag is certain, and everything else would be a guess
 * from timing and participants. Only the first three are built.
 *
 * **The guess is not, and the reason is worth keeping.** It shipped, and a run
 * against a real channel showed what it does: grouping exists to separate
 * conversations happening at once, and a channel where everybody is in the same
 * conversation has nothing to separate. Twenty messages between three people
 * came back as one group spanning the lot — a rule down the whole screen,
 * distinguishing nothing, and saying "not sure" about every line in the
 * channel. No threshold fixes that; a shorter gap only chops one conversation
 * into arbitrary pieces. The version worth building fires only when it
 * separates two disjoint sets of people in the same window, and that is
 * clustering rather than a timer.
 *
 * So the spine is coloured where somebody's own words grouped it, and stays
 * neutral otherwise. Hue names the group and comes from whoever opened it.
 */
export type Grade = "declared" | "addressed";

export interface Group {
  /** The id of the message that opened it, and the group's identity. */
  id: string;
  grade: Grade;
  /** Declared only. It is the one grade a human named, so the only one named. */
  name: string | null;
  /** Whose nick colours the rule: whoever opened the group. */
  opener: string;
}

/**
 * A bracket at the head of a line, bounded so a message opening with a long
 * quotation is not read as a topic. `[` and `]` are legal in a nick, but not at
 * the start of a line followed by text, so this cannot swallow an address.
 */
const DECLARED = /^\[([^\]\n]{1,24})\]\s+/;

/**
 * `nick:` or `nick,` at the head of a line. The charset is RFC 2812's, which
 * allows `[]\`^{}|-` — a client that only accepted word characters would miss a
 * good share of real nicks.
 *
 * Matching the shape is not enough on its own: `TODO:`, `note:` and the scheme
 * of a bare URL all match it. The name has to belong to somebody in the
 * channel, which is what `assignGroups` checks against the member list.
 */
const ADDRESSED = /^([A-Za-z0-9_[\]\\`^{}|-]{2,16})[:,]\s/;

/**
 * How much other talk a group's rule may reach over to take in the message
 * being answered.
 *
 * This was a clock — fifteen minutes since the addressee last spoke — and a
 * walk-through found somebody addressing a person who was sitting in the
 * channel, missing by nine seconds. Time was never the question. The rule is
 * drawn as one unbroken line, so what matters is how much unrelated
 * conversation it would swallow on the way: two adjacent blocks read as an
 * exchange however long the pause between them, and ten lines of other people
 * talking do not, however recent.
 */
const ADDRESS_REACH = 3;

/**
 * Silence that ends a declared group. Long enough that a pause in a named
 * conversation is still that conversation.
 *
 * Not much longer, though, and the first draft of this had it at ten minutes.
 * A declared group runs forward until something stops it, so a window wide
 * enough to survive a pause is also wide enough to swallow whatever the channel
 * turned to next — and it did, taking an unrelated exchange eight minutes later
 * into a group named for a bug nobody was discussing any more. Naming a topic
 * says what this is about, not that the channel is yours until you say stop.
 */
const DECLARED_GAP_MS = 5 * 60 * 1000;

/** The topic a sender declared, or null. */
export function declaredName(text: string): string | null {
  return DECLARED.exec(text)?.[1]?.trim() || null;
}

/**
 * What to draw for a message: its own text, less a bracket that has become the
 * group's name and would otherwise be printed twice.
 *
 * The archive keeps the raw text, so search still matches what was typed.
 */
export function bodyText(message: ChatMessage): string {
  const found = DECLARED.exec(message.text);
  return found ? message.text.slice(found[0].length) : message.text;
}

function isSpeech(message: ChatMessage): boolean {
  return message.kind === "privmsg" || message.kind === "action";
}

function at(message: ChatMessage): number {
  const parsed = Date.parse(message.timestamp);
  return Number.isFinite(parsed) ? parsed : 0;
}

function fold(nick: string): string {
  return nick.toLowerCase();
}

/**
 * Every message that belongs to a group, mapped to the group it belongs to.
 *
 * Declared beats addressed and a message is in at most one group — the study's
 * rule, and the reason this is one pass in precedence order rather than two
 * that would have to argue about overlaps.
 *
 * `members` is who is in the channel, and it is what makes an address an
 * address rather than a colon. Empty for a conversation with no roster, which
 * costs the addressed grade there and takes nothing else with it.
 */
export function assignGroups(
  messages: readonly ChatMessage[],
  members: readonly string[] = [],
): Map<string, Group> {
  const present = new Set(members.map(fold));
  const groups = new Map<string, Group>();
  const speech = messages.filter(isSpeech);

  // Declared. Naming a topic opens a group, and what follows joins it without
  // anybody having to type the bracket again — which is the whole point of
  // naming it. The same name said later rejoins rather than opening a second.
  const byName = new Map<string, Group>();
  let declaring: Group | null = null;
  let previous: ChatMessage | null = null;
  for (const message of speech) {
    const name = declaredName(message.text);
    if (name !== null) {
      const key = name.toLowerCase();
      let group = byName.get(key);
      if (group === undefined) {
        group = { id: message.id, grade: "declared", name, opener: message.sender.nick };
        byName.set(key, group);
      }
      declaring = group;
    } else if (
      declaring !== null &&
      (previous === null || at(message) - at(previous) > DECLARED_GAP_MS)
    ) {
      // The conversation stopped and something else started. A rule drawn
      // across that silence would claim they were one topic.
      declaring = null;
    }
    if (declaring !== null) groups.set(message.id, declaring);
    previous = message;
  }

  // Addressed. The message joins the group the person it names is already in;
  // if they are in nothing, they open one and it takes their colour, since
  // theirs is the message that started the exchange.
  //
  // Who an addressed group is between: the pair whose exchange opened it, and
  // only them. Not everybody inside it — the rule reaches over other talk and
  // takes it in, so a message can be in the span without being in the
  // conversation. Declared groups are absent here and so admit anybody, which
  // is the difference between a topic somebody typed and a pair inferred off
  // one colon.
  //
  // A reply is an address too, and a surer one: the tag names the message
  // being answered rather than a word that might be a nick, so it needs no
  // roster to believe and answers that message rather than whatever its author
  // said last. It is held to the same reach and the same pair as a colon.
  const between = new Map<Group, Set<string>>();
  const spokeAt = new Map<string, number>();
  const position = new Map(speech.map((message, index) => [message.id, index]));
  for (let i = 0; i < speech.length; i++) {
    const message = speech[i]!;
    const replied = message.replyTo === null ? undefined : position.get(message.replyTo);
    const spokenTo = replied === undefined ? ADDRESSED.exec(message.text)?.[1] : undefined;
    const answering =
      replied ?? (spokenTo === undefined ? undefined : spokeAt.get(fold(spokenTo)));
    spokeAt.set(fold(message.sender.nick), i);

    if (answering === undefined || answering >= i) continue;
    if (groups.has(message.id)) continue;
    // A colon after a word only means an address if the word is somebody here.
    if (spokenTo !== undefined && !present.has(fold(spokenTo))) continue;
    // How much other talk the rule would have to reach over.
    if (i - answering - 1 > ADDRESS_REACH) continue;

    const previous = speech[answering]!;
    // Answering yourself is not an exchange.
    if (fold(previous.sender.nick) === fold(message.sender.nick)) continue;

    // An addressed group carries on between the two people in it and stops
    // there. Letting an answer in on the strength of the addressee alone is
    // what chained them: each new pair inherited the last pair's rule, so a run
    // of people answering each other never closed, and a live round drew five
    // messages and two separate question-and-answers as one group. Whoever is
    // turned away here is not left out for long — the answer to them opens a
    // group of their own, which is the same rule reading the same evidence.
    const open = groups.get(previous.id);
    const pair = open === undefined ? undefined : between.get(open);
    if (
      pair !== undefined &&
      !(pair.has(fold(message.sender.nick)) && pair.has(fold(previous.sender.nick)))
    ) {
      continue;
    }

    const group: Group = open ?? {
      id: previous.id,
      grade: "addressed",
      name: null,
      opener: previous.sender.nick,
    };

    // The rule is one unbroken line, so a span somebody else's group already
    // crosses cannot be drawn at all. Filling in around it leaves this group as
    // two stripes with theirs between — a walk found nyx's colour above and
    // below kade's, reading as two things that happen to share a hue rather
    // than as the one conversation it was claiming.
    //
    // This is where the line used to be drawn broken instead, on the grounds
    // that a declared message in the way keeps its own group. It still does:
    // what changed is that the group around it does not form, which is about
    // whether the claim can be drawn, not about which grade outranks.
    let crossed = false;
    for (let k = answering; k <= i; k++) {
      const held = groups.get(speech[k]!.id);
      if (held !== undefined && held !== group) {
        crossed = true;
        break;
      }
    }
    if (crossed) continue;

    if (open === undefined) {
      between.set(group, new Set([fold(previous.sender.nick), fold(message.sender.nick)]));
    }
    // Everything from the message being answered to the answer, because a line
    // with a neutral block in the middle of it is two rules. `ADDRESS_REACH` is
    // what keeps that claim small.
    for (let k = answering; k <= i; k++) {
      const spanned = speech[k]!;
      if (!groups.has(spanned.id)) groups.set(spanned.id, group);
    }
  }

  return groups;
}
