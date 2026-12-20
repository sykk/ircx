import { useEffect, useRef, useState, type ReactNode } from "react";
import { PrimaryButton, SecondaryButton } from "@/components/onboarding/fields";
import { ipc, onFileDrop, reasonOr } from "@/lib/ipc";
import { useAppStore } from "@/store";
import { selectActiveTarget, useActiveTarget } from "@/store/selectors";
import type { ActiveTarget } from "@/store/types";
import type { ComposerAction } from "@/types";
import { useAnnounce } from "@/hooks/useAnnounce";
import { useDialogFocus } from "@/hooks/useDialogFocus";

type Dropped = { paths: string[]; destination: ActiveTarget };

/**
 * Files dropped on the window go to a plugin's action that takes files, as if
 * the user had pressed it and picked them: Uploads, which ircx ships, or any
 * other plugin granted the same.
 *
 * The webview's own drag events are not used: Tauri intercepts the drop at the
 * window and hands over real paths, and a path is what the action needs. An
 * HTML5 drop inside a webview gives a file with no path at all.
 *
 * Every drop is confirmed, and there is no "do not ask again". A file leaving
 * the user's machine is the one thing in this client that cannot be taken
 * back, the cost of asking is a keystroke, and a box that suppresses the
 * question is the box everybody clicks. Pressing the button is its own
 * confirmation: the user chose the action, then the files.
 */
export function DropFiles() {
  const active = useActiveTarget();
  const takers = useAppStore((s) => s.pluginActions).filter((action) => action.picksFiles);
  const [hovering, setHovering] = useState(false);
  const [dropped, setDropped] = useState<Dropped | null>(null);
  const [chosen, setChosen] = useState(0);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useAnnounce(error);

  useEffect(() => {
    const stop = onFileDrop((event) => {
      if (event.kind === "over") {
        setHovering(true);
        return;
      }
      setHovering(false);
      if (event.kind !== "drop" || event.paths.length === 0) return;
      const destination = selectActiveTarget(useAppStore.getState());
      if (destination === null) return;
      setError(null);
      setChosen(0);
      setDropped({ paths: event.paths, destination });
    });
    return () => void stop.then((off) => off());
  }, []);

  if (active === null && dropped === null) return null;

  const taker: ComposerAction | undefined = takers[chosen];

  async function send() {
    if (dropped === null || taker === undefined) return;
    setBusy(true);
    setError(null);
    try {
      const outcome = await ipc.pressPluginAction(
        dropped.destination.network,
        dropped.destination.target,
        taker.plugin,
        taker.id,
        dropped.paths,
      );
      if (outcome.kind === "rejected") setError(outcome.value);
      else setDropped(null);
    } catch (reason) {
      setError(reasonOr(reason, `${taker.label} did not run.`));
    }
    setBusy(false);
  }

  return (
    <>
      {hovering && active !== null && (
        <div className="pointer-events-none fixed inset-0 z-40 flex items-center justify-center">
          <div className="absolute inset-0 bg-[var(--scrim)]" />
          <p
            className="relative rounded-[var(--radius-lg)] border-2 border-dashed border-[var(--accent)] px-8 py-6 text-[14px]"
            style={{ color: "var(--text-primary)" }}
          >
            {takers.length === 0
              ? "No plugin here takes files"
              : `Drop to send to ${active.target}`}
          </p>
        </div>
      )}

      {dropped !== null && (
        <Modal
          label="Send files"
          width="460px"
          // Escape is the Cancel button, refused while the plugin is being
          // handed the files for the same reason Cancel is.
          onEscape={busy ? undefined : () => setDropped(null)}
        >
          <h2 className="text-[15px] font-semibold">
            {dropped.paths.length === 1 ? "Send this file?" : `Send ${dropped.paths.length} files?`}
          </h2>
          <ul className="flex flex-col gap-1 text-[13px]">
            {dropped.paths.map((path) => (
              <li key={path} className="truncate font-[family-name:var(--font-mono)]">
                {nameOf(path)}
              </li>
            ))}
          </ul>

          {takers.length === 0 ? (
            <p className="text-[12px] text-[var(--text-muted)]">
              No plugin here takes files. Uploads, which comes with ircx, does once it is allowed
              to: open Settings → Plugins.
            </p>
          ) : (
            <>
              {takers.length > 1 && (
                <fieldset className="flex flex-col gap-1 text-[13px]">
                  <legend className="mb-1 text-[12px] text-[var(--text-muted)]">Send with</legend>
                  {takers.map((action, index) => (
                    <label key={`${action.plugin}/${action.id}`} className="flex items-center gap-2">
                      <input
                        type="radio"
                        name="drop-taker"
                        checked={index === chosen}
                        onChange={() => setChosen(index)}
                      />
                      {action.label}, from {action.pluginName}
                    </label>
                  ))}
                </fieldset>
              )}
              {taker !== undefined && (
                <p className="text-[12px] text-[var(--text-muted)]">
                  <strong>{taker.pluginName}</strong> is handed{" "}
                  {dropped.paths.length === 1 ? "this file" : "these files"} for{" "}
                  <strong>{dropped.destination.target}</strong>, as if you had pressed{" "}
                  {taker.label} and picked {dropped.paths.length === 1 ? "it" : "them"}.
                </p>
              )}
            </>
          )}

          {error !== null && (
            <p role="alert" className="text-[12px] text-[var(--danger)]">
              {error}
            </p>
          )}

          <div className="flex items-center gap-2">
            <PrimaryButton disabled={busy || taker === undefined} onClick={() => void send()}>
              {taker === undefined ? "Send" : taker.label}
            </PrimaryButton>
            <SecondaryButton disabled={busy} onClick={() => setDropped(null)}>
              Cancel
            </SecondaryButton>
          </div>
        </Modal>
      )}
    </>
  );
}

/** The file's own name, which is all the dialog needs to show. */
function nameOf(path: string): string {
  return path.split(/[/\\]/).pop() ?? path;
}

/**
 * The dialog's wrapper, mounted only while it is shown, because
 * `useDialogFocus` runs when the component holding it mounts.
 *
 * `onEscape` is optional, for a moment with nothing safe to do with the key.
 * The focus is kept either way.
 */
function Modal({
  label,
  width,
  onEscape,
  children,
}: {
  label: string;
  width: string;
  onEscape?: (() => void) | undefined;
  children: ReactNode;
}) {
  const dialog = useRef<HTMLDivElement>(null);
  useDialogFocus(dialog);

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center">
      <div className="absolute inset-0 bg-[var(--scrim)]" />
      <div
        ref={dialog}
        role="dialog"
        aria-modal="true"
        aria-label={label}
        tabIndex={-1}
        onKeyDown={(event) => {
          if (event.key !== "Escape" || onEscape === undefined) return;
          event.stopPropagation();
          onEscape();
        }}
        style={{ width: `min(${width}, 92vw)` }}
        className="relative flex flex-col gap-4 rounded-[var(--radius-lg)] border border-[var(--border-default)] bg-[var(--surface-base)] p-6 shadow-[var(--shadow-overlay)]"
      >
        {children}
      </div>
    </div>
  );
}
