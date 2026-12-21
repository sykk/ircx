import type { ClassicTheme } from "./classic";
import type { ThemeTimeline } from "./presentation";
import type { ThemeFaces } from "./typography";

export type Appearance = "light" | "dark";

/** How a theme writes the conversation out: as runs of prose, or one line per
 * event from the formats in its `classic` section. docs/design/themes.md. */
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
  /** How a classic theme writes each line, every format it left out filled in
   * from the defaults. Null for a modern theme, which has no lines to write. */
  classic: ClassicTheme | null;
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
