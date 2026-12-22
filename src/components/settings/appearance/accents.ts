import type { Appearance } from "@/lib/theme";

/** The accents offered as one click, and what each one writes. */
export interface Accent {
  name: string;
  /** `--accent` itself, and the colour the swatch is drawn in. */
  base: string;
  /** `--accent-hover` on a dark theme. */
  lift: string;
  /** `--accent-hover` on a light one, where it has to go the other way. */
  drop: string;
}

export const ACCENTS: readonly Accent[] = [
  { name: "Sky", base: "#4493f8", lift: "#58a6ff", drop: "#1f6feb" },
  { name: "Jade", base: "#3fb950", lift: "#56d364", drop: "#238636" },
  { name: "Violet", base: "#a371f7", lift: "#bc8cff", drop: "#8250df" },
  { name: "Rose", base: "#f778ba", lift: "#ff9bce", drop: "#bf3989" },
  { name: "Amber", base: "#e3963f", lift: "#f0b072", drop: "#bb7526" },
  { name: "Gold", base: "#d5b60a", lift: "#e8ca31", drop: "#9e7b06" },
  { name: "Slate", base: "#8b949e", lift: "#a8b1bb", drop: "#6e7781" },
];

/** The three token values an accent sets on a theme of this appearance. */
export function accentTokens(accent: Accent, appearance: Appearance): Record<string, string> {
  return {
    "--accent": accent.base,
    "--accent-hover": appearance === "light" ? accent.drop : accent.lift,
    "--accent-muted": `${accent.base}33`,
  };
}
