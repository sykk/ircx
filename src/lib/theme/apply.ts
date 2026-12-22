import { CLASSIC_THEME_ID, FALLBACK_THEME_ID } from "./load";
import { DEFAULT_DENSITY, densityTokens, type DensityId } from "./density";
import type { Overrides } from "./overrides";
import { fontTokens, resolveTypography, type TypographyChoices } from "./typography";
import type { Theme } from "./types";
import { applyUiStylesheet } from "./ui-css";

/** Mirrors src/components/shell/viewState.ts: a preference the backend has no
 * reason to know about lives next to the other window state. */
const STORAGE_KEY = "ircx.theme";

let applied: string[] = [];
/* A theme, a person's edits to it, a density and the two faces all write to the
 * same inline declaration on the root, and the first three state the same
 * tokens. */
let theme: Theme | null = null;
let overrides: Overrides = {};
let density: DensityId = DEFAULT_DENSITY;
let typography: TypographyChoices = {};

/** Writes the theme's tokens onto the root element. */
export function applyTheme(next: Theme | null): void {
  theme = next;
  paint();
}

/** The density overrides three of the theme's tokens; the rest of it stands. */
export function applyDensity(next: DensityId): void {
  density = next;
  paint();
}

/** The reader's face choices. */
export function applyTypography(next: TypographyChoices): void {
  typography = next;
  paint();
}

/** The whole record, every theme's edits at once. */
export function applyOverrides(next: Overrides): void {
  overrides = next;
  paint();
}

function paint(): void {
  const root = document.documentElement;
  /* The theme's own values, then whatever this person changed about that same
   * theme, then the density. */
  const edits = theme ? overrides[theme.id] : undefined;
  const tokens = {
    ...(theme?.tokens ?? {}),
    ...edits,
    ...densityTokens(density),
    ...fontTokens(resolveTypography(typography, theme?.manifest.faces)),
  };

  for (const name of applied) root.style.removeProperty(name);
  applied = Object.keys(tokens);
  for (const [name, value] of Object.entries(tokens)) {
    root.style.setProperty(name, value);
  }

  root.style.colorScheme = theme?.manifest.appearance ?? "dark";
  root.dataset.theme = theme?.id ?? FALLBACK_THEME_ID;
  applyUiStylesheet(theme?.uiStylesheet ?? "");
}

/* Built-in themes that no longer ship, and the one that took each one's place. */
const RETIRED_THEME_IDS: Readonly<Record<string, string>> = {
  "ircx-dark": FALLBACK_THEME_ID,
  "ircx-light": FALLBACK_THEME_ID,
  "ircx-glass": FALLBACK_THEME_ID,
  "ircx-frost": FALLBACK_THEME_ID,
  "ircx-violet": FALLBACK_THEME_ID,
  "ircx-paper": FALLBACK_THEME_ID,
  "ircx-terminal": CLASSIC_THEME_ID,
};

/** The id a theme goes by now: the one a retired built-in was replaced by, or the id itself. */
export function currentThemeId(id: string): string {
  return RETIRED_THEME_IDS[id] ?? id;
}

export function storedThemeId(): string | null {
  try {
    const stored = localStorage.getItem(STORAGE_KEY);
    const current = stored === null ? null : currentThemeId(stored);
    if (current !== stored && current !== null) localStorage.setItem(STORAGE_KEY, current);
    return current;
  } catch {
    return null;
  }
}

export function storeThemeId(id: string): void {
  try {
    localStorage.setItem(STORAGE_KEY, id);
  } catch {
    /* A window that cannot remember the theme still renders it. */
  }
}
