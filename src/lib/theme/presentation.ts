/** Mirrors the theme's own key: a preference the backend has no reason to know
 * about lives next to the other window state.
 *
 * The key holds the reader's choices and nothing else — see
 * `PresentationChoices`. It is a new key rather than a new shape under the old
 * one, because the old one held a whole `Presentation` and a record that held
 * every field could not otherwise be told from a reader who had set every
 * field. */
const STORAGE_KEY = "ircx.presentation.choices";

/** Where the whole `Presentation` was kept before the choices were. Read once,
 * converted by `choicesFromWhole`, and removed. */
const LEGACY_STORAGE_KEY = "ircx.presentation";

export type ClockFormat = "24h" | "24h-seconds" | "12h" | "12h-bare" | "off";

/** Where the clock is set relative to the spine and nickname. */
export type ClockSide = "before-spine" | "left" | "right";

export type TimelineAlign = "rail" | "center";
export type MessageSize = "13px" | "14px" | "15px" | "16px" | "18px";
export type TimelineMeasure = "narrow" | "theme" | "wide";
export type ClockEmphasis = "quiet" | "normal";
/** What colours a spine outside a group. A group always takes its opener's
 * hue; this is whether a run in none is neutral or takes its speaker's. */
export type SpineColors = "groups" | "speakers";

/**
 * What the timeline draws, as against what colour it draws it in.
 *
 * These are settings rather than tokens, and so not part of a theme.
 * src/lib/theme/overrides.ts gates a theme to the names in `REQUIRED_TOKENS`
 * exactly so a theme cannot restyle a component, and each of the settings below
 * changes what a component puts on the screen. They sit beside the density for
 * the reason the density sits apart from the theme: changing how the
 * conversation is set should not change its palette.
 */
export interface Presentation {
  /** The rule at the rail. It carries grouping and its hue names the group's
   * opener, so nothing else on the row says which conversation a block belongs
   * to — the two marks a mention keeps without it are the line above the run
   * and the tint on the row. */
  spine: boolean;
  /** Whether a run in no group keeps a neutral spine or takes its speaker's
   * nick colour. A group's hue is its opener's either way, so a conversation
   * still reads as one colour down the rail. */
  spineColors: SpineColors;
  clock: ClockFormat;
  /** The head of a run states who and when, and this is the order it states
   * them in. Either way the prose beneath starts under the name: a clock in
   * front opens a column of its own, and the lines of the run are set beside it
   * rather than under it, as a client with a timestamp column set them. */
  clockSide: ClockSide;
  /** `<nick>` at the head of a run, as clients that printed the name beside
   * every line wrote it. */
  nickBrackets: boolean;
  /** The head of a run's name in a fixed column at the rail, left of the
   * spine, instead of on its own line above the run. Right-aligned against
   * the spine and truncated rather than resized, for the reason the name on
   * every line is a prefix and not a column: a width that moved with each
   * block's longest name would move the spine with it. `clockSide` still
   * says where the clock sits, now relative to this column instead of the
   * one in the content area — before it, or after it and still before the
   * spine, there being no room left in the content area to hold it. */
  nickAtRail: boolean;
  /** Who said it and when, in front of every line, instead of once above the
   * run. The prefix sits in the flow of the prose rather than in a column of
   * its own — a column sized to the widest name in the block is what the head
   * of a run replaced, and it moved the left edge of the prose every time a
   * longer name spoke. */
  nickEveryLine: boolean;
  /** Sets the bounded conversation column against the rail or in the room left
   * between the sidebar and context panel. */
  align: TimelineAlign;
  /** A run containing one ordinary message writes its sender and clock in
   * front of the prose instead of spending a separate header line on them. */
  compactSingletons: boolean;
  messageSize: MessageSize;
  measure: TimelineMeasure;
  nickColors: boolean;
  clockEmphasis: ClockEmphasis;
  /** Draws the colour and emphasis codes a message arrived with, against the
   * theme's own tokens. Off strips them, which is what this client did before
   * the codes were drawn at all — and what a reader wants back the first time
   * somebody paints a channel. */
  ircFormatting: boolean;
}

export const DEFAULT_PRESENTATION: Presentation = {
  spine: true,
  spineColors: "groups",
  clock: "24h",
  clockSide: "right",
  nickBrackets: false,
  nickAtRail: false,
  nickEveryLine: false,
  align: "center",
  compactSingletons: false,
  messageSize: "14px",
  measure: "theme",
  nickColors: true,
  clockEmphasis: "normal",
  ircFormatting: true,
};

/**
 * The clock formats offered, what each one prints, and how wide it can print.
 *
 * The example is written out rather than computed because `formatClock` is in
 * the timeline, which is above this module; presentation.test.ts is below both
 * and asserts every example against it, so the two cannot drift.
 *
 * `columns` is the widest the format can be, in characters of the mono face it
 * is set in. It is not the example's length: the 12-hour formats do not pad the
 * hour, so the example prints a one-digit hour and half the day prints two. A
 * clock in front of the name opens a column the prose lines up behind, and that
 * column has to be the same width in every block or the left edge of the
 * conversation moves whenever the hour rolls over.
 */
export const CLOCK_FORMATS: readonly {
  id: ClockFormat;
  name: string;
  /** Null for the format that prints nothing. */
  example: string | null;
  /** Null where there is nothing to make room for. */
  columns: number | null;
}[] = [
  { id: "24h", name: "24-hour", example: "14:32", columns: 5 },
  { id: "24h-seconds", name: "24-hour with seconds", example: "14:32:07", columns: 8 },
  { id: "12h", name: "12-hour", example: "2:32 PM", columns: 8 },
  { id: "12h-bare", name: "12-hour, no suffix", example: "2:32", columns: 5 },
  { id: "off", name: "Off", example: null, columns: null },
];

export const CLOCK_SIDES: readonly { id: ClockSide; name: string }[] = [
  { id: "before-spine", name: "Before the spine" },
  { id: "left", name: "Before the nickname" },
  { id: "right", name: "After the nickname" },
];

export const TIMELINE_ALIGNS: readonly { id: TimelineAlign; name: string }[] = [
  { id: "center", name: "Centered" },
  { id: "rail", name: "At the rail" },
];

export const MESSAGE_SIZES: readonly { id: MessageSize; name: string }[] = [
  { id: "13px", name: "Small · 13px" },
  { id: "14px", name: "Default · 14px" },
  { id: "15px", name: "Large · 15px" },
  { id: "16px", name: "Larger · 16px" },
  { id: "18px", name: "Extra large · 18px" },
];

export const TIMELINE_MEASURES: readonly { id: TimelineMeasure; name: string }[] = [
  { id: "narrow", name: "Narrow" },
  { id: "theme", name: "Theme default" },
  { id: "wide", name: "Wide" },
];

export const CLOCK_EMPHASES: readonly { id: ClockEmphasis; name: string }[] = [
  { id: "quiet", name: "Quiet" },
  { id: "normal", name: "Normal" },
];

export const SPINE_COLORS: readonly { id: SpineColors; name: string }[] = [
  { id: "groups", name: "Conversations only" },
  { id: "speakers", name: "Every speaker" },
];

export function readingMeasure(measure: TimelineMeasure): string {
  if (measure === "narrow") return "520px";
  if (measure === "wide") return "680px";
  return "var(--timeline-measure)";
}

/**
 * The fields the reader has set, and only those.
 *
 * Stored sparse so that a value nobody chose can be told apart from one
 * somebody did: docs/design/themes.md has a theme supply timeline defaults
 * beneath the reader's choices, and a whole `Presentation` would state every
 * field as a choice and leave a theme nothing to say. A choice that happens to
 * equal the default is still a choice, and is kept.
 */
export type PresentationChoices = Partial<Presentation>;

interface FieldRule<T> {
  check: (value: unknown) => value is T;
  /** What the field may hold, in words for somebody holding a theme.json. */
  says: string;
}

const isBoolean: FieldRule<boolean> = {
  check: (value: unknown): value is boolean => typeof value === "boolean",
  says: "true or false",
};
const oneOf = <T extends string>(options: readonly { id: T }[]): FieldRule<T> => ({
  check: (value: unknown): value is T => options.some((option) => option.id === value),
  says: `one of ${options.map((option) => `"${option.id}"`).join(", ")}`,
});

/** What each field may hold. Typed over every key, so a field added to
 * `Presentation` without a rule here does not compile. */
const FIELD_RULES: { [K in keyof Presentation]: FieldRule<Presentation[K]> } = {
  spine: isBoolean,
  spineColors: oneOf(SPINE_COLORS),
  clock: oneOf(CLOCK_FORMATS),
  clockSide: oneOf(CLOCK_SIDES),
  nickBrackets: isBoolean,
  nickAtRail: isBoolean,
  nickEveryLine: isBoolean,
  align: oneOf(TIMELINE_ALIGNS),
  compactSingletons: isBoolean,
  messageSize: oneOf(MESSAGE_SIZES),
  measure: oneOf(TIMELINE_MEASURES),
  nickColors: isBoolean,
  clockEmphasis: oneOf(CLOCK_EMPHASES),
  ircFormatting: isBoolean,
};

const FIELDS = Object.keys(FIELD_RULES) as (keyof Presentation)[];

/**
 * The fields no theme may set, because they are the reader's alone
 * (docs/design/themes.md). The message size is an accessibility setting;
 * nick colours and mIRC formatting decide whether information other people
 * sent is drawn at all, not how it looks.
 */
export const READER_ONLY_FIELDS = ["messageSize", "nickColors", "ircFormatting"] as const;

type ReaderOnlyField = (typeof READER_ONLY_FIELDS)[number];

/** The reader's choices a theme could have supplied instead: everything but
 * the reader-only fields. What "use the theme's look" clears. */
export function themeableChoices(choices: PresentationChoices): ThemeTimeline {
  const kept: Record<string, unknown> = { ...choices };
  for (const field of READER_ONLY_FIELDS) delete kept[field];
  return kept as ThemeTimeline;
}

/** The reader's choices no theme can supply, which "use the theme's look"
 * keeps. */
export function readerOnlyChoices(choices: PresentationChoices): PresentationChoices {
  const kept: Record<string, unknown> = {};
  for (const field of READER_ONLY_FIELDS) {
    if (Object.hasOwn(choices, field)) kept[field] = choices[field];
  }
  return kept as PresentationChoices;
}

/** What a theme's `timeline` may say: a default for any field but the
 * reader's own, beneath whatever the reader chose. */
export type ThemeTimeline = Partial<Omit<Presentation, ReaderOnlyField>>;

/**
 * A theme's `timeline`, read field by field, with a problem for each field that
 * is wrong. Unlike `sanitiseChoices`, which quietly drops what it cannot use,
 * this names every refusal: the reader of a refusal here is the person holding
 * the theme.json that is wrong.
 */
export function parseThemeTimeline(raw: unknown): {
  timeline: ThemeTimeline;
  problems: string[];
} {
  if (raw === undefined) return { timeline: {}, problems: [] };
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) {
    return {
      timeline: {},
      problems: ['theme.json has a "timeline" that is not an object. Leave it out, or give it fields like { "spine": false }.'],
    };
  }

  const timeline: Record<string, unknown> = {};
  const problems: string[] = [];
  for (const [field, value] of Object.entries(raw as Record<string, unknown>)) {
    if ((READER_ONLY_FIELDS as readonly string[]).includes(field)) {
      problems.push(`theme.json sets "timeline.${field}", which is the reader's to choose. Leave it out.`);
      continue;
    }
    if (!Object.hasOwn(FIELD_RULES, field)) {
      problems.push(`theme.json has "timeline.${field}", which is not a timeline setting.`);
      continue;
    }
    const rule = FIELD_RULES[field as keyof Presentation];
    if (!rule.check(value)) {
      problems.push(`theme.json has "timeline.${field}": ${JSON.stringify(value)}. It must be ${rule.says}.`);
      continue;
    }
    timeline[field] = value;
  }
  return { timeline: timeline as ThemeTimeline, problems };
}

/**
 * The choices worth keeping, from anything at all.
 *
 * localStorage is a text file the user can edit, so what comes back is
 * untrusted input rather than what was written. Each field is judged on its
 * own: a blob with one unrecognised value keeps its neighbours, and the bad
 * one is dropped rather than replaced, so it falls through to the default
 * instead of being recorded as a choice nobody made.
 */
export function sanitiseChoices(raw: unknown): PresentationChoices {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return {};
  const held = raw as Record<string, unknown>;
  const kept: Record<string, unknown> = {};
  for (const field of FIELDS) {
    if (Object.hasOwn(held, field) && FIELD_RULES[field].check(held[field])) kept[field] = held[field];
  }
  return kept as PresentationChoices;
}

/** A whole setting from anything at all: the valid fields, and the default for
 * every other. */
export function sanitisePresentation(raw: unknown): Presentation {
  return { ...DEFAULT_PRESENTATION, ...sanitiseChoices(raw) };
}

/**
 * Choices recovered from a whole `Presentation`, written before the choices
 * were kept apart: the fields that differ from the default.
 *
 * Which fields of a whole record were chosen is not written down anywhere, so
 * this is the one reading that changes nothing on screen — a field equal to
 * the default resolves to the same value whether it is kept or not. What it
 * cannot recover is a reader who chose a value that happens to be the default;
 * once a theme supplies defaults, that field follows the theme instead.
 */
export function choicesFromWhole(whole: Presentation): PresentationChoices {
  const kept: Record<string, unknown> = {};
  for (const field of FIELDS) {
    if (whole[field] !== DEFAULT_PRESENTATION[field]) kept[field] = whole[field];
  }
  return kept as PresentationChoices;
}

/** What the timeline draws: the reader's choices over the theme's defaults,
 * over the app's. */
export function resolvePresentation(
  choices: PresentationChoices,
  theme: ThemeTimeline = {},
): Presentation {
  return { ...DEFAULT_PRESENTATION, ...theme, ...choices };
}

/** The reader's choices as the last session left them, converting the old
 * whole record the first time it is met. */
export function storedPresentationChoices(): PresentationChoices {
  try {
    const held = localStorage.getItem(STORAGE_KEY);
    if (held !== null) return sanitiseChoices(JSON.parse(held));

    const legacy = localStorage.getItem(LEGACY_STORAGE_KEY);
    if (legacy === null) return {};
    const choices = choicesFromWhole(sanitisePresentation(JSON.parse(legacy)));
    storePresentationChoices(choices);
    localStorage.removeItem(LEGACY_STORAGE_KEY);
    return choices;
  } catch {
    /* A blob that will not parse is a blob nobody can use, and losing a few
     * settings is better than a window that does not open. */
    return {};
  }
}

export function storePresentationChoices(choices: PresentationChoices): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(choices));
  } catch {
    /* A window that cannot remember the setting still renders at it. */
  }
}
