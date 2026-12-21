import { Fragment, lazy, Suspense, useLayoutEffect, useRef, useState } from "react";
import clsx from "clsx";
import type { Reaction } from "@/types";
import { Tooltip } from "@/components/common/Tooltip";
import { Icon } from "@/components/common/Icon";
import { loadMostUsed, recordRecent } from "@/lib/emojiPrefs";
import { REACTION_EMOJIS } from "@/lib/emojis";

/** More names than this and the tooltip runs off the window, so the rest of
 * them stay a count. */
const NAMES_SHOWN = 12;

const EmojiPicker = lazy(() =>
  import("@/components/common/EmojiPicker").then(({ EmojiPicker }) => ({ default: EmojiPicker })),
);

const CHIP = "flex items-center rounded-[var(--radius-sm)] border px-2 py-[3px]";

/** The row's own two, narrow enough together for --timeline-actions-col. */
const PAIR = "flex items-center rounded-[var(--radius-sm)] border px-1.5 py-[3px]";

/** A reaction: the emoji and who sent it, in a pill as mockup B draws it. */
const PILL = "flex items-center gap-1.5 rounded-full border px-2.5 py-[3px]";

/** `mb-1`/`mt-1`, as a number, because the room above has to be measured
 * against the same gap the picker is drawn with. */
const PICKER_GAP = 4;

/** The `+` menu with its emoji grid at full height. A number rather than a
 * measurement, because the grid is loaded on first use and the menu opens
 * before it is there to measure. */
const MENU_HEIGHT = 384;

const QUIET = "border-[var(--border-default)] bg-[var(--surface-raised)]";

function quickReactions(): string[] {
  const ranked = loadMostUsed();
  return [...ranked, ...REACTION_EMOJIS.filter((emoji) => !ranked.includes(emoji))].slice(0, 3);
}

interface Props {
  reactions: readonly Reaction[];
  ownNick: string | null;
  /**
   * Null when this message cannot be reacted to: the server has no
   * `message-tags`, or nothing has named the message yet. The chips are then a
   * record of what other people sent rather than a control.
   */
  onToggle: ((emoji: string, active: boolean) => void) | null;
}

/**
 * A count on its own is a popularity metric. The names are the information and
 * arrive with the reaction, so every chip carries them.
 */
export function Reactions({ reactions, ownNick, onToggle }: Props) {
  if (reactions.length === 0) return null;

  return (
    <div className="mt-1.5 flex flex-wrap items-center gap-1.5">
      {reactions.map((reaction) => (
        <Chip
          key={reaction.emoji}
          reaction={reaction}
          ownNick={ownNick}
          onToggle={onToggle}
        />
      ))}
    </div>
  );
}

/**
 * Reactions on a classic line, written after the text the way the rest of the
 * line is set: `[+1 kip, you]`. The names are the information, so they are
 * written out rather than counted; the brackets are what a click toggles, as
 * a chip's border is. Yours are drawn in the accent, the way a chip you are in
 * is tinted.
 */
export function ClassicReactions({ reactions, ownNick, onToggle }: Props) {
  if (reactions.length === 0) return null;
  return (
    <>
      {reactions.map((reaction) => {
        const mine = ownNick !== null && reaction.nicks.includes(ownNick);
        const names = reactorNames(reaction.nicks, ownNick);
        return (
          <Fragment key={reaction.emoji}>
            {" "}
            <button
              type="button"
              data-ui="classic-reaction"
              aria-disabled={onToggle === null || undefined}
              aria-pressed={onToggle === null ? undefined : mine}
              aria-label={`${reaction.emoji} — ${names}`}
              onClick={onToggle === null ? undefined : () => onToggle(reaction.emoji, !mine)}
              className={clsx(onToggle !== null && "cursor-pointer hover:underline")}
              style={{ color: mine ? "var(--accent)" : "var(--classic-dim)" }}
            >
              [{reaction.emoji} {names}]
            </button>
          </Fragment>
        );
      })}
    </>
  );
}

function Chip({
  reaction,
  ownNick,
  onToggle,
}: {
  reaction: Reaction;
  ownNick: string | null;
  onToggle: Props["onToggle"];
}) {
  const mine = ownNick !== null && reaction.nicks.includes(ownNick);
  const names = reactorNames(reaction.nicks, ownNick);

  return (
    <Tooltip label={names} placement="top">
      <button
        type="button"
        // Focusable rather than `disabled` so the names stay readable from the
        // keyboard on a server that cannot carry a reaction back.
        aria-disabled={onToggle === null || undefined}
        aria-pressed={onToggle === null ? undefined : mine}
        aria-label={`${reaction.emoji} — ${names}`}
        onClick={onToggle === null ? undefined : () => onToggle(reaction.emoji, !mine)}
        className={clsx(
          PILL,
          mine ? "border-[var(--accent)] bg-[var(--accent-muted)]" : QUIET,
          onToggle !== null && !mine && "hover:bg-[var(--surface-hover)]",
        )}
      >
        <span aria-hidden="true" className="text-[14px] leading-none">
          {reaction.emoji}
        </span>
        {/* The names, not a count: READABILITY.md, Reactions and replies. A
            long list is cut to its first few and how many more, which the
            tooltip writes out. */}
        <span className="text-[12px] leading-none" style={{ color: "var(--text-secondary)" }}>
          · {chipNames(reaction.nicks, ownNick)}
        </span>
      </button>
    </Tooltip>
  );
}

/**
 * The controls that answer a message: reply to it, react to it, or both.
 *
 * The mockup draws no control at rest, so the pair appears with the pointer,
 * and with focus landing anywhere in the row — which makes a link or a reply
 * quote a route to it.
 *
 * They used to be laid over the far end of the measure to avoid taking room.
 * A long line then ran underneath them and could not be clicked, so they have
 * a column of their own and the room is reserved whether or not they are drawn.
 */
export function RowControls({
  alone,
  onReply,
  onPick,
  onBookmark,
  bookmarked,
}: {
  alone: boolean;
  onReply: (() => void) | null;
  onPick: ((emoji: string) => void) | null;
  onBookmark: (() => void) | null;
  bookmarked: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [above, setAbove] = useState(true);
  const [room, setRoom] = useState(MENU_HEIGHT);
  const [mostUsed, setMostUsed] = useState(quickReactions);
  const anchor = useRef<HTMLButtonElement>(null);

  // The timeline is the ceiling and floor: a pane's, so a split measures its
  // own. Prefer the side with more room when neither fits the whole picker;
  // otherwise a row near the composer opens underneath it and makes the reader
  // scroll to reach the control they just opened. What does not fit comes off
  // the emoji grid, which scrolls, so the row above it is never cut off.
  useLayoutEffect(() => {
    if (!open) return;
    const button = anchor.current;
    if (!button) return;
    const timeline = button.closest("[data-ui='timeline']")?.getBoundingClientRect();
    const buttonRect = button.getBoundingClientRect();
    const roomAbove = buttonRect.top - (timeline?.top ?? 0);
    const roomBelow = (timeline?.bottom ?? window.innerHeight) - buttonRect.bottom;
    const opensAbove = roomAbove >= MENU_HEIGHT + PICKER_GAP || roomAbove >= roomBelow;
    setAbove(opensAbove);
    setRoom((opensAbove ? roomAbove : roomBelow) - PICKER_GAP);
  }, [open]);

  return (
    <span
      className={clsx(
        // `alone` is the pair in their own column, which appears with the
        // pointer. The chips' own `+` sits among them and is always drawn.
        alone && !open && "hidden group-focus-within:block group-hover:block",
      )}
      onKeyDown={(event) => {
        if (event.key !== "Escape" || !open) return;
        event.stopPropagation();
        setOpen(false);
        anchor.current?.focus();
      }}
      // Tabbing or clicking away closes it. Leaving it open behind a pane the
      // user has moved on from is a popover they have to come back to dismiss.
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setOpen(false);
      }}
    >
      {/* Two, in the column MessageRow reserves for them: reply, and `+` for
          everything else. They once grew to six — three quick reactions and a
          pin beside the pair — and spilled out of the column over the end of
          the line they belonged to, which could then not be read or clicked.
          The rest live at the top of the `+` menu, one click further. */}
      <span className="relative inline-flex gap-0.5">
        {onReply !== null && (
          <button
            type="button"
            aria-label="Reply to this message"
            onClick={onReply}
            className={clsx(PAIR, QUIET, "hover:bg-[var(--surface-hover)]")}
            style={{ color: "var(--text-muted)" }}
          >
            <span
              aria-hidden="true"
              className="font-[family-name:var(--font-mono)] text-[14px] leading-none"
            >
              ↩
            </span>
          </button>
        )}
        {onPick === null && onBookmark !== null && (
          // No menu to hold it, so the pin keeps the second place.
          <BookmarkButton onBookmark={onBookmark} bookmarked={bookmarked} look={PAIR} />
        )}
        {onPick !== null && (
          <>
            <button
              ref={anchor}
              type="button"
              aria-expanded={open}
              aria-label="Add a reaction"
              onClick={() => setOpen((was) => !was)}
              className={clsx(PAIR, QUIET, "hover:bg-[var(--surface-hover)]")}
              style={{ color: "var(--text-muted)" }}
            >
              <span
                aria-hidden="true"
                className="font-[family-name:var(--font-mono)] text-[14px] leading-none"
              >
                +
              </span>
            </button>

            {open && (
              <span
                className={clsx(
                  "absolute right-0 z-10 flex flex-col rounded-[var(--radius-md)] border border-[var(--border-default)] bg-[var(--surface-overlay)] p-1 shadow-[var(--shadow-overlay)]",
                  above ? "bottom-full mb-1" : "top-full mt-1",
                )}
                style={{ maxHeight: room }}
              >
                <span className="mb-1 flex shrink-0 gap-0.5 border-b border-[var(--border-subtle)] pb-1">
                  {mostUsed.map((emoji) => (
                    <button
                      key={emoji}
                      type="button"
                      aria-label={`React with ${emoji}`}
                      onClick={() => {
                        onPick(emoji);
                        recordRecent(emoji);
                        setMostUsed(quickReactions());
                        setOpen(false);
                        anchor.current?.focus();
                      }}
                      className={clsx(CHIP, QUIET, "hover:bg-[var(--surface-hover)]")}
                    >
                      <span aria-hidden="true" className="text-[14px] leading-none">
                        {emoji}
                      </span>
                    </button>
                  ))}
                  {onBookmark !== null && (
                    <span className="ml-auto">
                      <BookmarkButton
                        onBookmark={() => {
                          onBookmark();
                          setOpen(false);
                          anchor.current?.focus();
                        }}
                        bookmarked={bookmarked}
                        look={CHIP}
                      />
                    </span>
                  )}
                </span>
                <Suspense fallback={null}>
                  <EmojiPicker
                    ariaLabel="React with"
                    className="flex min-h-0 flex-col"
                    onPick={(emoji) => {
                      onPick(emoji);
                      setOpen(false);
                      anchor.current?.focus();
                    }}
                  />
                </Suspense>
              </span>
            )}
          </>
        )}
      </span>
    </span>
  );
}

function BookmarkButton({
  onBookmark,
  bookmarked,
  look,
}: {
  onBookmark: () => void;
  bookmarked: boolean;
  look: string;
}) {
  return (
    <button
      type="button"
      aria-label={bookmarked ? "Remove bookmark" : "Bookmark this message"}
      aria-pressed={bookmarked}
      onClick={onBookmark}
      className={clsx(look, QUIET, "hover:bg-[var(--surface-hover)]")}
      style={{ color: bookmarked ? "var(--accent)" : "var(--text-muted)" }}
    >
      <Icon name="pin" size={14} />
    </button>
  );
}

/** As many names as a chip has room for, and how many more. */
const CHIP_NAMES = 3;

function chipNames(nicks: readonly string[], ownNick: string | null): string {
  const shown = nicks
    .slice(0, CHIP_NAMES)
    .map((nick) => (nick === ownNick ? "you" : nick))
    .join(", ");
  const rest = nicks.length - CHIP_NAMES;
  return rest > 0 ? `${shown} +${rest}` : shown;
}

/** Arrival order, which is the order the protocol delivered them in. Your own
 * nick is written as `you`, so whether you are already in the list is legible
 * without matching your own name against it. */
function reactorNames(nicks: readonly string[], ownNick: string | null): string {
  const shown = nicks
    .slice(0, NAMES_SHOWN)
    .map((nick) => (nick === ownNick ? "you" : nick))
    .join(", ");
  const rest = nicks.length - NAMES_SHOWN;
  return rest > 0 ? `${shown} and ${rest} more` : shown;
}
