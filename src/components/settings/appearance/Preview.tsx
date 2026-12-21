import { useEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties } from "react";
import clsx from "clsx";
import { Icon } from "@/components/common/Icon";
import { ClassicText, useClassic } from "@/components/timeline/Classic";
import { renderRow } from "@/components/timeline/Timeline";
import { assignGroups } from "@/components/timeline/groups";
import { buildRows } from "@/components/timeline/rows";
import { nickColor } from "@/lib/nickColor";
import { readingMeasure } from "@/lib/theme";
import { useAppStore } from "@/store";
import type { HighlightRule } from "@/store/selectors";
import { partAt, type PartId } from "./parts";
import {
  PREVIEW_MEMBERS,
  PREVIEW_OWN_NICK,
  PREVIEW_TARGET,
  PREVIEW_TOPIC,
  PREVIEW_UNREAD,
  previewMessages,
} from "./previewChannel";

/**
 * A channel, drawn with every setting on this page as it now stands.
 *
 * The rows come from `buildRows` and `renderRow` — the client's own, the same
 * two functions the real timeline calls — because every one of these settings
 * is read out of the store by the components underneath: the spine by
 * `MessageBlock`, the clock by `Clock`, the name and its brackets by
 * `SenderPrefix`. Nothing here passes them down and nothing here has a copy of
 * them, so the preview cannot drift from the thing it is previewing. The
 * density, the palette and the two faces arrive by the other route, as tokens
 * on the root element, which is why this window paints itself with them too.
 *
 * What is drawn by hand is the chrome around the conversation: the header, the
 * roster and the composer. Those are store-bound to a real pane in the client,
 * and a preview does not have one.
 */
/** The part under the pointer, and where to draw the outline round it. */
interface Pointed {
  id: PartId;
  name: string;
  left: number;
  top: number;
  width: number;
  height: number;
}

/** The nick the sample is written against, with no words beside it. */
const PREVIEW_HIGHLIGHT: HighlightRule = { nick: PREVIEW_OWN_NICK, words: [], hushed: [] };

export function Preview({
  modern,
  onPick,
  unread = false,
}: {
  modern: boolean;
  /** The reader clicked a part of the sample. */
  /** Null where the sample is only looked at. */
  onPick: ((part: PartId) => void) | null;
  /** Draw the line above what the reader has not read. */
  unread?: boolean;
}) {
  const root = useRef<HTMLDivElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const [pointed, setPointed] = useState<Pointed | null>(null);

  /* An inert scroller is passed over by the wheel as it is by a click, so the
   * end of the script could not be reached. Not React's `onWheel`, which is
   * passive and could not stop the page scrolling along with it. */
  useEffect(() => {
    const box = root.current;
    if (box === null) return;
    const wheel = (event: WheelEvent) => {
      const inner = scroller.current;
      if (inner === null || event.ctrlKey) return;
      const before = inner.scrollTop;
      const unit = event.deltaMode === WheelEvent.DOM_DELTA_LINE ? 16 : 1;
      inner.scrollTop += event.deltaY * unit;
      if (inner.scrollTop === before) return;
      event.preventDefault();
      setPointed(null);
    };
    box.addEventListener("wheel", wheel, { passive: false });
    return () => box.removeEventListener("wheel", wheel);
  }, []);

  function under(event: { clientX: number; clientY: number }) {
    return root.current === null || onPick === null
      ? null
      : partAt(root.current, event.clientX, event.clientY, modern);
  }

  const prompt = useClassic()?.prompt ?? null;
  const measure = useAppStore((s) => s.presentation.measure);
  const nickColors = useAppStore((s) => s.presentation.nickColors);
  // Once per mount. The script is dated relative to today, and a preview whose
  // date rule changed under the reader at midnight would be a strange thing to
  // have built on purpose.
  const rows = useMemo(() => {
    const messages = previewMessages();
    const present = new Set(PREVIEW_MEMBERS.map((nick) => nick.toLowerCase()));
    const groups = assignGroups(messages, PREVIEW_MEMBERS);
    return buildRows(messages, unread ? PREVIEW_UNREAD : null, PREVIEW_HIGHLIGHT, groups, present);
  }, [unread]);

  const context = useMemo(
    () => ({
      ownNick: PREVIEW_OWN_NICK,
      // The nick and no words. The sample is a picture of how a conversation is
      // set, and a reader's own keywords would light up lines of it at random
      // depending on what they happened to have added.
      highlight: PREVIEW_HIGHLIGHT,
      parentOf: () => undefined,
      onJump: () => {},
      // No hover controls: a react button in a sample is a control that answers
      // to nothing, and this is a picture of a conversation rather than one.
      canTag: false,
      onReact: () => {},
      onReply: () => {},
      flashId: null,
      present: new Set(PREVIEW_MEMBERS.map((nick) => nick.toLowerCase())),
      focusedGroup: null,
      onFocusGroup: () => {},
    }),
    [],
  );

  return (
    <div
      ref={root}
      onClick={(event) => {
        const hit = under(event);
        /* The outline is of the sample as it was, and what is picked is often
         * about to change size. */
        setPointed(null);
        if (hit !== null) onPick?.(hit.part.id);
      }}
      onMouseMove={(event) => {
        const hit = under(event);
        const box = root.current?.getBoundingClientRect();
        if (hit === null || box === undefined) {
          setPointed(null);
          return;
        }
        const next: Pointed = {
          id: hit.part.id,
          name: hit.part.name,
          left: hit.box.left - box.left,
          top: hit.box.top - box.top,
          width: hit.box.width,
          height: hit.box.height,
        };
        setPointed((held) =>
          held !== null && held.id === next.id && held.left === next.left && held.top === next.top
            ? held
            : next,
        );
      }}
      onMouseLeave={() => setPointed(null)}
      className={clsx(
        onPick !== null && "cursor-pointer",
        "@container relative overflow-hidden rounded-[var(--radius-lg)] border border-[var(--border-default)] bg-[var(--surface-base)]",
      )}
      /* No room kept for hover controls the sample does not have. In a column
         this narrow it is a third of the text. */
      style={
        {
          "--timeline-reading-measure": readingMeasure(measure),
          "--timeline-actions-col": "0px",
          "--timeline-actions-gap": "0px",
        } as CSSProperties
      }
    >
      <p className="sr-only">
        A sample conversation, drawn with the appearance settings on this page.
        {onPick !== null && " Styling, beside it, picks one part of it to change."}
      </p>

      {/* Inert, not merely unclickable: the sample holds a channel name, a
          roster and a composer that lead nowhere, and leaving them in the tab
          order would put a dozen dead stops between the theme cards and the
          controls beside them. */}
      <div inert>
        <header data-part="window" className="flex items-baseline gap-3 border-b border-[var(--border-subtle)] px-4 py-2.5">
          <span className="font-[family-name:var(--font-mono)] text-[13px] font-semibold text-[var(--text-primary)]">
            {PREVIEW_TARGET}
          </span>
          <span className="text-[11px] text-[var(--text-muted)]">
            {PREVIEW_MEMBERS.length} members · {PREVIEW_TOPIC}
          </span>
        </header>

        <div className="flex min-h-0">
          <div className="min-w-0 flex-1">
            {/* As tall as leaves the bar beneath it on screen in the window this
                app opens at. The bar is where a change is counted and kept, and
                below the fold it would be found by accident. */}
            <div ref={scroller} data-part="conversation" className="h-[420px] overflow-y-auto px-3 py-2">
              {rows.map((row) => (
                <div key={row.id}>{renderRow(row, context)}</div>
              ))}
            </div>

            <div data-part="window" className="flex items-center gap-2 border-t border-[var(--border-subtle)] px-3 py-2">
              <span className="text-[var(--text-muted)]">
                <Icon name="plus" />
              </span>
              {prompt === null ? (
                <span className="text-[12px] text-[var(--text-faint)]">
                  Message {PREVIEW_TARGET}
                </span>
              ) : (
                <span className="font-[family-name:var(--font-mono)] text-[13px] whitespace-nowrap">
                  <ClassicText segments={prompt} target={PREVIEW_TARGET} />
                </span>
              )}
            </div>
          </div>

          {/* Dropped where it would leave the conversation too narrow to judge:
              the sample is of how messages read. */}
          <div data-part="window" className="hidden w-[136px] shrink-0 overflow-y-auto border-l border-[var(--border-subtle)] px-3 py-2 @xl:block">
            <p className="pb-1.5 text-[11px] text-[var(--text-muted)]">
              Members {PREVIEW_MEMBERS.length}
            </p>
            <ul className="flex flex-col gap-0.5">
              {PREVIEW_MEMBERS.map((nick) => (
                <li
                  key={nick}
                  className="font-[family-name:var(--font-mono)] text-[12px]"
                  style={{ color: nickColors ? nickColor(nick) : "var(--text-primary)" }}
                >
                  {nick}
                </li>
              ))}
            </ul>
          </div>
        </div>
      </div>

      {pointed !== null && (
        <div
          aria-hidden
          className="pointer-events-none absolute rounded-[var(--radius-sm)] outline-2 outline-offset-2 outline-[var(--accent)] outline-dashed"
          style={{
            left: pointed.left,
            top: pointed.top,
            width: pointed.width,
            height: pointed.height,
          }}
        />
      )}
      {pointed !== null && (
        <span
          aria-hidden
          className="pointer-events-none absolute right-2 bottom-2 rounded-[var(--radius-sm)] bg-[var(--accent)] px-1.5 py-0.5 text-[11px] text-[var(--text-inverse)]"
        >
          {pointed.name}
        </span>
      )}
    </div>
  );
}
