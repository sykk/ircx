import type { ThemeTimeline } from "./presentation";
import type { ThemeFaces } from "./typography";

export type Appearance = "light" | "dark";

/** How a theme writes the conversation out: as runs of prose, or one line per
 * event. docs/design/themes.md. Only `modern` is drawn so far; a `classic`
 * theme loads and is drawn as `modern` until the classic timeline exists. */
export type ThemeKind = "modern" | "classic";

/** `theme.json`. Everything the picker shows, plus the one thing a stylesheet
 * cannot say for itself: whether the window's native widgets should be drawn
 * light or dark. */
export interface ThemeManifest {
  name: string;
  author: string;
  version: string;
  appearance: Appearance;
  /** `modern` when theme.json leaves it out, so every theme written before
   * the field existed keeps working. */
  kind: ThemeKind;
  /** Timeline defaults, beneath the reader's choices. Empty when theme.json
   * leaves it out. */
  timeline: ThemeTimeline;
  /** Faces from the lists in typography.ts, beneath the reader's choices.
   * Empty when theme.json leaves it out. */
  faces: ThemeFaces;
}

/** A theme that passed validation. `tokens` maps `--surface-base` to its
 * value; `uiStylesheet` holds optional rules from ui.css for animations and
 * layout tweaks scoped with `[data-theme]` and `[data-ui]`. */
export interface Theme {
  id: string;
  manifest: ThemeManifest;
  tokens: Record<string, string>;
  uiStylesheet: string;
}

export type ThemeLoad =
  | { ok: true; theme: Theme }
  | { ok: false; id: string; problems: string[] };
