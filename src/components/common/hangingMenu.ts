import { useLayoutEffect, useRef } from "react";
import { edgeShift } from "./Tooltip";

/** How close to a window edge a menu may sit, and how far it hangs below the button. */
const EDGE = 8;
const DROP = 4;

interface Box {
  left: number;
  right: number;
  top: number;
  bottom: number;
}

/** Where a menu of this size goes, given the button it hangs from. */
export function hangingMenuAt(
  anchor: Box,
  menu: { width: number; height: number },
  view: { width: number; height: number },
): { left: number; top: number } {
  const left = anchor.right - menu.width;
  const shift = edgeShift({ left, right: left + menu.width }, view.width);

  const below = anchor.bottom + DROP;
  const fits = below + menu.height <= view.height - EDGE;

  return {
    left: left + shift,
    top: fits ? below : Math.max(EDGE, anchor.top - menu.height - DROP),
  };
}

/** Hangs a menu off whatever it belongs to, inside the window. */
export function useHangingMenu(open: boolean, anchorOf: (menu: HTMLElement) => HTMLElement | null) {
  const menu = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    const node = menu.current;
    if (!node) return;
    const anchor = anchorOf(node);
    if (!anchor) return;

    const { left, top } = hangingMenuAt(
      anchor.getBoundingClientRect(),
      { width: node.offsetWidth, height: node.offsetHeight },
      { width: window.innerWidth, height: window.innerHeight },
    );
    node.style.left = `${left}px`;
    node.style.top = `${top}px`;
  }, [open, anchorOf]);

  return menu;
}
