import { useCallback, useLayoutEffect, useRef } from "react";
import type { RefObject } from "react";
import { probe, probing } from "@/lib/probe";

/** The part of the head element this module reads. */
export interface Head {
  readonly offsetHeight: number;
}

/** What the virtualiser is asked. */
export interface Offsets {
  /** Where the row holding a message starts, or undefined if it is not there. */
  offsetOfMessage: (id: string) => number | undefined;
  /** The message whose own line is drawn at an offset, or undefined above the first row. */
  messageAtOffset: (offset: number) => string | undefined;
  /** Where a message's own line starts and ends inside its row, and undefined
   * where the row is not on the screen to be measured. */
  lineBoxInRow: (id: string) => { top: number; bottom: number } | undefined;
  /** Whether the row holding a message is a height the virtualiser has not been
   * told about, and false where the row is not on the screen to compare. */
  rowUnmeasured: (id: string) => boolean;
}

/** The scroll events this module raises, which are the pane being put back
 * rather than the reader moving it. */
const raised = new WeakSet<Event>();

/** Whether this is one of ours. */
export function raisedByAnchor(event: Event): boolean {
  return raised.has(event);
}

/** Where the reader is: the message whose line was drawn at the fold, where its
 * row sat under their eyes, and the place it held in the list when that was
 * read. */
interface Anchor {
  id: string;
  delta: number;
  index: number;
  /** How far into that row the edge below was drawn, or null where the row was
   * not on the screen to measure. */
  within: number | null;
  /** Which edge of their own message the reader is held by, and it is the one
   * they can see (#613). */
  edge: "top" | "bottom";
}

interface Committed {
  firstId: string | null;
  headPx: number;
  /** The container's height last commit, which is how a hold knows whether the
   * rows above the reader are still measuring. */
  sh: number;
}

/** True when the reader's own message is still in the list at a different place
 * in it, which is the whole of what displaces them. */
export function movedInList(
  messages: readonly { id: string }[],
  held: Pick<Anchor, "id" | "index">,
): boolean {
  if (messages[held.index]?.id === held.id) return false;
  return messages.some((message) => message.id === held.id);
}

/** Holds the viewport still when the list changes in front of the reader, and
 * when the head above it comes and goes. */
export function usePrependAnchor(
  ref: RefObject<HTMLElement | null>,
  head: RefObject<Head | null>,
  messages: readonly { id: string }[],
  offsets: Offsets,
  margin: number,
  view: string,
): { record: () => void; release: () => void } {
  const committed = useRef<Committed | null>(null);
  const anchor = useRef<Anchor | null>(null);
  /** The reader the landing put back, held while the rows above them are still
   * measuring, with the length of the list it was taken against. */
  const settling = useRef<(Anchor & { count: number }) | null>(null);
  // Read by `record` between commits, where the rows and messages they close
  // over are the ones last rendered.
  const latest = useRef(offsets);
  const rendered = useRef(messages);
  // What an offset is out by, which is the head the DOM has less the head the
  // offsets were measured against.
  const lag = useRef(0);

  const record = useCallback(() => {
    const el = ref.current;
    if (!el) return;
    const id = latest.current.messageAtOffset(el.scrollTop - lag.current);
    const start = id === undefined ? undefined : latest.current.offsetOfMessage(id);
    if (id === undefined || start === undefined) {
      anchor.current = null;
      return;
    }
    const delta = start + lag.current - el.scrollTop;
    const box = latest.current.lineBoxInRow(id);
    // Where the top of their own message is drawn, which is what says whether
    // they can see it.
    const edge = box !== undefined && delta + box.top < 0 ? "bottom" : "top";
    anchor.current = {
      id,
      delta,
      index: rendered.current.findIndex((message) => message.id === id),
      within: box?.[edge] ?? null,
      edge,
    };
  }, [ref]);

  useLayoutEffect(() => {
    latest.current = offsets;
    rendered.current = messages;
    const el = ref.current;
    if (!el) return;
    const previous = committed.current;
    const first = messages[0]?.id ?? null;
    const headPx = head.current?.offsetHeight ?? 0;
    lag.current = headPx - margin;
    /** Where a message is drawn, from an offset measured against the margin. */
    const drawnAt = (id: string) => {
      const start = offsets.offsetOfMessage(id);
      return start === undefined ? undefined : start + lag.current;
    };
    /** What the row under the reader has taken in above the edge holding them
     * since the anchor was taken, which the row's own top cannot say (#535). */
    const tookIn = (held: Anchor) => {
      const now = offsets.lineBoxInRow(held.id);
      return held.within === null || now === undefined ? 0 : now[held.edge] - held.within;
    };
    /** Puts the pane there, and sends the scroll event a browser would send a frame from now. */
    const place = (top: number) => {
      el.scrollTop = top;
      const event = new Event("scroll");
      raised.add(event);
      el.dispatchEvent(event);
    };
    const reader = anchor.current;
    const before = el.scrollTop;
    let branch = "none";
    if (previous && reader !== null && movedInList(messages, reader)) {
      branch = "moved";
      const start = drawnAt(reader.id);
      if (start !== undefined) place(start + tookIn(reader) - reader.delta);
      settling.current = { ...reader, count: messages.length };
    } else if (settling.current !== null) {
      const held = settling.current;
      const start = drawnAt(held.id);
      // What ends the hold, and none of the three is "the pane looks right on
      // this commit".
      const gone = start === undefined || messages.length !== held.count;
      const target = start === undefined ? 0 : start + tookIn(held) - held.delta;
      if (!gone && Math.abs(el.scrollTop - target) > 1) {
        branch = "settling";
        place(target);
        // Somewhere the scroller will not go.
        if (Math.abs(el.scrollTop - target) > 1) settling.current = null;
      } else if (gone || (el.scrollHeight === previous?.sh && !offsets.rowUnmeasured(held.id))) {
        branch = "settled";
        settling.current = null;
      } else {
        // Held, and this commit asked nothing of it.
        branch = "holding";
      }
    } else if (previous && previous.firstId === first && headPx !== previous.headPx) {
      branch = "head";
      place(el.scrollTop + (headPx - previous.headPx));
    } else if (previous && reader !== null && tookIn(reader) !== 0) {
      // The reader's row took something in above their line while the list
      // stayed as it was, which is the third of #608's ways in and the one no
      // other term is watching.
      branch = "grown";
      const start = drawnAt(reader.id);
      if (start !== undefined) place(start + tookIn(reader) - reader.delta);
      settling.current = { ...reader, count: messages.length };
    }
    committed.current = { firstId: first, headPx, sh: el.scrollHeight };
    record();
    // After `record`, so `now` is the message under the reader's eyes on the
    // frame this commit paints and `held` is the one it was before.
    if (!probing) return;
    probe("commit", {
      view,
      // Which pane this is, in the only terms a screenshot shares: a view id is
      // arbitrary and the walk knows the panes by where they are.
      x: Math.round(el.getBoundingClientRect().left),
      msgs: messages.length,
      first,
      branch,
      headPx,
      margin,
      before,
      top: el.scrollTop,
      sh: el.scrollHeight,
      ch: el.clientHeight,
      held: reader,
      drawn: reader === null ? null : (drawnAt(reader.id) ?? null),
      // What the reader's row took in above them, which is a term of the write
      // and is otherwise invisible in these records.
      tookIn: reader === null ? null : tookIn(reader),
      now: anchor.current,
      // Where the reader's line is drawn, which the terms above give only as
      // the virtualiser's own arithmetic.
      line: lineOf(el, settling.current?.id ?? anchor.current?.id),
      // And where the message the reader is *looking at* is drawn, which in
      // this arrangement is a different message a screen or more below.
      fold: lineOf(el, atFold(el)),
    });
    // Who the reader is, which only the landing commit is asked for: the
    // message the hold was just taken on, or the one under them where the
    // landing armed no hold.
    probeStack(view, el, first !== (previous?.firstId ?? null), settling.current?.id ?? anchor.current?.id);
    // After the records, so a landing latches the fold this pane had on the
    // commit before it.
    latch(wasAtFold, el, atFold(el));
  });

  /** The reader has taken the pane over, so stop putting it back. */
  const release = useCallback(() => {
    settling.current = null;
  }, []);

  return { record, release };
}

/** How many commits of the stack a landing is worth recording. */
const STACK_COMMITS = 8;
/** Commits of the stack still owed, per scroller. */
const owed = new WeakMap<HTMLElement, number>();
/** The message a pane's records are read against, taken on the landing commit
 * and kept for the commits owed after it. */
const reading = new WeakMap<HTMLElement, string>();
/** The message the reader was looking at when the page arrived, and the one
 * each pane had at its fold on the commit before. */
const wasAtFold = new WeakMap<HTMLElement, string>();
const watching = new WeakMap<HTMLElement, string>();

/** Latches a message for the length of a landing's window, or forgets the one
 * before where this landing has nobody to name. */
function latch(map: WeakMap<HTMLElement, string>, el: HTMLElement, id: string | undefined): void {
  if (id === undefined) map.delete(el);
  else map.set(el, id);
}

/** Every row the pane draws, as the virtualiser placed it and as the browser measures it. */
/** From the top of a row's first message to the bottom of its last, which is
 * what the row would be the height of if every message in it took its own
 * space. */
function spannedBy(row: HTMLElement): number {
  const lines = [...row.querySelectorAll<HTMLElement>("[data-msgid]")];
  const first = lines[0];
  const last = lines.at(-1);
  if (!first || !last) return 0;
  return Math.round(last.getBoundingClientRect().bottom - first.getBoundingClientRect().top);
}

/** The row's messages by the number the seed wrote into them, and how many
 * places that run is not consecutive at. */
function numbering(row: HTMLElement): { from: number; to: number; jumps: number; run: string } {
  const nums = [...row.querySelectorAll<HTMLElement>("[data-msgid]")]
    .map((line) => Number(/line (\d{4})/.exec(line.textContent ?? "")?.[1] ?? Number.NaN))
    .filter((n) => !Number.isNaN(n));
  let jumps = 0;
  for (let i = 1; i < nums.length; i++) if (nums[i] !== nums[i - 1]! + 1) jumps++;
  // The run itself where it is not consecutive, as the ends of its stretches.
  const stretches: string[] = [];
  for (let i = 0; i < nums.length; i++) {
    const start = nums[i]!;
    while (i + 1 < nums.length && nums[i + 1] === nums[i]! + 1) i++;
    stretches.push(start === nums[i] ? `${start}` : `${start}-${nums[i]}`);
  }
  return { from: nums[0] ?? 0, to: nums.at(-1) ?? 0, jumps, run: stretches.join(" ") };
}

/** Where the virtualiser put a row. */
function rowTop(row: HTMLElement): number {
  return Math.round(Number.parseFloat(row.style.transform.replace(/[^-\d.]/g, "")) || 0);
}

/** The highest of these drawn at or across an edge. */
function topmostAt(elements: HTMLElement[], edge: number): HTMLElement | undefined {
  let found: HTMLElement | undefined;
  let best = Infinity;
  for (const candidate of elements) {
    const box = candidate.getBoundingClientRect();
    if (box.bottom > edge && box.top < best) {
      best = box.top;
      found = candidate;
    }
  }
  return found;
}

/** The message at the top of the pane, which is the one the reader is looking at. */
function atFold(el: HTMLElement): string | undefined {
  const edge = el.getBoundingClientRect().top;
  const rows = [...el.querySelectorAll<HTMLElement>("[data-index]")]
    .filter((row) => row.getBoundingClientRect().bottom > edge)
    .sort((a, b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top);
  for (const row of rows) {
    const line = topmostAt([...row.querySelectorAll<HTMLElement>("[data-msgid]")], edge);
    if (line) return line.dataset.msgid;
  }
  return undefined;
}

/** Where the reader's own line is drawn, named by the message rather than by
 * the row that holds it (#601). */
function lineOf(
  el: HTMLElement,
  id: string | undefined,
): { id: string; i: number; within: number; top: number; y: number } | null {
  if (id === undefined) return null;
  // Compared rather than selected on, for `lineWithinRow`'s reason: an id is
  // the server's or this client's and neither is written to be a selector.
  const line = [...el.querySelectorAll<HTMLElement>("[data-msgid]")].find(
    (candidate) => candidate.dataset.msgid === id,
  );
  const row = line?.closest<HTMLElement>("[data-index]");
  if (!line || !row) return null;
  const at = line.getBoundingClientRect().top;
  return {
    id,
    i: Number(row.dataset.index),
    within: Math.round(at - row.getBoundingClientRect().top),
    top: rowTop(row),
    y: Math.round(at - el.getBoundingClientRect().top),
  };
}

function probeStack(view: string, el: HTMLElement, landed: boolean, reader: string | undefined): void {
  const left = landed ? STACK_COMMITS : (owed.get(el) ?? 0);
  if (left <= 0) return;
  owed.set(el, left - 1);
  if (landed) {
    latch(reading, el, reader);
    latch(watching, el, wasAtFold.get(el));
  }
  const rows = [...el.querySelectorAll<HTMLElement>("[data-index]")].map((row) => ({
    i: Number(row.dataset.index),
    // What the messages inside the row take up, against the height the row
    // measured.
    spanned: spannedBy(row),
    ...numbering(row),
    zero: [...row.querySelectorAll<HTMLElement>("[data-msgid]")].filter(
      (line) => line.offsetHeight === 0,
    ).length,
    top: rowTop(row),
    h: row.offsetHeight,
    first: row.querySelector<HTMLElement>("[data-msgid]")?.dataset.msgid ?? null,
    last: [...row.querySelectorAll<HTMLElement>("[data-msgid]")].at(-1)?.dataset.msgid ?? null,
    says: row.querySelectorAll("[data-msgid]").length,
  }));
  probe("stack", {
    view,
    x: Math.round(el.getBoundingClientRect().left),
    landed,
    top: el.scrollTop,
    // Where the reader is, by message.
    line: lineOf(el, reading.get(el)),
    fold: lineOf(el, watching.get(el)),
    rows,
  });
}
