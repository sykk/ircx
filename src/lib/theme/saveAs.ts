import type { ThemeSource } from "@/types";
import { classicChanges, type ClassicEdits } from "./classicEdits";
import { DEFAULT_DENSITY, densityTokens, type DensityId } from "./density";
import { loadTheme } from "./load";
import {
  resolvePresentation,
  themeableChoices,
  type Presentation,
  type PresentationChoices,
} from "./presentation";
import { TOKEN_CATALOGUE } from "./tokens";
import { resolveTypography, type ThemeFaces, type TypographyChoices } from "./typography";
import type { Theme } from "./types";

/** Everything the reader has laid over a theme that a theme could have said
 * itself. The rest of their settings — text size, nick colours, mIRC
 * formatting, scale — stay theirs and are not part of a look. */
export interface Look {
  /** Token edits to this theme. */
  edits: Readonly<Record<string, string>>;
  /** Changes to how this theme writes its lines, where it is a classic one. */
  lines: ClassicEdits;
  choices: PresentationChoices;
  typography: TypographyChoices;
  density: DensityId;
}

const FIELD_NAMES: Record<keyof ReturnType<typeof themeableChoices>, string> = {
  spine: "spine",
  spineColors: "spine colour",
  clock: "timestamp",
  clockSide: "timestamp place",
  clockEmphasis: "timestamp emphasis",
  nickBrackets: "nickname brackets",
  nickAtRail: "nickname at the rail",
  nickEveryLine: "nickname on every line",
  align: "conversation position",
  compactSingletons: "compact runs",
  measure: "line width",
};

const ACCENT_TOKENS = ["--accent", "--accent-hover", "--accent-muted"];

/** What the reader changed, in words, one entry per thing they would call a
 * change. A choice that matches the theme is left out, because nothing on the
 * screen differs for it; an accent is one change though it writes three
 * tokens, and so is the nickname palette. */
export function lookChanges(theme: Theme, look: Look): string[] {
  const changes: string[] = [];

  const edited = Object.keys(look.edits).filter(
    (token) => look.edits[token] !== theme.tokens[token],
  );
  if (edited.some((token) => ACCENT_TOKENS.includes(token))) changes.push("accent");
  if (edited.some((token) => token.startsWith("--nick-"))) changes.push("nickname palette");
  for (const token of edited) {
    if (ACCENT_TOKENS.includes(token) || token.startsWith("--nick-")) continue;
    changes.push((TOKEN_CATALOGUE[token]?.name ?? token).toLowerCase());
  }

  if (theme.manifest.classic !== null) changes.push(...classicChanges(look.lines));

  if (look.density !== DEFAULT_DENSITY) changes.push("density");

  const own: Presentation = resolvePresentation({}, theme.manifest.timeline);
  for (const [field, value] of Object.entries(themeableChoices(look.choices))) {
    const key = field as keyof typeof FIELD_NAMES;
    if (own[key] !== value) changes.push(FIELD_NAMES[key]);
  }

  const { prose, mono } = look.typography;
  const faces = resolveTypography({}, theme.manifest.faces);
  if (prose !== undefined && prose !== faces.prose) {
    changes.push("prose face");
  }
  if (mono !== undefined && mono !== faces.mono) {
    changes.push("code face");
  }
  return changes;
}

/** A folder name from a theme's name, clear of the ones already taken. The
 * backend accepts only these characters, since the name becomes a path. */
export function themeFolder(name: string, taken: ReadonlySet<string>): string {
  const slug =
    name
      .normalize("NFKD")
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .slice(0, 48)
      .replace(/^-+|-+$/g, "") || "theme";
  let id = slug;
  for (let n = 2; taken.has(id); n += 1) id = `${slug}-${n}`;
  return id;
}

/**
 * The files of a new theme that looks the way `theme` does now.
 *
 * Built from the source rather than from the parsed theme, so what the parser
 * fills in or passes over — a classic theme's default formats, a field from a
 * later version — is carried across as its author wrote it.
 *
 * Throws, in words for the reader, when the result would not load or would not
 * read back with the values it was given. A token edit is any text the editor
 * let through, and not all of it survives being written into a stylesheet.
 */
export function themeFromLook(
  source: ThemeSource,
  theme: Theme,
  look: Look,
  name: string,
  id: string,
): ThemeSource {
  const manifest = JSON.parse(source.manifest) as Record<string, unknown>;
  const faces: ThemeFaces = { ...theme.manifest.faces };
  if (look.typography.prose !== undefined) faces.prose = look.typography.prose;
  if (look.typography.mono !== undefined) faces.mono = look.typography.mono;

  const tokens: Record<string, string> = {
    ...theme.tokens,
    ...look.edits,
    ...densityTokens(look.density),
  };
  const body = Object.entries(tokens)
    .map(([token, value]) => `  ${token}: ${value};\n`)
    .join("");

  const saved: ThemeSource = {
    id,
    manifest: `${JSON.stringify(
      {
        ...manifest,
        name,
        author: `Based on ${theme.manifest.name} by ${theme.manifest.author}`,
        version: "1.0.0",
        timeline: { ...theme.manifest.timeline, ...themeableChoices(look.choices) },
        faces,
        ...(theme.manifest.classic === null
          ? {}
          : { classic: classicSection(manifest.classic, look.lines) }),
      },
      null,
      2,
    )}\n`,
    stylesheet: `:root {\n${body}}\n`,
    uiStylesheet: rescope(source.uiStylesheet, source.id, id),
  };

  const load = loadTheme(saved);
  if (!load.ok) throw new Error(load.problems.join(" "));
  const lost = Object.keys(tokens).find((token) => load.theme.tokens[token] !== tokens[token]);
  if (lost !== undefined) {
    throw new Error(`${lost} has a value a theme cannot hold. Finish or reset it, then save again.`);
  }
  return saved;
}

/** The author's classic section with the reader's lines over it. */
function classicSection(own: unknown, lines: ClassicEdits): Record<string, unknown> {
  const section = (own ?? {}) as Record<string, unknown> & { formats?: object };
  const formats = { ...section.formats, ...lines.formats };
  return { ...section, ...lines, ...(Object.keys(formats).length > 0 ? { formats } : {}) };
}

/** ui.css names the theme it belongs to in every selector, so a copy has to
 * name the copy or none of its rules match. */
function rescope(css: string, from: string, to: string): string {
  return css.replace(
    /\[\s*data-theme\s*=\s*(?:"([^"]*)"|'([^']*)'|([\w-]+))\s*\]/g,
    (selector, double, single, bare) =>
      (double ?? single ?? bare) === from ? `[data-theme="${to}"]` : selector,
  );
}
