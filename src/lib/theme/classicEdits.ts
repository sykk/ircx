import {
  CLASSIC_EVENTS,
  formatText,
  parseClassic,
  type ClassicEvent,
  type ClassicMarker,
  type ClassicNick,
  type ClassicTheme,
  type ClassicWrap,
} from "./classic";

/** Beside the token edits, and for the same reason: what a person changed about
 * a theme is a preference the backend has no reason to know about. */
const STORAGE_KEY = "ircx.theme.classic";

/** What a person changed about how one classic theme writes its lines, in the
 * shape of `theme.json`'s `classic` section and only the parts they changed.
 * Saving the look as a theme writes this out as it stands. */
export interface ClassicEdits {
  nick?: ClassicNick;
  wrap?: ClassicWrap;
  marker?: ClassicMarker;
  /** "" draws no prompt. */
  prompt?: string;
  brackets?: boolean;
  formats?: Partial<Record<ClassicEvent, string>>;
}

/** Keyed by theme, as token edits are: a line is written against the rest of
 * its theme's lines, not against whichever classic theme is in force. */
export type ClassicEditsByTheme = Record<string, ClassicEdits>;

/** What each line is called where a reader meets it. */
export const EVENT_NAMES: Record<ClassicEvent, string> = {
  message: "Message",
  action: "/me",
  notice: "Notice",
  join: "Join",
  part: "Part",
  quit: "Quit",
  nick: "Nickname change",
  topic: "Topic",
  mode: "Mode",
  kick: "Kick",
  day: "New day",
  digest: "Many joins and parts",
};

/**
 * A theme's classic section with the reader's edits over it.
 *
 * Held against the edits it was made from, because every row of a timeline
 * asks, and the answer has to be the same object for as long as nothing
 * changed.
 */
const merged = new WeakMap<ClassicEdits, { base: ClassicTheme; result: ClassicTheme }>();

export function withClassicEdits(
  base: ClassicTheme,
  edits: ClassicEdits | undefined,
): ClassicTheme {
  if (edits === undefined) return base;
  const held = merged.get(edits);
  if (held !== undefined && held.base === base) return held.result;

  const { classic } = parseClassic(edits);
  const result: ClassicTheme = { ...base, formats: { ...base.formats } };
  if (edits.nick !== undefined) result.nick = classic.nick;
  if (edits.wrap !== undefined) result.wrap = classic.wrap;
  if (edits.marker !== undefined) result.marker = classic.marker;
  if (edits.prompt !== undefined) result.prompt = classic.prompt;
  if (edits.brackets !== undefined) result.brackets = classic.brackets;
  for (const event of CLASSIC_EVENTS) {
    if (edits.formats?.[event] !== undefined) result.formats[event] = classic.formats[event];
  }
  merged.set(edits, { base, result });
  return result;
}

/** `edits` with `change` over them, less whatever then says the same as the
 * theme: putting a line back by hand is the same as never having changed it. */
export function changeClassicEdits(
  base: ClassicTheme,
  edits: ClassicEdits,
  change: ClassicEdits,
): ClassicEdits {
  const next: ClassicEdits = { ...edits, ...change };
  const formats = { ...edits.formats, ...change.formats };

  if (JSON.stringify(next.nick) === JSON.stringify(base.nick)) delete next.nick;
  if (next.wrap === base.wrap) delete next.wrap;
  if (next.marker === base.marker) delete next.marker;
  if (next.brackets === base.brackets) delete next.brackets;
  if (next.prompt === formatText(base.prompt ?? [])) delete next.prompt;
  for (const event of CLASSIC_EVENTS) {
    if (formats[event] === formatText(base.formats[event])) delete formats[event];
  }
  if (Object.keys(formats).length > 0) next.formats = formats;
  else delete next.formats;
  return next;
}

/** The edits, in words, one entry per thing the reader would call a change. */
export function classicChanges(edits: ClassicEdits): string[] {
  const changes: string[] = [];
  for (const event of CLASSIC_EVENTS) {
    if (edits.formats?.[event] !== undefined) {
      const name = EVENT_NAMES[event];
      changes.push(`${name.charAt(0).toLowerCase()}${name.slice(1)} line`);
    }
  }
  if (edits.nick !== undefined) changes.push("nickname place");
  if (edits.wrap !== undefined) changes.push("long lines");
  if (edits.marker !== undefined) changes.push("unread line");
  if (edits.prompt !== undefined) changes.push("prompt");
  if (edits.brackets !== undefined) changes.push("status bar brackets");
  return changes;
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** The edits worth using, from anything at all: localStorage and an imported
 * profile are both files a person can write in. Each part has to be one a
 * theme.json could have held, and one that is not is dropped on its own. */
export function sanitiseClassicEdits(raw: unknown): ClassicEditsByTheme {
  const kept: ClassicEditsByTheme = {};
  if (!isRecord(raw)) return kept;

  for (const [themeId, held] of Object.entries(raw)) {
    /* Assigning `__proto__` replaces the record's prototype. */
    if (themeId === "__proto__" || !isRecord(held)) continue;

    const edits: Record<string, unknown> = {};
    for (const key of ["nick", "wrap", "marker", "prompt", "brackets"]) {
      if (held[key] === undefined) continue;
      if (parseClassic({ [key]: held[key] }).problems.length === 0) edits[key] = held[key];
    }
    if (isRecord(held.formats)) {
      const formats: Record<string, unknown> = {};
      for (const event of CLASSIC_EVENTS) {
        const format = held.formats[event];
        if (format === undefined) continue;
        if (parseClassic({ formats: { [event]: format } }).problems.length === 0)
          formats[event] = format;
      }
      if (Object.keys(formats).length > 0) edits.formats = formats;
    }
    if (Object.keys(edits).length > 0) kept[themeId] = edits as ClassicEdits;
  }
  return kept;
}

export function storedClassicEdits(): ClassicEditsByTheme {
  try {
    const held = localStorage.getItem(STORAGE_KEY);
    return held === null ? {} : sanitiseClassicEdits(JSON.parse(held));
  } catch {
    return {};
  }
}

export function storeClassicEdits(next: ClassicEditsByTheme): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  } catch {
    /* A window that cannot remember an edit still shows it. */
  }
}
