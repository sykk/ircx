/** A stripe down the left of every message, in a colour that names it. */
const ON = import.meta.env.VITE_SWATCH === "1";

/** `line 0613` → 613, and null for anything else. */
function numbered(el: Element): number | null {
  const found = /line (\d{4})/.exec(el.textContent ?? "");
  return found ? Number(found[1]) : null;
}

/** Paints them, and keeps painting as the timeline draws. */
export function startSwatches(): void {
  if (!ON) return;
  const style = document.createElement("style");
  style.textContent =
    "[data-msgid]{position:relative}" +
    "[data-msgid]::after{content:'';position:absolute;left:0;top:0;bottom:0;width:8px;background:var(--swatch,transparent)}";
  document.head.append(style);

  const paint = () => {
    for (const el of document.querySelectorAll<HTMLElement>("[data-msgid]")) {
      const n = numbered(el);
      // Twelve bits of it, split over two channels, with the third held at 128
      // so a pixel that is not a stripe is not decoded as a message.
      if (n !== null) el.style.setProperty("--swatch", `rgb(${n >> 8},${n & 255},128)`);
    }
  };
  paint();
  new MutationObserver(paint).observe(document.body, { childList: true, subtree: true });
}
