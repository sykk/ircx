import type { ThemeSource } from "@/types";
import { parseManifest, parseStylesheet } from "./parse";
import { CLASSIC_TOKENS } from "./classic";
import { REQUIRED_TOKENS } from "./tokens";
import type { Theme, ThemeLoad } from "./types";
import { uiStylesheetProblem } from "./ui-css";

import classicManifest from "@/styles/themes/ircx-classic/theme.json?raw";
import classicStylesheet from "@/styles/themes/ircx-classic/theme.css?raw";
import classicUi from "@/styles/themes/ircx-classic/ui.css?raw";
import readingManifest from "@/styles/themes/ircx-reading/theme.json?raw";
import readingStylesheet from "@/styles/themes/ircx-reading/theme.css?raw";
import readingUi from "@/styles/themes/ircx-reading/ui.css?raw";

/* The list is derived in `./tokens`, beside the groups and kinds the editor
 * arranges it by, and re-exported here because this is where every caller has
 * always read it from. */
export { REQUIRED_TOKENS };

/** The theme every failure lands on, the default for a new window, and the
 * only one global.css imports statically. A stored id that names a theme no
 * longer shipped — `ircx-dark`, `ircx-light` and the others removed with it —
 * lands here like any other theme that is gone. */
export const FALLBACK_THEME_ID = "ircx-reading";

/** The built-in classic theme, and the one built-in of the classic kind: a
 * black ground and irssi's lines, all of it in its own theme.json. */
export const CLASSIC_THEME_ID = "ircx-classic";

/** Two built-in themes, one of each look the rework settled on
 * (docs/design/themes.md): Reading room, the prose-first default, and Classic
 * IRC, the irssi- and WeeChat-shaped one. Everything else is a theme somebody
 * installs. */
export const BUILT_IN_SOURCES: readonly ThemeSource[] = [
  { id: FALLBACK_THEME_ID, manifest: readingManifest, stylesheet: readingStylesheet, uiStylesheet: readingUi },
  {
    id: CLASSIC_THEME_ID,
    manifest: classicManifest,
    stylesheet: classicStylesheet,
    uiStylesheet: classicUi,
  },
];

const BUILT_IN_IDS = new Set(BUILT_IN_SOURCES.map((source) => source.id));

/** Validates one theme directory. Nothing here throws: a theme is a file
 * someone else wrote, and the worst it may do is fail to load. */
export function loadTheme(source: ThemeSource): ThemeLoad {
  const problems: string[] = [];

  if (source.manifest.trim() === "") {
    problems.push(`${source.id} has no theme.json. A theme is theme.json and theme.css together.`);
  }
  if (source.stylesheet.trim() === "") {
    problems.push(`${source.id} has no theme.css. A theme is theme.json and theme.css together.`);
  }
  if (problems.length > 0) return { ok: false, id: source.id, problems };

  const { manifest, problems: manifestProblems } = parseManifest(source.manifest);
  const { tokens, problems: stylesheetProblems } = parseStylesheet(source.stylesheet);
  problems.push(...manifestProblems, ...stylesheetProblems);

  // A classic theme draws its lines in tokens of its own, which nothing else
  // reads: a modern theme does not have to define them.
  const required =
    manifest?.kind === "classic" ? [...REQUIRED_TOKENS, ...CLASSIC_TOKENS] : REQUIRED_TOKENS;
  const missing = required.filter((token) => !(token in tokens));
  if (missing.length > 0) {
    problems.push(
      `theme.css leaves ${missing.length === 1 ? "one property" : `${missing.length} properties`} undefined: ${missing.join(", ")}. ` +
        `Give each one a value; copying it from src/styles/themes/${manifest?.kind === "classic" ? "ircx-classic" : "ircx-reading"}/theme.css and changing it is the usual way.`,
    );
  }

  const uiProblem = uiStylesheetProblem(source.uiStylesheet ?? "");
  if (uiProblem) problems.push(uiProblem);

  if (!manifest || problems.length > 0) return { ok: false, id: source.id, problems };
  return {
    ok: true,
    theme: {
      id: source.id,
      manifest,
      tokens,
      uiStylesheet: source.uiStylesheet?.trim() ?? "",
    },
  };
}

export interface BrokenTheme {
  id: string;
  problems: string[];
}

export interface Catalogue {
  themes: Theme[];
  broken: BrokenTheme[];
}

/** The built-in themes plus whatever the themes directory holds. A theme that
 * fails to load is kept as a `broken` entry rather than dropped, so the picker
 * can say what is wrong with it instead of quietly not listing it. */
export function catalogue(installed: readonly ThemeSource[] = []): Catalogue {
  const themes: Theme[] = [];
  const broken: BrokenTheme[] = [];

  for (const source of BUILT_IN_SOURCES) {
    const load = loadTheme(source);
    if (load.ok) themes.push(load.theme);
    else broken.push({ id: load.id, problems: load.problems });
  }

  for (const source of installed) {
    if (BUILT_IN_IDS.has(source.id)) {
      broken.push({
        id: source.id,
        problems: [`${source.id} is the name of a built-in theme. Rename the directory.`],
      });
      continue;
    }

    const load = loadTheme(source);
    if (load.ok) themes.push(load.theme);
    else broken.push({ id: load.id, problems: load.problems });
  }

  return { themes, broken };
}
