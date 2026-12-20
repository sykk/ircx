/** Mirrors the theme's own key: a preference the backend has no reason to know
 * about lives next to the other window state. Holds the reader's choices only,
 * under a new key for the reason presentation.ts gives for its own. */
const STORAGE_KEY = "ircx.typography.choices";

/** Where the whole `Typography` was kept before the choices were. */
const LEGACY_STORAGE_KEY = "ircx.typography";

export interface Face {
  id: string;
  name: string;
  /** Ends in a generic family, so a face nobody has installed still resolves to
   * something rather than to the browser's last resort. typography.test.ts
   * asserts it for every entry. */
  stack: string;
}

/**
 * The faces prose may be set in.
 *
 * A list rather than a box to type a family into. src/lib/theme/overrides.ts
 * keeps `--font-ui` and `--font-mono` out of a theme's reach on the argument
 * that an arbitrary value on the root element is a stylesheet-shaped hole; a
 * fixed list is the same door opened only as far as the reader needs it, and
 * nothing arbitrary reaches `setProperty`.
 *
 * `mono` is the terminal look — prose set in the same face as the identifiers —
 * which is what the classic and terminal themes name. It resolves to whichever mono face is
 * in force rather than naming one, so the two settings cannot disagree.
 */
export const PROSE_FACES: readonly Face[] = [
  {
    id: "inter",
    name: "Inter",
    stack: '"Inter", ui-sans-serif, system-ui, -apple-system, "Segoe UI", sans-serif',
  },
  { id: "system", name: "System UI", stack: 'system-ui, -apple-system, "Segoe UI", Roboto, sans-serif' },
  { id: "georgia", name: "Georgia", stack: 'Georgia, "Iowan Old Style", "Times New Roman", serif' },
  { id: "humanist", name: "Humanist sans", stack: '"Trebuchet MS", "Liberation Sans", sans-serif' },
  { id: "mono", name: "Same as mono", stack: "" },
];

export const MONO_FACES: readonly Face[] = [
  {
    id: "jetbrains",
    name: "JetBrains Mono",
    stack: '"JetBrains Mono", ui-monospace, "SF Mono", "Cascadia Code", monospace',
  },
  {
    id: "system",
    name: "System mono",
    stack: 'ui-monospace, "SF Mono", "Cascadia Code", Consolas, monospace',
  },
  { id: "liberation", name: "Liberation Mono", stack: '"Liberation Mono", "DejaVu Sans Mono", monospace' },
  { id: "courier", name: "Courier", stack: '"Courier New", Courier, monospace' },
];

/** What the window may be scaled to. Whole-window rather than a text size: the
 * app sets its type in px, so a root font-size moves nothing, and these go to
 * the webview's own zoom where every measurement scales together. */
export const ZOOM_LEVELS: readonly number[] = [0.8, 0.9, 1, 1.1, 1.25];

export interface Typography {
  prose: string;
  mono: string;
  zoom: number;
}

export const DEFAULT_TYPOGRAPHY: Typography = { prose: "inter", mono: "jetbrains", zoom: 1 };

function faceStack(faces: readonly Face[], id: string, fallback: string): string {
  return faces.find((face) => face.id === id)?.stack ?? fallback;
}

/** The two font properties, resolved. `mono` prose takes the mono stack, so
 * changing the mono face changes both at once. */
export function fontTokens(typography: Typography): Record<string, string> {
  const mono = faceStack(MONO_FACES, typography.mono, MONO_FACES[0]!.stack);
  const prose =
    typography.prose === "mono"
      ? mono
      : faceStack(PROSE_FACES, typography.prose, PROSE_FACES[0]!.stack);
  return { "--font-ui": prose, "--font-mono": mono };
}

/**
 * The fields the reader has set, and only those: the same shape and the same
 * reason as `PresentationChoices`. A theme may name faces beneath them
 * (docs/design/themes.md); a face the reader chose still wins.
 */
export type TypographyChoices = Partial<Typography>;

/** What a theme's `faces` may say. Never the window scale, which is an
 * accessibility setting somebody chose for their eyes. */
export type ThemeFaces = Partial<Pick<Typography, "prose" | "mono">>;

const knownProse = (value: unknown): value is string =>
  PROSE_FACES.some((face) => face.id === value);
const knownMono = (value: unknown): value is string => MONO_FACES.some((face) => face.id === value);
const knownZoom = (value: unknown): value is number => ZOOM_LEVELS.includes(value as number);

/** The choices worth keeping, from anything at all — localStorage is a text
 * file the user can edit. An unrecognised value is dropped on its own rather
 * than taking the other two down with it, and falls through to the default
 * instead of being recorded as a choice. */
export function sanitiseTypographyChoices(raw: unknown): TypographyChoices {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return {};
  const held = raw as Record<string, unknown>;
  const kept: TypographyChoices = {};
  if (knownProse(held.prose)) kept.prose = held.prose;
  if (knownMono(held.mono)) kept.mono = held.mono;
  if (knownZoom(held.zoom)) kept.zoom = held.zoom;
  return kept;
}

/** A whole setting from anything at all: the valid fields, and the default for
 * every other. */
export function sanitiseTypography(raw: unknown): Typography {
  return { ...DEFAULT_TYPOGRAPHY, ...sanitiseTypographyChoices(raw) };
}

/** Choices recovered from a whole `Typography` written before the choices
 * were kept apart: the fields that differ from the default. See
 * `choicesFromWhole` in presentation.ts for what this can and cannot recover. */
export function typographyChoicesFromWhole(whole: Typography): TypographyChoices {
  const kept: TypographyChoices = {};
  if (whole.prose !== DEFAULT_TYPOGRAPHY.prose) kept.prose = whole.prose;
  if (whole.mono !== DEFAULT_TYPOGRAPHY.mono) kept.mono = whole.mono;
  if (whole.zoom !== DEFAULT_TYPOGRAPHY.zoom) kept.zoom = whole.zoom;
  return kept;
}

/** The faces and scale in force: the reader's choices over the theme's faces,
 * over the app's. */
export function resolveTypography(choices: TypographyChoices, faces: ThemeFaces = {}): Typography {
  return { ...DEFAULT_TYPOGRAPHY, ...faces, ...choices };
}

/** A theme's `faces`, with a problem named for each field that is wrong. */
export function parseThemeFaces(raw: unknown): { faces: ThemeFaces; problems: string[] } {
  if (raw === undefined) return { faces: {}, problems: [] };
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) {
    return {
      faces: {},
      problems: ['theme.json has a "faces" that is not an object. Leave it out, or give it { "prose": "georgia" }.'],
    };
  }
  const faces: ThemeFaces = {};
  const problems: string[] = [];
  const offered = (list: readonly Face[]) => list.map((face) => `"${face.id}"`).join(", ");
  for (const [field, value] of Object.entries(raw as Record<string, unknown>)) {
    if (field === "prose") {
      if (knownProse(value)) faces.prose = value;
      else problems.push(`theme.json has "faces.prose": ${JSON.stringify(value)}. It must be one of ${offered(PROSE_FACES)}.`);
    } else if (field === "mono") {
      if (knownMono(value)) faces.mono = value;
      else problems.push(`theme.json has "faces.mono": ${JSON.stringify(value)}. It must be one of ${offered(MONO_FACES)}.`);
    } else if (field === "zoom") {
      problems.push('theme.json sets "faces.zoom". The window scale is the reader\'s to choose. Leave it out.');
    } else {
      problems.push(`theme.json has "faces.${field}", which is not a face. Only "prose" and "mono" are.`);
    }
  }
  return { faces, problems };
}

/** The reader's choices as the last session left them, converting the old
 * whole record the first time it is met. */
export function storedTypographyChoices(): TypographyChoices {
  try {
    const held = localStorage.getItem(STORAGE_KEY);
    if (held !== null) return sanitiseTypographyChoices(JSON.parse(held));

    const legacy = localStorage.getItem(LEGACY_STORAGE_KEY);
    if (legacy === null) return {};
    const choices = typographyChoicesFromWhole(sanitiseTypography(JSON.parse(legacy)));
    storeTypographyChoices(choices);
    localStorage.removeItem(LEGACY_STORAGE_KEY);
    return choices;
  } catch {
    return {};
  }
}

export function storeTypographyChoices(choices: TypographyChoices): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(choices));
  } catch {
    /* A window that cannot remember the face still renders in it. */
  }
}
