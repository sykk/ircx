import { tokenProblem } from "./parse";
import { CLASSIC_TOKENS } from "./classic";
import { REQUIRED_TOKENS } from "./tokens";

/** Mirrors the theme's own key: a preference the backend has no reason to know
 * about lives next to the other window state. */
const STORAGE_KEY = "ircx.theme.overrides";

/** What a person changed about a theme, keyed by the theme it belongs to and then by token. */
export type Overrides = Record<string, Record<string, string>>;

const ALLOWED = new Set([...REQUIRED_TOKENS, ...CLASSIC_TOKENS]);

/** The overrides worth painting, from anything at all. */
export function sanitiseOverrides(raw: unknown): Overrides {
  const kept: Overrides = {};
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return kept;

  for (const [themeId, edits] of Object.entries(raw as Record<string, unknown>)) {
    /* Assigning `__proto__` replaces the record's prototype instead of adding
     * an entry to it, so the edits would be silently unreachable rather than
     * refused. */
    if (themeId === "__proto__") continue;
    if (typeof edits !== "object" || edits === null || Array.isArray(edits)) continue;

    const tokens: Record<string, string> = {};
    for (const [token, value] of Object.entries(edits as Record<string, unknown>)) {
      if (!ALLOWED.has(token)) continue;
      if (typeof value !== "string") continue;
      const trimmed = value.trim();
      if (trimmed === "" || tokenProblem(token, trimmed)) continue;
      tokens[token] = trimmed;
    }
    kept[themeId] = tokens;
  }

  return kept;
}

/** What the last session left, or nothing. */
export function storedOverrides(): Overrides {
  try {
    const held = localStorage.getItem(STORAGE_KEY);
    return held === null ? {} : sanitiseOverrides(JSON.parse(held));
  } catch {
    return {};
  }
}

export function storeOverrides(next: Overrides): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  } catch {
    /* A window that cannot remember an edit still shows it. */
  }
}
