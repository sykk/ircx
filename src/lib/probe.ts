import { ipc } from "@/lib/ipc";

/** A line per commit out of the timeline, for #508 — the pane nobody is
 * scrolling that moves one line of text when the other pane pages. */
const ON = import.meta.env.VITE_PROBE === "1";
/** Whether this build carries the probe, for the call sites whose records cost
 * something to build. */
export const probing = ON;
/** How long a record waits for company. */
const FLUSH_MS = 100;

let queue: string[] = [];
let flushing = false;
/** Set when the backend says there is nowhere to write, which is a build with
 * the probe in it running outside a walk. */
let off = false;
let seq = 0;

/** Records one, whatever it is about. */
export function probe(kind: string, record: Record<string, unknown>): void {
  if (!ON || off) return;
  queue.push(JSON.stringify({ n: seq++, at: Date.now(), t: Math.round(performance.now()), kind, ...record }));
  if (!flushing) void flush();
}

async function flush(): Promise<void> {
  flushing = true;
  await new Promise((resolve) => setTimeout(resolve, FLUSH_MS));
  const lines = queue;
  queue = [];
  flushing = false;
  if (lines.length === 0) return;
  try {
    await ipc.probe(lines);
  } catch {
    off = true;
  }
}
