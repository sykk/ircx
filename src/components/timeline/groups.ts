import type { ChatMessage } from "@/types";

/** Which messages belong together, on the evidence of what people typed. */
type Grade = "declared" | "addressed";

export interface Group {
  /** The id of the message that opened it, and the group's identity. */
  id: string;
  grade: Grade;
  /** Declared only. */
  name: string | null;
  /** Whose nick colours the rule: whoever opened the group. */
  opener: string;
}

/** A bracket at the head of a line, bounded so a message opening with a long
 * quotation is not read as a topic. */
const DECLARED = /^\[([^\]\n]{1,24})\]\s+/;

/** `nick:` or `nick,` at the head of a line. */
const ADDRESSED = /^([A-Za-z0-9_[\]\\`^{}|-]{2,16})[:,]\s/;

/** How much other talk a group's rule may reach over to take in the message being answered. */
const ADDRESS_REACH = 3;

/** Silence that ends a declared group. */
const DECLARED_GAP_MS = 5 * 60 * 1000;

/** The topic a sender declared, or null. */
export function declaredName(text: string): string | null {
  return DECLARED.exec(text)?.[1]?.trim() || null;
}

/** What to draw for a message: its own text, less a bracket that has become the
 * group's name and would otherwise be printed twice. */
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

/** Every message that belongs to a group, mapped to the group it belongs to. */
export function assignGroups(
  messages: readonly ChatMessage[],
  members: readonly string[] = [],
): Map<string, Group> {
  const present = new Set(members.map(fold));
  const groups = new Map<string, Group>();
  const speech = messages.filter(isSpeech);

  // Declared.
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
      // The conversation stopped and something else started.
      declaring = null;
    }
    if (declaring !== null) groups.set(message.id, declaring);
    previous = message;
  }

  // Addressed.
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
    // there.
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
    // crosses cannot be drawn at all.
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
    // with a neutral block in the middle of it is two rules.
    for (let k = answering; k <= i; k++) {
      const spanned = speech[k]!;
      if (!groups.has(spanned.id)) groups.set(spanned.id, group);
    }
  }

  return groups;
}
