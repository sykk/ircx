import type { ThemeSource } from "@/types";

/** Mirrors the theme's own key: a preference the backend has no reason to know
 * about lives next to the other window state. */
const STORAGE_KEY = "ircx.theme.installed";

/** The last theme that came from disk, kept as the two files it arrived as. */
export function rememberInstalled(source: ThemeSource | null): void {
  try {
    if (source === null) localStorage.removeItem(STORAGE_KEY);
    else localStorage.setItem(STORAGE_KEY, JSON.stringify(source));
  } catch {
    /* A window that cannot remember it still paints it, one frame later. */
  }
}

/** What to open on, or `null`. */
export function rememberedInstalled(): ThemeSource | null {
  let held: string | null;
  try {
    held = localStorage.getItem(STORAGE_KEY);
  } catch {
    return null;
  }
  if (held === null) return null;

  try {
    const parsed: unknown = JSON.parse(held);
    if (parsed === null || typeof parsed !== "object") return null;
    const { id, manifest, stylesheet, uiStylesheet } = parsed as Record<string, unknown>;
    if (typeof id !== "string" || id === "") return null;
    if (typeof manifest !== "string" || typeof stylesheet !== "string") return null;
    return {
      id,
      manifest,
      stylesheet,
      uiStylesheet: typeof uiStylesheet === "string" ? uiStylesheet : "",
    };
  } catch {
    return null;
  }
}
