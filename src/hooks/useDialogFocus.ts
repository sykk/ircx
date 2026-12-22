import { useEffect, useRef, type RefObject } from "react";

/** What the Tab key stops on inside a dialog. */
const FOCUSABLE = [
  "a[href]",
  "button:not([disabled])",
  "input:not([disabled])",
  "select:not([disabled])",
  "textarea:not([disabled])",
  '[tabindex]:not([tabindex="-1"])',
].join(", ");

/** How many dialogs are on screen. */
let openDialogs = 0;

/** What opened each dialog on screen, so a dialog opened from another can inherit it. */
const openers = new WeakMap<HTMLElement, Element | null>();

/** Keeps the keyboard inside a modal while it is open, and hands focus back to
 * whatever opened it. */
export function useDialogFocus(dialog: RefObject<HTMLElement | null>): void {
  /* Read during render, which is the only moment it is still true. */
  const opener = useRef(whatOpenedThis());

  useEffect(() => {
    const root = dialog.current;
    if (root === null) return;
    /* Copied rather than read in the cleanup, which is what the exhaustive-deps rule asks for. */
    const back = opener.current;
    openers.set(root, back);
    openDialogs += 1;

    /* A dialog with an `autoFocus` field inside it has already taken focus. */
    if (!root.contains(document.activeElement)) root.focus();

    const trap = (event: KeyboardEvent) => {
      if (event.key !== "Tab") return;

      const stops = Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE));
      const first = stops[0];
      const last = stops[stops.length - 1];
      if (first === undefined || last === undefined) {
        // A dialog with nothing to land on keeps focus on its container rather
        // than handing it to the page it is covering.
        event.preventDefault();
        return;
      }

      /* Only the two ends are taken. */
      const here = document.activeElement;
      const leaving = event.shiftKey ? here === first || here === root : here === last;
      if (!leaving) return;

      event.preventDefault();
      (event.shiftKey ? last : first).focus();
    };

    root.addEventListener("keydown", trap);
    return () => {
      root.removeEventListener("keydown", trap);
      openDialogs -= 1;

      /* Deferred, and skipped if anything is open by the time it runs. */
      queueMicrotask(() => {
        if (openDialogs > 0) return;
        /* And skipped if something has already taken focus. */
        const active = document.activeElement;
        if (active !== null && active !== document.body) return;
        if (back instanceof HTMLElement && back.isConnected) back.focus();
      });
    };
  }, [dialog]);
}

/** What to give focus back to when this dialog closes. */
function whatOpenedThis(): Element | null {
  const active = document.activeElement;
  const enclosing = active?.closest('[role="dialog"]');
  if (enclosing instanceof HTMLElement) return openers.get(enclosing) ?? null;
  return active;
}
