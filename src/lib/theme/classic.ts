/**
 * The classic kind's output rules: one line per event, written from a format
 * string a theme carries in `theme.json`'s `classic` section.
 * docs/design/themes.md, "The classic kind".
 *
 * A format is text and field names and nothing else. The grammar is closed so
 * that a theme decides what words a line is made of, and only a token decides
 * what colour any of them is: a format cannot carry a colour, a class, markup
 * or a URL, and anything that looks like an attempt to is refused by name.
 */

/** Every event a classic timeline writes a line for. `digest` is the one line
 * a long run of comings and goings folds into. */
export const CLASSIC_EVENTS = [
  "message",
  "action",
  "notice",
  "join",
  "part",
  "quit",
  "nick",
  "topic",
  "mode",
  "kick",
  "day",
  "digest",
] as const;
export type ClassicEvent = (typeof CLASSIC_EVENTS)[number];

/** The fields a format may name. Each is drawn in a role of its own: a format
 * says `{userhost}` and the host colour follows, rather than saying a colour. */
export const CLASSIC_FIELDS = [
  "time",
  "date",
  "nick",
  "mode",
  "userhost",
  "channel",
  "text",
  "reason",
  "newnick",
  "target",
  "modes",
] as const;
export type ClassicField = (typeof CLASSIC_FIELDS)[number];

/** The roles a literal may be drawn in, as `{prefix:-!-}`. */
export const CLASSIC_ROLES = ["prefix", "event", "dim", "bracket"] as const;
export type ClassicRole = (typeof CLASSIC_ROLES)[number];

/** A line format, or the composer's prompt, which is read by the same grammar
 * and may name only the conversation it is typed into. */
export type FormatKind = ClassicEvent | "prompt";

/** Which fields mean anything on which line. A field outside its event's set
 * would always print nothing, which is a mistake in the theme worth naming
 * rather than a blank worth drawing. */
export const FIELDS_FOR: Record<FormatKind, readonly ClassicField[]> = {
  message: ["time", "nick", "mode", "text"],
  action: ["time", "nick", "mode", "text"],
  notice: ["time", "nick", "mode", "text"],
  join: ["time", "nick", "userhost", "channel"],
  part: ["time", "nick", "userhost", "channel", "reason"],
  quit: ["time", "nick", "userhost", "reason"],
  nick: ["time", "nick", "userhost", "newnick"],
  topic: ["time", "nick", "channel", "text"],
  mode: ["time", "nick", "channel", "modes"],
  kick: ["time", "nick", "channel", "target", "reason"],
  day: ["date"],
  digest: ["time", "text"],
  prompt: ["target"],
};

export type Segment =
  | { kind: "literal"; text: string }
  | { kind: "field"; field: ClassicField }
  | { kind: "role"; role: ClassicRole; text: string };

/** The nickname inline in the line, or right-aligned in a column of fixed
 * width with an optional rule after it. */
export type ClassicNick = "inline" | { column: number; separator: string };
/** Where a wrapped line continues: under the text, under the nick, or back at
 * the left edge. */
export type ClassicWrap = "hang-text" | "hang-time" | "none";
/** How the read marker is drawn. What it says does not change. */
export type ClassicMarker = "rule" | "dashes" | "label";

export interface ClassicTheme {
  nick: ClassicNick;
  wrap: ClassicWrap;
  marker: ClassicMarker;
  formats: Record<ClassicEvent, Segment[]>;
  /** Drawn in the composer before the input, `{target}` being the
   * conversation. Null draws nothing, which is the default. */
  prompt: Segment[] | null;
  /** Each status-bar item in `[ ]`. The items, their order and what they say
   * do not change. */
  brackets: boolean;
}

/** irssi's default theme, near enough, and the format every event falls back
 * to when a theme leaves it out. */
export const DEFAULT_FORMATS: Record<ClassicEvent, string> = {
  message: "{time} <{mode}{nick}> {text}",
  action: "{time} {event:*} {nick} {text}",
  notice: "{time} -{nick}- {text}",
  join: "{time} {prefix:-!-} {nick} [{userhost}] has joined {channel}",
  part: "{time} {prefix:-!-} {nick} [{userhost}] has left {channel} [{reason}]",
  quit: "{time} {prefix:-!-} {nick} [{userhost}] has quit [{reason}]",
  nick: "{time} {prefix:-!-} {nick} is now known as {newnick}",
  topic: "{time} {prefix:-!-} {nick} changed the topic of {channel} to: {text}",
  mode: "{time} {prefix:-!-} mode/{channel} [{modes}] by {nick}",
  kick: "{time} {prefix:-!-} {target} was kicked from {channel} by {nick} [{reason}]",
  day: "{prefix:---} Day changed {date}",
  digest: "{time} {prefix:-!-} {text}",
};

/** What server and client output is written with. Not a theme's to change:
 * a format covers only what the timeline already draws, and a MOTD line or
 * `/help` output is text the client is quoting, not an event it describes. */
export const SERVER_FORMAT = "{time} {prefix:-!-} {text}";

/** Longest a nick column may be, in characters. Beyond this a column is no
 * longer a column but most of the line. */
export const NICK_COLUMN_MAX = 24;
export const NICK_COLUMN_MIN = 4;
export const SEPARATOR_MAX = 3;

/**
 * Splits one format into segments, or says what is wrong with it.
 *
 * `{{` and `}}` are a literal brace, so a theme can still write one.
 */
export function parseFormat(
  format: string,
  event: FormatKind,
): { segments: Segment[] } | { problem: string } {
  const segments: Segment[] = [];
  const allowed = FIELDS_FOR[event];
  let literal = "";
  let at = 0;

  const flush = () => {
    if (literal !== "") segments.push({ kind: "literal", text: literal });
    literal = "";
  };

  while (at < format.length) {
    const char = format[at]!;
    if (char === "{" && format[at + 1] === "{") {
      literal += "{";
      at += 2;
      continue;
    }
    if (char === "}" && format[at + 1] === "}") {
      literal += "}";
      at += 2;
      continue;
    }
    if (char === "}") {
      return { problem: `a "}" closes nothing. Write "}}" for a brace.` };
    }
    if (char !== "{") {
      literal += char;
      at += 1;
      continue;
    }

    const end = format.indexOf("}", at + 1);
    if (end === -1)
      return { problem: `a "{" is never closed. Write "{{" for a brace.` };
    const inner = format.slice(at + 1, end);
    if (inner.includes("{"))
      return { problem: `"{${inner}}" opens a brace inside another.` };
    at = end + 1;
    flush();

    const colon = inner.indexOf(":");
    if (colon === -1) {
      const field = inner as ClassicField;
      if (!(CLASSIC_FIELDS as readonly string[]).includes(field)) {
        return {
          problem: `"{${inner}}" is not a field. Fields are ${CLASSIC_FIELDS.join(", ")}.`,
        };
      }
      if (!allowed.includes(field)) {
        return {
          problem: `"{${inner}}" means nothing on a ${event} line. It can use ${allowed.join(", ")}.`,
        };
      }
      segments.push({ kind: "field", field });
      continue;
    }

    const role = inner.slice(0, colon) as ClassicRole;
    const text = inner.slice(colon + 1);
    if (!(CLASSIC_ROLES as readonly string[]).includes(role)) {
      return {
        problem: `"{${inner}}" names "${role}", which is not a role. Roles are ${CLASSIC_ROLES.join(", ")}.`,
      };
    }
    if (text === "")
      return { problem: `"{${inner}}" has nothing to draw in its role.` };
    segments.push({ kind: "role", role, text });
  }

  flush();
  if (!segments.some((segment) => segment.kind !== "literal")) {
    return {
      problem:
        "it names no field and no role, so it would print the same words for every line.",
    };
  }
  return { segments };
}

/** Writes text so that `parseFormat` reads it back as text. */
export function escapeLiteral(text: string): string {
  return text.replaceAll("{", "{{").replaceAll("}", "}}");
}

/** The format these segments were read from. */
export function formatText(segments: readonly Segment[]): string {
  return segments
    .map((segment) => {
      if (segment.kind === "literal") return escapeLiteral(segment.text);
      if (segment.kind === "field") return `{${segment.field}}`;
      return `{${segment.role}:${segment.text}}`;
    })
    .join("");
}

function defaultFormats(): Record<ClassicEvent, Segment[]> {
  const formats = {} as Record<ClassicEvent, Segment[]>;
  for (const event of CLASSIC_EVENTS) {
    const parsed = parseFormat(DEFAULT_FORMATS[event], event);
    if ("problem" in parsed)
      throw new Error(`built-in ${event} format: ${parsed.problem}`);
    formats[event] = parsed.segments;
  }
  return formats;
}

export const DEFAULT_CLASSIC: ClassicTheme = {
  nick: "inline",
  wrap: "hang-text",
  marker: "rule",
  formats: defaultFormats(),
  prompt: null,
  brackets: false,
};

export const SERVER_SEGMENTS: Segment[] = (() => {
  const parsed = parseFormat(SERVER_FORMAT, "digest");
  if ("problem" in parsed) throw new Error(`server format: ${parsed.problem}`);
  return parsed.segments;
})();

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/**
 * `theme.json`'s `classic` section. Anything left out takes the default, so a
 * theme writes only the lines it wants to change.
 */
export function parseClassic(raw: unknown): {
  classic: ClassicTheme;
  problems: string[];
} {
  const problems: string[] = [];
  const classic: ClassicTheme = {
    ...DEFAULT_CLASSIC,
    formats: { ...DEFAULT_CLASSIC.formats },
  };
  if (raw === undefined) return { classic, problems };
  if (!isRecord(raw)) {
    return {
      classic,
      problems: ['theme.json has "classic" that is not an object.'],
    };
  }

  for (const key of Object.keys(raw)) {
    if (!["nick", "wrap", "marker", "formats", "prompt", "brackets"].includes(key)) {
      problems.push(
        `theme.json has "classic.${key}", which ircx does not read. It takes nick, wrap, marker, formats, prompt and brackets.`,
      );
    }
  }

  if (raw.nick !== undefined) {
    const nick = raw.nick;
    if (nick === "inline") classic.nick = "inline";
    else if (isRecord(nick) && Number.isInteger(nick.column)) {
      const column = nick.column as number;
      const separator = nick.separator ?? "";
      if (column < NICK_COLUMN_MIN || column > NICK_COLUMN_MAX) {
        problems.push(
          `theme.json has "classic.nick.column": ${column}. It must be from ${NICK_COLUMN_MIN} to ${NICK_COLUMN_MAX} characters.`,
        );
      } else if (
        typeof separator !== "string" ||
        [...separator].length > SEPARATOR_MAX
      ) {
        problems.push(
          `theme.json has "classic.nick.separator" that is not a string of up to ${SEPARATOR_MAX} characters.`,
        );
      } else {
        classic.nick = { column, separator };
      }
    } else {
      problems.push(
        'theme.json has "classic.nick" that is neither "inline" nor { "column": <number>, "separator": "<text>" }.',
      );
    }
  }

  const oneOf = <T extends string>(
    key: string,
    value: unknown,
    options: readonly T[],
  ): T | null => {
    if (value === undefined) return null;
    if ((options as readonly unknown[]).includes(value)) return value as T;
    problems.push(
      `theme.json has "classic.${key}": ${JSON.stringify(value)}. It must be one of ${options.join(", ")}.`,
    );
    return null;
  };
  classic.wrap =
    oneOf("wrap", raw.wrap, ["hang-text", "hang-time", "none"] as const) ??
    classic.wrap;
  classic.marker =
    oneOf("marker", raw.marker, ["rule", "dashes", "label"] as const) ??
    classic.marker;

  if (raw.brackets !== undefined) {
    if (typeof raw.brackets === "boolean") classic.brackets = raw.brackets;
    else problems.push('theme.json has "classic.brackets" that is not true or false.');
  }

  if (raw.prompt !== undefined) {
    if (typeof raw.prompt !== "string") {
      problems.push('theme.json has "classic.prompt" that is not a string.');
    } else if (raw.prompt !== "") {
      const parsed = parseFormat(raw.prompt, "prompt");
      if ("problem" in parsed) problems.push(`theme.json's "classic.prompt" cannot be read: ${parsed.problem}`);
      else classic.prompt = parsed.segments;
    }
  }

  if (raw.formats !== undefined) {
    if (!isRecord(raw.formats)) {
      problems.push('theme.json has "classic.formats" that is not an object.');
    } else {
      for (const [event, format] of Object.entries(raw.formats)) {
        if (!(CLASSIC_EVENTS as readonly string[]).includes(event)) {
          problems.push(
            `theme.json has a format for "${event}", which is not a line ircx writes. It writes ${CLASSIC_EVENTS.join(", ")}.`,
          );
          continue;
        }
        if (typeof format !== "string") {
          problems.push(
            `theme.json has "classic.formats.${event}" that is not a string.`,
          );
          continue;
        }
        const parsed = parseFormat(format, event as ClassicEvent);
        if ("problem" in parsed) {
          problems.push(
            `theme.json's "classic.formats.${event}" cannot be read: ${parsed.problem}`,
          );
        } else {
          classic.formats[event as ClassicEvent] = parsed.segments;
        }
      }
    }
  }

  return { classic, problems };
}

/** The tokens a classic line is drawn in, which a classic theme must define and
 * a modern one need not: nothing outside a classic timeline reads them. */
export const CLASSIC_TOKENS: readonly string[] = [
  "--classic-prefix",
  "--classic-event",
  "--classic-dim",
  "--classic-bracket",
  "--classic-host",
  "--classic-channel",
  "--member-op",
  "--member-voice",
  "--classic-bar",
  "--classic-bar-text",
];

/** What a role is drawn in. */
export const ROLE_COLOR: Record<ClassicRole, string> = {
  prefix: "var(--classic-prefix)",
  event: "var(--classic-event)",
  dim: "var(--classic-dim)",
  bracket: "var(--classic-bracket)",
};

/** The colour a membership prefix is drawn in: ops and voice have tokens of
 * their own, the rarer ranks share the dim one. */
export function modeColor(mode: string): string {
  if (mode === "@" || mode === "~" || mode === "&") return "var(--member-op)";
  if (mode === "+" || mode === "%") return "var(--member-voice)";
  return "var(--classic-dim)";
}

/** One IRC line, taken apart only as far as a classic line needs: the source's
 * user and host, and the parameters. Tags are skipped. */
export function splitRawLine(
  raw: string,
): { nick: string; userhost: string; params: string[] } | null {
  let rest = raw.trim();
  if (rest.startsWith("@")) {
    const space = rest.indexOf(" ");
    if (space === -1) return null;
    rest = rest.slice(space + 1).trimStart();
  }
  let nick = "";
  let userhost = "";
  if (rest.startsWith(":")) {
    const space = rest.indexOf(" ");
    if (space === -1) return null;
    const source = rest.slice(1, space);
    rest = rest.slice(space + 1).trimStart();
    const bang = source.indexOf("!");
    nick = bang === -1 ? source : source.slice(0, bang);
    userhost = bang === -1 ? "" : source.slice(bang + 1);
  }
  const trailingAt = rest.indexOf(" :");
  const head = trailingAt === -1 ? rest : rest.slice(0, trailingAt);
  const words = head.split(" ").filter((word) => word !== "");
  if (words.length === 0) return null;
  const params = words.slice(1);
  if (trailingAt !== -1) params.push(rest.slice(trailingAt + 2));
  else if (params.length > 0 && params.at(-1)!.startsWith(":"))
    params[params.length - 1] = params.at(-1)!.slice(1);
  return { nick, userhost, params };
}

const BRACKETS = new Set(["[", "]", "(", ")", "<", ">"]);

/**
 * Drops what an empty field leaves behind: the brackets round it and the space
 * in front of them, so `has quit [{reason}]` with no reason reads `has quit`
 * and not `has quit []`. Only brackets go — `<{mode}{nick}>` keeps its `<`.
 */
export function trimEmpty(
  parts: { segment: Segment; text: string }[],
): { segment: Segment; text: string }[] {
  const out = parts.map((part) => ({ ...part }));
  out.forEach((part, index) => {
    if (part.segment.kind !== "field" || part.text !== "") return;
    const before = out[index - 1];
    const after = out[index + 1];
    const opens =
      before?.segment.kind === "literal" &&
      BRACKETS.has(before.text.at(-1) ?? "");
    const closes =
      after?.segment.kind === "literal" && BRACKETS.has(after.text[0] ?? "");
    if (!opens || !closes) return;
    before.text = before.text.slice(0, -1).replace(/\s+$/, "");
    after.text = after.text.slice(1);
  });
  return out;
}
