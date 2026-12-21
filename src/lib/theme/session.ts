import { ipc, onThemesChanged, setWindowZoom } from "@/lib/ipc";
import { useAppStore } from "@/store";
import type { ThemeSource } from "@/types";
import {
  applyDensity,
  applyOverrides,
  applyTheme,
  applyTypography,
  storeThemeId,
  storedThemeId,
} from "./apply";
import {
  type ClassicEdits,
  type ClassicEditsByTheme,
  changeClassicEdits,
  storeClassicEdits,
  storedClassicEdits,
} from "./classicEdits";
import { DEFAULT_DENSITY, type DensityId, storeDensity, storedDensity } from "./density";
import { BUILT_IN_SOURCES, FALLBACK_THEME_ID, catalogue } from "./load";
import { type Overrides, storeOverrides, storedOverrides } from "./overrides";
import {
  type Presentation,
  type PresentationChoices,
  readerOnlyChoices,
  storePresentationChoices,
  storedPresentationChoices,
} from "./presentation";
import { storeSidebarCompact, storedSidebarCompact } from "./sidebar";
import {
  type Typography,
  type TypographyChoices,
  storeTypographyChoices,
  storedTypographyChoices,
} from "./typography";
import type { Theme } from "./types";
import { rememberInstalled, rememberedInstalled } from "./remembered";
import { themeFolder, themeFromLook } from "./saveAs";

/** The theme the window opens in, resolved before the first paint: the
 * built-ins, plus the installed theme the last run painted, which is kept in
 * localStorage because reading the themes directory takes a command to the
 * backend and the first paint cannot wait for one.
 *
 * The edits made to that theme are read the same way, from localStorage, for
 * the same reason: they are part of what the window looks like, and a window
 * that paints the theme first and the edits a frame later flashes the colour
 * the person changed. Which themes exist has no bearing on which edits are
 * kept — src-tauri/src/themes.rs makes the point that an editor writing
 * through a temporary file makes a theme disappear and come back, so pruning
 * the record against the catalogue would eat someone's work for saving a
 * file. */
export function applyOpeningTheme(): void {
  const remembered = rememberedInstalled();
  useAppStore.setState({ themes: catalogue(remembered ? [remembered] : []).themes });
  adoptAppearance();
}

/**
 * Every appearance setting as localStorage now has it, painted on this window.
 *
 * What the last run left, adopted whole at startup. Every later change goes
 * through the functions below, which write the store and paint in the same
 * call — so this is the opening state rather than a way of catching up.
 *
 * The catalogue is not touched. Which themes exist is a fact about the disk,
 * read through `startThemes`, and by the time anything repaints it has usually
 * read more of it than a repaint should be allowed to throw away.
 */
export function adoptAppearance(): void {
  const wanted = storedThemeId() ?? FALLBACK_THEME_ID;
  const density = storedDensity() ?? DEFAULT_DENSITY;
  const overrides = storedOverrides();
  const presentationChoices = storedPresentationChoices();
  const typographyChoices = storedTypographyChoices();
  const sidebarCompact = storedSidebarCompact();

  useAppStore.setState({
    themeId: wanted,
    density,
    overrides,
    classicEdits: storedClassicEdits(),
    sidebarCompact,
  });
  useAppStore.getState().setPresentationChoices(presentationChoices);
  useAppStore.getState().setTypographyChoices(typographyChoices);
  applyDensity(density);
  applyTypography(typographyChoices);
  void setWindowZoom(useAppStore.getState().typography.zoom);
  applyOverrides(overrides);
  applyTheme(useAppStore.getState().themes.find((theme) => theme.id === wanted) ?? null);
}

/** Puts a theme on the window, remembers it for the next launch and tells the
 * store, in the one place that does all three, so they cannot come apart. The
 * command palette calls this as well, even though it previews a theme as the
 * selection moves and the cleanup of that effect paints the chosen one anyway:
 * that cleanup reads the id out of the store rather than capturing it when the
 * preview began, so the two repaints agree instead of fighting. */
export function selectTheme(id: string): void {
  const { themes, setThemeId } = useAppStore.getState();
  setThemeId(id);
  storeThemeId(id);
  applyTheme(themes.find((theme) => theme.id === id) ?? null);
  /* The id alone is not enough to paint an installed theme on the next launch,
   * so the files go with it. Choosing a built-in clears the record: the id
   * would resolve without it, and a stale copy of a theme nobody is using is
   * a stale copy waiting to be painted. */
  rememberInstalled(fromDisk.find((source) => source.id === id) ?? null);
}

/** The same three things for the density, in one place for the same reason.
 * Two screens offer it now, and a density set on one of them that the other
 * does not remember is the bug this shape exists to make impossible. */
export function selectDensity(id: DensityId): void {
  useAppStore.getState().setDensity(id);
  applyDensity(id);
  storeDensity(id);
}

export function selectSidebarCompact(compact: boolean): void {
  useAppStore.getState().setSidebarCompact(compact);
  storeSidebarCompact(compact);
}

/** One field of the presentation, recorded as the reader's choice and merged
 * over their others. There is nothing to paint: none of them is a token, so the
 * components that draw the spine, the clock and the nickname read them from the
 * store. */
export function selectPresentation(change: Partial<Presentation>): void {
  replacePresentationChoices({ ...useAppStore.getState().presentationChoices, ...change });
}

/** Every choice at once, replacing the ones before: what an imported profile
 * sets, where a merge would keep choices the profile never made. */
export function replacePresentationChoices(choices: PresentationChoices): void {
  useAppStore.getState().setPresentationChoices(choices);
  storePresentationChoices(choices);
}

/** One field of the typography, recorded as the reader's choice and merged
 * over their others. The faces are tokens and repaint; the scale is not, and
 * goes to the webview. */
export function selectTypography(change: Partial<Typography>): void {
  replaceTypographyChoices({ ...useAppStore.getState().typographyChoices, ...change });
}

/** Every typography choice at once, replacing the ones before. */
export function replaceTypographyChoices(choices: TypographyChoices): void {
  const zoomBefore = useAppStore.getState().typography.zoom;
  useAppStore.getState().setTypographyChoices(choices);
  applyTypography(choices);
  storeTypographyChoices(choices);
  const zoom = useAppStore.getState().typography.zoom;
  if (zoom !== zoomBefore) void setWindowZoom(zoom);
}

/** Every theme's edits, in the one place that paints, remembers and tells the
 * store. The whole record rather than one token, for the reason
 * `setOverrides` takes the whole record: an edit is committed in three places
 * and the three have to be given the same thing. */
export function selectOverrides(next: Overrides): void {
  useAppStore.getState().setOverrides(next);
  applyOverrides(next);
  storeOverrides(next);
}

/** Every classic theme's line edits. Nothing to paint: the lines read them from
 * the store. */
export function replaceClassicEdits(next: ClassicEditsByTheme): void {
  useAppStore.getState().setClassicEdits(next);
  storeClassicEdits(next);
}

/** One change to how a classic theme writes its lines, over the others made to
 * that theme. */
export function selectClassic(theme: Theme, change: ClassicEdits): void {
  const { classic } = theme.manifest;
  if (classic === null) return;
  const { [theme.id]: held, ...others } = useAppStore.getState().classicEdits;
  const next = changeClassicEdits(classic, held ?? {}, change);
  replaceClassicEdits(Object.keys(next).length === 0 ? others : { ...others, [theme.id]: next });
}

/**
 * The theme in force as its author set it: the reader's edits to it and
 * to its lines, their density and their layout and face choices all dropped.
 *
 * Keeps what no theme can set — the message size, nick colours, mIRC
 * formatting and the window scale — because clearing those would hand them
 * to the app's defaults rather than to the theme, which is not what anybody
 * asking for the theme's look asked for.
 */
export function revertLook(): void {
  const { themeId, overrides, classicEdits, presentationChoices, typographyChoices } =
    useAppStore.getState();
  const { [themeId]: _, ...others } = overrides;
  selectOverrides(others);
  const { [themeId]: __, ...otherLines } = classicEdits;
  replaceClassicEdits(otherLines);
  selectDensity(DEFAULT_DENSITY);
  replacePresentationChoices(readerOnlyChoices(presentationChoices));
  replaceTypographyChoices(
    typographyChoices.zoom === undefined ? {} : { zoom: typographyChoices.zoom },
  );
}

/**
 * Writes the look on screen out as a theme of the reader's own, and chooses it.
 *
 * What went into the new theme is then dropped from the reader's settings.
 * Left there it would go on covering every other theme, the new one included,
 * and the theme it was made from would never look like itself again.
 *
 * Nothing is dropped until the new theme has been read back from disk: a save
 * that failed has to leave the reader with the look they were trying to keep.
 */
export async function saveThemeAs(wanted: string): Promise<void> {
  const { themes, brokenThemes, themeId, overrides, classicEdits, presentationChoices, typographyChoices, density } =
    useAppStore.getState();
  const name = wanted.trim();
  const theme = themes.find((held) => held.id === themeId);
  const source = [...BUILT_IN_SOURCES, ...fromDisk].find((held) => held.id === themeId);
  if (theme === undefined || source === undefined) {
    throw new Error("The theme in use is no longer installed. Choose another, then save again.");
  }
  if (themes.some((held) => held.manifest.name.toLowerCase() === name.toLowerCase())) {
    throw new Error(`There is already a theme called ${name}. Give this one another name.`);
  }

  const taken = new Set([...themes, ...brokenThemes].map((held) => held.id));
  const look = {
    edits: overrides[themeId] ?? {},
    lines: classicEdits[themeId] ?? {},
    choices: presentationChoices,
    typography: typographyChoices,
    density,
  };
  const id = await ipc.saveTheme(
    themeFromLook(source, theme, look, name, themeFolder(name, taken)),
  );

  /* Read now rather than left to the directory watcher, which is up to two
   * seconds behind: choosing a theme the catalogue does not hold yet paints
   * the fallback until it does. */
  publish(await ipc.listThemes());
  if (!useAppStore.getState().themes.some((held) => held.id === id)) {
    throw new Error(`${name} was saved but could not be read back. Your settings are unchanged.`);
  }
  revertLook();
  selectTheme(id);
}

/** The themes directory as the backend last sent it. Held because what has to
 * be written down for the next launch is the two files a theme arrived as, and
 * everything downstream of `catalogue` has parsed them into tokens. */
let fromDisk: ThemeSource[] = [];

function publish(installed: ThemeSource[]): void {
  fromDisk = installed;
  const loaded = catalogue(installed);
  const { themeId, setThemeCatalogue } = useAppStore.getState();
  setThemeCatalogue(loaded);
  applyTheme(loaded.themes.find((theme) => theme.id === themeId) ?? null);

  /* Kept from what the backend just sent rather than from the catalogue, so
   * the next launch opens on the same two files this one was given. A theme in
   * force that is not in this list has been deleted or renamed, and the window
   * has already fallen back above — remembering it would open the next launch
   * on a theme that is gone. */
  rememberInstalled(installed.find((source) => source.id === themeId) ?? null);

  for (const { id, problems } of loaded.broken) {
    console.warn(`ircx could not load the theme ${id}:\n  ${problems.join("\n  ")}`);
  }
}

/**
 * Reads the themes directory and keeps watching it. A backend that is not
 * there — a browser, or a window whose backend failed to start — leaves the
 * built-in themes in place rather than failing.
 *
 * Resolves to an unsubscribe function.
 */
export async function startThemes(): Promise<() => void> {
  let unlisten = () => {};
  try {
    unlisten = await onThemesChanged(publish);
    publish(await ipc.listThemes());
  } catch (reason) {
    console.warn("ircx could not read the themes directory", reason);
    publish([]);
  }
  return unlisten;
}
