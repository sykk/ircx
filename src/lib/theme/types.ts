import type { ClassicTheme } from "./classic";
import type { ThemeTimeline } from "./presentation";
import type { ThemeFaces } from "./typography";

export type Appearance = "light" | "dark";

/** How a theme writes the conversation out: as runs of prose, or one line per
 * event from the formats in its `classic` section. */
export type ThemeKind = "modern" | "classic";

/** `theme.json`. */
export interface ThemeManifest {
  name: string;
  author: string;
  version: string;
  appearance: Appearance;
  /** `modern` when theme.json leaves it out, so every theme written before
   * the field existed keeps working. */
  kind: ThemeKind;
  /** Timeline defaults, beneath the reader's choices. */
  timeline: ThemeTimeline;
  /** Faces from the lists in typography.ts, beneath the reader's choices. */
  faces: ThemeFaces;
  /** How a classic theme writes each line, every format it left out filled in from the defaults. */
  classic: ClassicTheme | null;
}

/** A theme that passed validation. */
export interface Theme {
  id: string;
  manifest: ThemeManifest;
  tokens: Record<string, string>;
  uiStylesheet: string;
}

export type ThemeLoad =
  | { ok: true; theme: Theme }
  | { ok: false; id: string; problems: string[] };
