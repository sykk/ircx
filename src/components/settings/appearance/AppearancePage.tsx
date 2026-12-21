import { lazy, Suspense, useState } from "react";
import { Note, SecondaryButton } from "@/components/onboarding/fields";
import { chooseFolder, ipc, reasonOr, revealFolder } from "@/lib/ipc";
import type { BrokenTheme } from "@/lib/theme";
import { selectTheme } from "@/lib/theme/session";
import { useAppStore } from "@/store";
import { Controls } from "./Controls";
import { LookBar } from "./LookBar";
import type { PartId } from "./parts";
import { Preview } from "./Preview";
import { ThemeList } from "./ThemeList";

const TokenEditor = lazy(() =>
  import("./TokenEditor").then(({ TokenEditor }) => ({ default: TokenEditor })),
);

const LineBuilder = lazy(() =>
  import("./LineBuilder").then(({ LineBuilder }) => ({ default: LineBuilder })),
);

/**
 * The themes on one side, the controls on the other, and between them a sample
 * of the conversation both of them change.
 *
 * Nothing here is committed or cancelled. Every control writes through
 * src/lib/theme/session.ts the moment it is used, which paints this window and
 * tells the client's, so Done closes the window rather than accepting
 * anything. That is also why the preview is worth its room: with no Apply
 * step, the sample beside the controls is the whole of the feedback.
 */
export function AppearancePage({ onDone }: { onDone: () => void }) {
  const themes = useAppStore((s) => s.themes);
  const broken = useAppStore((s) => s.brokenThemes);
  const themeId = useAppStore((s) => s.themeId);
  const overrides = useAppStore((s) => s.overrides);

  const theme = themes.find((held) => held.id === themeId) ?? null;

  const modern = theme?.manifest.kind !== "classic";
  const [picked, setPicked] = useState<PartId | null>(null);
  /* Kept rather than cleared when a classic theme is chosen, which has no
   * spine: going back to the modern one goes back to styling it. */
  const part = picked === "spine" && !modern ? null : picked;

  const [building, setBuilding] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);

  /* A theme deleted from the directory while its editor is open leaves nothing
   * to edit, and the catalogue is re-read whenever the directory changes. Back
   * to the page rather than a screen with no tokens on it. */
  const editingTheme = themes.find((theme) => theme.id === editing) ?? null;
  if (editingTheme !== null) {
    return (
      <div className="mx-auto max-w-[900px] px-8 py-6">
        <Suspense fallback={null}>
          <TokenEditor theme={editingTheme} onBack={() => setEditing(null)} />
        </Suspense>
      </div>
    );
  }

  if (building && theme !== null && theme.manifest.classic !== null) {
    return (
      <Suspense fallback={null}>
        <LineBuilder
          key={theme.id}
          theme={theme}
          classic={theme.manifest.classic}
          onBack={() => setBuilding(false)}
        />
      </Suspense>
    );
  }

  return (
    <div className="flex flex-col gap-6 px-6 py-6">
      <header className="flex items-start justify-between gap-6">
        <div className="flex flex-col gap-1">
          <h2 className="text-[22px] font-semibold text-[var(--text-primary)]">Appearance</h2>
          <p className="text-[12px] text-[var(--text-muted)]">
            What the window looks like, and how a conversation is set in it. Click any
            part of the sample to style just that.
          </p>
        </div>
        {/* Unlabelled: "Done" is its own accessible name, and the title bar's
            X already answers to "Close settings". Two controls under one name
            is one control as far as a screen reader is concerned. */}
        <SecondaryButton onClick={onDone}>Done</SecondaryButton>
      </header>

      {/* Three columns where there is room for them. Short of that the list goes
          across the top, and short of that again everything stacks. */}
      <div className="grid items-start gap-4 @3xl:grid-cols-[minmax(0,1fr)_260px] @4xl:grid-cols-[168px_minmax(0,1fr)_260px]">
        <div className="flex min-w-0 flex-col gap-4 @3xl:col-span-2 @4xl:col-span-1">
          <ThemeList themes={themes} themeId={themeId} overrides={overrides} />
          <InstallTheme />
          {broken.length > 0 && <BrokenThemes broken={broken} />}
        </div>

        <div className="min-w-0 @3xl:sticky @3xl:top-6">
          <Preview modern={modern} onPick={setPicked} />
          {theme !== null && <LookBar key={theme.id} theme={theme} />}
        </div>

        <Controls
          theme={theme}
          themeId={themeId}
          overrides={overrides}
          part={part}
          onPart={setPicked}
          onEditTokens={() => setEditing(themeId)}
          onEditLines={() => setBuilding(true)}
        />
      </div>
    </div>
  );
}

/** The themes on disk that would not load, and why. Said here rather than left
 * out of the list, where a broken theme looks like one that was never there. */
function BrokenThemes({ broken }: { broken: readonly BrokenTheme[] }) {
  return (
    <section className="flex flex-col gap-2 px-2">
      <h3 className="text-[10px] font-semibold tracking-[0.09em] text-[var(--text-muted)] uppercase">
        Would not load
      </h3>
      <ul className="flex flex-col gap-3">
        {broken.map((theme) => (
          <li key={theme.id} className="flex flex-col gap-1">
            <h4 className="font-mono text-[12px] text-[var(--text-primary)]">{theme.id}</h4>
            {theme.problems.map((problem) => (
              <p
                key={problem}
                className="selectable text-[11px] leading-[1.6] break-words text-[var(--danger)]"
              >
                {problem}
              </p>
            ))}
          </li>
        ))}
      </ul>
    </section>
  );
}

/**
 * Copies a theme folder into the themes directory, and opens that directory.
 *
 * Nothing is added to the list here. The backend watches the directory and
 * republishes it, which is the same route a theme copied in by hand takes — so
 * a theme that installs and a theme that is dropped in arrive by one path and
 * cannot disagree about what is on disk. What this does do is select what it
 * installed: choosing it is the reason somebody installed it, and a theme that
 * landed and did nothing reads as an install that failed.
 */
function InstallTheme() {
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function install() {
    setProblem(null);

    let source: string | null;
    try {
      source = await chooseFolder("Choose a theme folder");
    } catch (reason) {
      setProblem(reasonOr(reason, "The folder picker could not be opened."));
      return;
    }
    if (source === null) return;

    setBusy(true);
    try {
      selectTheme(await ipc.installTheme(source));
    } catch (reason) {
      setProblem(reasonOr(reason, "That theme could not be installed."));
    }
    setBusy(false);
  }

  async function reveal() {
    setProblem(null);
    try {
      await revealFolder(await ipc.themesDirectory());
    } catch (reason) {
      setProblem(reasonOr(reason, "The themes folder could not be opened."));
    }
  }

  return (
    <div className="flex flex-col gap-2 px-2">
      <div className="flex flex-wrap gap-2">
        <SecondaryButton label="Install a theme from a folder" onClick={() => void install()}>
          {busy ? "Installing" : "Install a theme"}
        </SecondaryButton>
        <SecondaryButton label="Open folder of installed themes" onClick={() => void reveal()}>
          Open folder
        </SecondaryButton>
      </div>
      <Note>
        A theme is a folder with a theme.json and a theme.css. One copied into the themes folder
        appears here without a relaunch.
      </Note>
      {problem && <Note error>{problem}</Note>}
    </div>
  );
}
