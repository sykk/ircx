import clsx from "clsx";
import { ClassicBlock, ClassicDay, ClassicSystem, useClassic } from "./Classic";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties, UIEvent } from "react";
import { useVirtualizer, type VirtualItem, type Virtualizer } from "@tanstack/react-virtual";
import type { ChatMessage, PageBackOutcome } from "@/types";
import { ipc } from "@/lib/ipc";
import { probe } from "@/lib/probe";
import { nickColor } from "@/lib/nickColor";
import { displayChord, DEFAULT_BINDINGS, type ActionId } from "@/lib/keybindings";
import { useHotkeys } from "@/hooks/useHotkeys";
import { readingMeasure } from "@/lib/theme";
import { EMPTY_TIMELINE, TIMELINE_CAP, serverMsgid, useAppStore } from "@/store";
import { isHighlight, targetKey, useMembers, useTimelineForView, useView, type HighlightRule } from "@/store/selectors";
import type { TimelineState, ViewId } from "@/store/types";
import { DateSeparator, GapDivider, HistoryDivider, UnreadDivider } from "./Divider";
import { Clock } from "./Clock";
import { useFrameMessages } from "./frameMessages";
import { assignGroups } from "./groups";
import { MessageBlock, NICK_RAIL_CHARS, nickRailWidth, timelineBlockLayout } from "./MessageBlock";
import { SystemMessage } from "./SystemMessage";
import { TypingIndicator } from "./TypingIndicator";
import { buildRows, rowIndexOfMessage, rowMessages, type TimelineRow } from "./rows";

import { raisedByAnchor, usePrependAnchor, type Offsets } from "./scrollAnchor";

const PAGE_SIZE = 200;
export const ESTIMATED_ROW_PX = 46;
/** Distance from the top that triggers the next page of history. */
export const LOAD_OLDER_PX = 400;
/** Slack below the bottom that still counts as following the conversation. */
const STUCK_PX = 48;
const FLASH_MS = 1_200;

/** Whether a row the virtualiser has just measured at a new height is one the
 * pane should be paid back for. */
function paysForGrowthAbove(
  item: VirtualItem,
  _delta: number,
  instance: Virtualizer<HTMLDivElement, Element>,
): boolean {
  // `scrollAdjustments` is what the virtualiser has already written this tick
  // and not yet heard a scroll event for, so the fold is the offset plus it.
  const fold = (instance.scrollOffset ?? 0) + instance.scrollAdjustments;
  return instance.itemSizeCache.has(item.key) ? item.end <= fold : item.start < fold;
}

export function Timeline({ view, catchUp = false }: { view: ViewId | null; catchUp?: boolean }) {
  const pane = useView(view);

  if (!pane || !pane.network) {
    return (
      <div className="grid h-full place-items-center text-[12px]" style={{ color: "var(--text-muted)" }}>
        No conversation open
      </div>
    );
  }

  // Remounting on target switch drops the measurement cache and fold state,
  // both of which belong to the conversation being left.
  const conversation = targetKey(pane.network, pane.target);
  return (
    <TimelineFor
      key={conversation}
      view={pane.id}
      network={pane.network}
      target={pane.target}
      catchUp={catchUp}
    />
  );
}

interface TimelineForProps {
  view: ViewId;
  network: string;
  target: string;
  catchUp: boolean;
}

function TimelineFor({ view, network, target, catchUp }: TimelineForProps) {
  const timeline = useTimelineForView(view);
  const active = useAppStore((s) => s.activeViewId === view);
  const ownNick = useAppStore((s) => s.networks[network]?.currentNick ?? null);
  const highlightWords = useAppStore((s) => s.highlightWords);
  const hushedNicks = useAppStore((s) => s.hushedNicks);
  const measure = useAppStore((s) => s.presentation.measure);
  // One object, so everything below decides loudness from the same rule rather
  // than part of it.
  const highlight = useMemo<HighlightRule>(
    () => ({ nick: ownNick, words: highlightWords, hushed: hushedNicks }),
    [ownNick, highlightWords, hushedNicks],
  );
  const canTag = useAppStore(
    (s) => s.networks[network]?.capsEnabled.includes("message-tags") ?? false,
  );
  const [flashId, setFlashId] = useState<string | null>(null);
  const [stickyAuthor, setStickyAuthor] = useState<ChatMessage | null>(null);
  const [focusedGroup, setFocusedGroup] = useState<string | null>(null);
  const requestedJump = useAppStore((s) => s.messageJump[view] ?? null);
  const requestedLatest = useAppStore((s) => s.latestJump[view] ?? false);
  const [loadError, setLoadError] = useState<string | null>(null);
  // The message the server was asked the page behind, when that ask passed its
  // deadline with no answer.
  const [waitingBehind, setWaitingBehind] = useState<string | null>(null);
  // Whether the page in flight is one this pane asked for.
  const [askedForPage, setAskedForPage] = useState(false);
  const scrollRef = useRef<HTMLDivElement>(null);
  // Read once: from the restore onwards the scroller owns the position, and
  // reading it as a subscription would fight every scroll event with a stale
  // value.
  const restoreTo = useRef(useAppStore.getState().viewAnchor[view] ?? null);
  const { messages: storedMessages, unreadFrom, detachedAt } = timeline;
  const messages = useFrameMessages(storedMessages);
  const [following, setFollowing] = useState(
    restoreTo.current === null && unreadFrom === null,
  );
  const followingRef = useRef(following);
  const [caughtUp, setCaughtUp] = useState(unreadFrom === null);
  const mentionCursor = useRef(-1);

  // Who is in the channel, which is what tells an address from a colon.
  const members = useMembers(network, target);
  const present = useMemo(() => members.map((member) => member.nick), [members]);
  const groups = useMemo(() => assignGroups(messages, present), [messages, present]);
  useEffect(() => {
    if (focusedGroup !== null && ![...groups.values()].some((group) => group.id === focusedGroup)) {
      setFocusedGroup(null);
    }
  }, [focusedGroup, groups]);
  // Folded once here rather than per message: who is in the conversation is
  // what tells somebody addressing the reader from a service talking about
  // them.
  const roster = useMemo(
    () => new Set(present.map((nick) => nick.toLowerCase())),
    [present],
  );

  const visibleMessages = useMemo(
    () => catchUp ? catchUpMessages(messages, unreadFrom, highlight, roster) : messages,
    [messages, unreadFrom, highlight, roster, catchUp],
  );

  const rows = useMemo(
    () =>
      buildRows(visibleMessages, catchUp ? null : unreadFrom, highlight, groups, roster, detachedAt),
    [visibleMessages, catchUp, unreadFrom, highlight, groups, roster, detachedAt],
  );
  const seam = rows.find((row) => row.kind === "unread")?.seam ?? null;
  const unreadAt = rows.findIndex((row) => row.kind === "unread");
  const mentions = useMemo(() => {
    if (unreadFrom === null) return [];
    const start = messages.findIndex((message) => message.id === unreadFrom);
    if (start === -1) return [];
    return messages.slice(start).filter((message) => isHighlight(message, highlight, roster));
  }, [messages, unreadFrom, highlight, roster]);
  // A `+reply` names its parent the way the server does, and for a message we
  // sent that is the `msgid` tag its echo carried, not the local id the UI drew
  // it with.
  const byId = useMemo(() => {
    const map = new Map<string, ChatMessage>();
    for (const m of messages) {
      map.set(m.id, m);
      const server = serverMsgid(m);
      if (server !== null) map.set(server, m);
    }
    return map;
  }, [messages]);

  // The read is over, whoever it belonged to, so the next one has to be asked
  // for again before this pane draws anything about it.
  useEffect(() => {
    if (!timeline.loadingOlder) setAskedForPage(false);
  }, [timeline.loadingOlder]);

  const waiting = waitingBehind !== null && messages[0]?.id === waitingBehind;
  const loadingHere = timeline.loadingOlder && askedForPage;
  const head =
    catchUp || rows.length === 0
      ? null
      : historyHead(timeline, loadError, waiting, loadingHere);
  const headRef = useRef<HTMLDivElement>(null);
  // The head is the first thing in the scroller, so the list starts that far
  // down it.
  const [headPx, setHeadPx] = useState(0);
  useLayoutEffect(() => {
    setHeadPx(headRef.current?.offsetHeight ?? 0);
  }, [head]);

  // React Compiler cannot memoize around the virtualiser's mutable instance, so
  // it skips this component.
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => ESTIMATED_ROW_PX,
    getItemKey: (index) => rows[index]?.id ?? index,
    scrollMargin: headPx,
    overscan: 10,
  });
  // On the instance and not in the options above, which is where it looks like
  // it belongs.
  virtualizer.shouldAdjustScrollPositionOnItemSizeChange = paysForGrowthAbove;

  /** Where a message's own line starts and ends inside its row, and undefined
   * where the row is not on the screen to be measured. */
  const lineBoxInRow = useCallback((id: string) => {
    const drawn = scrollRef.current?.querySelectorAll<HTMLElement>("[data-msgid]");
    // Compared rather than selected on.
    const line = [...(drawn ?? [])].find((candidate) => candidate.dataset.msgid === id);
    const row = line?.closest<HTMLElement>("[data-index]");
    if (!line || !row) return undefined;
    const box = line.getBoundingClientRect();
    const top = row.getBoundingClientRect().top;
    return { top: box.top - top, bottom: box.bottom - top };
  }, []);

  /** The row drawn at a place in the list, or null where it is off the screen. */
  const drawnRow = useCallback(
    (index: number) => scrollRef.current?.querySelector<HTMLElement>(`[data-index="${index}"]`) ?? null,
    [],
  );

  // The anchor works in messages, the virtualiser in rows, and this is the
  // whole of the translation.
  const offsets = useMemo<Offsets>(
    () => ({
      offsetOfMessage: (id) => {
        const index = rowIndexOfMessage(rows, id);
        if (index === -1) return undefined;
        // For the side effect, and it is the whole reason the anchor works.
        virtualizer.getTotalSize();
        return virtualizer.getOffsetForIndex(index, "start")?.[0];
      },
      lineBoxInRow,
      rowUnmeasured: (id) => {
        const index = rowIndexOfMessage(rows, id);
        if (index === -1) return false;
        const drawn = drawnRow(index);
        if (drawn === null) return false;
        virtualizer.getTotalSize();
        const known = virtualizer.getVirtualItems().find((item) => item.index === index)?.size;
        // A fraction of a pixel is a browser rounding a border box, not a
        // measurement the virtualiser has yet to hear about.
        return known !== undefined && Math.abs(known - drawn.offsetHeight) > 1;
      },
      messageAtOffset: (offset) => {
        const from = virtualizer.getVirtualItemForOffset(offset)?.index;
        if (from === undefined) return undefined;
        for (let index = from; index < rows.length; index++) {
          const first = rowMessages(rows[index]!)[0];
          if (!first) continue;
          const drawn = drawnRow(index);
          // `getTotalSize` for `offsetOfMessage`'s reason.
          virtualizer.getTotalSize();
          const start = virtualizer.getOffsetForIndex(index, "start")?.[0];
          // The rows rendered on the commit a page lands in are the ones the
          // old scroll offset asked for, so the row under the new offset is
          // often not among them.
          if (drawn === null || start === undefined) return first.id;
          const top = drawn.getBoundingClientRect().top;
          let found = first.id;
          // The last line the offset has reached, which is the one it is drawn
          // inside.
          for (const line of drawn.querySelectorAll<HTMLElement>("[data-msgid]")) {
            if (start + (line.getBoundingClientRect().top - top) > offset) break;
            found = line.dataset.msgid ?? found;
          }
          return found;
        }
        return undefined;
      },
    }),
    [rows, virtualizer, lineBoxInRow, drawnRow],
  );

  // `headPx` and not the head itself.
  const { record: recordAnchor, release: releaseAnchor } = usePrependAnchor(
    scrollRef,
    headRef,
    visibleMessages,
    offsets,
    headPx,
    view,
  );

  // What the rows are known to measure — the number the sizer below is drawn
  // at.
  const measuredPx = virtualizer.getTotalSize();

  // On the messages rather than the row count.
  useLayoutEffect(() => {
    if (followingRef.current && rows.length > 0) {
      probe("follow", { view, rows: rows.length });
      virtualizer.scrollToIndex(rows.length - 1, { align: "end" });
    }
  }, [visibleMessages, rows.length, measuredPx, virtualizer, view]);

  // Through the virtualiser rather than by assigning `scrollTop`.
  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (restoreTo.current === null || !el || el.clientHeight === 0) return;
    const index = rows.findIndex((row) => row.id === restoreTo.current);
    if (index === -1) return;
    const target = virtualizer.getOffsetForIndex(index, "start")?.[0];
    if (target !== undefined && Math.abs(el.scrollTop - target) <= 1) return;
    probe("restore", { view, index, target: target ?? null, top: el.scrollTop });
    virtualizer.scrollToIndex(index, { align: "start" });
  });

  /** The reader has taken the pane over, so stop putting it back. */
  const takeOver = useCallback(() => {
    restoreTo.current = null;
    releaseAnchor();
  }, [releaseAnchor]);

  /** Says which of the three things happened, because the caller below cannot
   * tell them apart from the outside and one of them is not an answer. */
  const loadOlder = useCallback(async (): Promise<"skipped" | "read" | "failed"> => {
    const key = targetKey(network, target);
    const store = useAppStore.getState();
    // A channel restored across a restart has no entry at all until something
    // is filed under it, and that is exactly the pane with an archive to read.
    const current = store.timelines[key] ?? EMPTY_TIMELINE;
    if (!current.hasMore) return "skipped";
    // A read for this very page is already out, from this pane or the one
    // beside it.
    if (current.loadingOlder) {
      setAskedForPage(true);
      return "skipped";
    }
    // Nothing has moved since the server was asked for the page behind this
    // very message, so the archive can only answer what it answered then and
    // the request would come out identical (#487).
    if (current.messages[0]?.id === current.askedBehind) return "skipped";

    setAskedForPage(true);
    store.setLoadingOlder(key, true);
    try {
      const older = await ipc.loadHistory({
        network,
        target,
        before: current.messages[0]?.timestamp ?? null,
        // Which message the timestamp belongs to, because a channel can say a
        // dozen things inside one millisecond and the archive would otherwise
        // have to skip all of them to answer (#619).
        beforeId: current.messages[0]?.id ?? null,
        limit: PAGE_SIZE,
      });
      setLoadError(null);
      // A full page leaves more on disk, so the archive is still the answer to
      // the next scroll and the server is not asked at all.
      const live = useAppStore.getState().timelines[key] ?? current;
      const oldest = olderOf(older[0], live.messages[0]);
      let more = older.length === PAGE_SIZE;
      let outcome: PageBackOutcome | null = null;
      if (!more) {
        // Armed before the ask goes out rather than after its answer comes
        // back, because the window a second identical request can open in is
        // the round trip itself.
        useAppStore.getState().setAskedBehind(key, oldest?.id ?? null);
        outcome = await pageBack(network, target, oldest);
        // A server that has not answered yet has not said the history ends
        // here either, so the pane keeps both the page it is owed and the one
        // that may be behind it.
        more = outcome !== "end";
        if (outcome === "more") {
          // The guard comes off in the store, and only for the batch naming
          // this ask (#540).
          const held = useAppStore.getState().timelines[key];
          const answered = (held?.askedBehind ?? null) !== (oldest?.id ?? null);
          const stillOldest = (held?.messages[0]?.id ?? oldest?.id) === oldest?.id;
          // The page came back, and there was nothing in it this reader did not
          // already hold.
          if (answered && stillOldest) more = false;
        } else {
          // Only a page still coming is worth refusing a scroll for.
          useAppStore.getState().setAskedBehind(key, null);
        }
      }
      setWaitingBehind(outcome === "waiting" ? (oldest?.id ?? null) : null);
      // Where the history ends when the answer carries nothing new is the
      // store's to say, off the batch that names this ask (#540).
      useAppStore.getState().prependHistory(key, older, more);
      return "read";
    } catch (e) {
      setLoadError(String(e));
      useAppStore.getState().setLoadingOlder(key, false);
      return "failed";
    }
  }, [network, target]);

  // A pane holding less than a screenful cannot be scrolled, so the handler
  // below never fires and the rest of the archive is out of reach.
  const stalled = useRef(false);
  useEffect(() => {
    const el = scrollRef.current;
    if (catchUp || stalled.current || !el) return;
    if (el.scrollHeight - el.clientHeight > LOAD_OLDER_PX) return;
    if (!timeline.hasMore || timeline.loadingOlder) return;
    if (messages.length >= TIMELINE_CAP) return;

    const held = messages.length;
    void loadOlder().then((outcome) => {
      // A skip is another read already in flight, which is not this pane
      // running out of things to ask for.
      if (outcome === "skipped") return;
      const key = targetKey(network, target);
      const now = useAppStore.getState().timelines[key]?.messages.length ?? held;
      if (outcome === "failed" || now === held) stalled.current = true;
    });
  }, [loadOlder, messages, timeline.hasMore, timeline.loadingOlder, network, target, catchUp]);

  const updateStickyAuthor = useCallback(() => {
    const scroller = scrollRef.current;
    if (scroller === null) return;
    const top = scroller.getBoundingClientRect().top;
    const drawn = scroller.querySelectorAll<HTMLElement>("[data-index]");
    let next: ChatMessage | null = null;

    for (const element of drawn) {
      const box = element.getBoundingClientRect();
      if (box.top > top || box.bottom <= top) continue;
      const index = Number(element.dataset.index);
      const row = rows[index];
      const head = element.querySelector<HTMLElement>("[data-ui='message-head']");
      if (row?.kind === "block" && head !== null && head.getBoundingClientRect().bottom <= top) {
        next = row.messages[0] ?? null;
      }
      break;
    }

    setStickyAuthor((current) => (current?.id === next?.id ? current : next));
  }, [rows]);

  const onScroll = useCallback((event: UIEvent<HTMLDivElement>) => {
    const el = scrollRef.current;
    if (!el) return;
    // The anchor putting the pane back, telling the virtualiser so.
    if (raisedByAnchor(event.nativeEvent)) return;
    // Every write to `scrollTop` raises one of these, whoever made it — the
    // reader's wheel, the anchor, and the virtualiser correcting for a row it
    // has just measured.
    probe("scroll", { view, top: el.scrollTop, sh: el.scrollHeight, ch: el.clientHeight });
    recordAnchor();
    // A pane waiting to be put back is at the top because nothing has moved it
    // yet, not because anybody read their way there.
    if (restoreTo.current !== null) return;
    const following = el.scrollHeight - el.scrollTop - el.clientHeight < STUCK_PX;
    followingRef.current = following;
    setFollowing(following);
    if (following && seam !== null) setCaughtUp(true);
    // The row at the top of the screen, not the offset it happens to sit at.
    const top = following ? undefined : virtualizer.getVirtualItemForOffset(el.scrollTop);
    useAppStore
      .getState()
      .setViewAnchor(view, top === undefined ? null : (rows[top.index]?.id ?? null));
    if (!catchUp && el.scrollTop < LOAD_OLDER_PX) void loadOlder();
    updateStickyAuthor();
  }, [loadOlder, view, rows, virtualizer, recordAnchor, catchUp, seam, updateStickyAuthor]);

  const jump = useCallback(
    (msgid: string) => {
      // Rows and the flash are keyed by the id the UI drew, so the server's
      // name for the message has to be resolved to it first.
      const id = byId.get(msgid)?.id;
      if (id === undefined) return;
      const index = rowIndexOfMessage(rows, id);
      if (index === -1) return;
      followingRef.current = false;
      setFollowing(false);
      virtualizer.scrollToIndex(index, { align: "center" });
      setFlashId(id);
    },
    [byId, rows, virtualizer],
  );

  const jumpUnread = useCallback(() => {
    if (unreadAt === -1) return;
    followingRef.current = false;
    setFollowing(false);
    setCaughtUp(false);
    virtualizer.scrollToIndex(unreadAt, { align: "start" });
  }, [unreadAt, virtualizer]);

  const jumpMention = useCallback(() => {
    if (mentions.length === 0) return;
    mentionCursor.current = (mentionCursor.current + 1) % mentions.length;
    jump(mentions[mentionCursor.current]!.id);
  }, [jump, mentions]);

  const jumpLatest = useCallback(async () => {
    if (rows.length === 0) return;
    // The last row held is not the latest message when a search jump left the
    // window short of the present (#618), so on a detached window this reads
    // the tail back before scrolling to it.
    if (detachedAt !== null) {
      try {
        const tail = await ipc.loadHistory({
          network,
          target,
          // The newest page the archive holds, which is what `before` null is
          // answered with — there is no boundary message to name.
          before: null,
          beforeId: null,
          limit: PAGE_SIZE,
        });
        setLoadError(null);
        useAppStore.getState().replaceHistory(targetKey(network, target), tail);
      } catch (e) {
        setLoadError(String(e));
        return;
      }
      // Where to scroll to is a row of a list this render does not have yet, so
      // the ask is filed the way the composer files it after sending a line.
      useAppStore.getState().setLatestJump(view, true);
      return;
    }
    followingRef.current = true;
    setFollowing(true);
    setCaughtUp(true);
    useAppStore.getState().setViewAnchor(view, null);
    virtualizer.scrollToIndex(rows.length - 1, { align: "end" });
  }, [detachedAt, network, rows.length, target, view, virtualizer]);

  useHotkeys({
    "timeline.unread": () => {
      if (!active || unreadAt === -1) return false;
      jumpUnread();
    },
    "timeline.nextMention": () => {
      if (!active || mentions.length === 0) return false;
      jumpMention();
    },
    "timeline.latest": () => {
      if (!active || rows.length === 0) return false;
      void jumpLatest();
    },
  });

  const placedAtUnread = useRef(false);
  // A retargeted pane mounts before it has a height.
  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (
      placedAtUnread.current ||
      unreadAt === -1 ||
      restoreTo.current !== null ||
      !el ||
      el.clientHeight === 0
    ) {
      return;
    }
    const target = virtualizer.getOffsetForIndex(unreadAt, "start")?.[0];
    const reachable =
      target === undefined ? undefined : Math.min(target, el.scrollHeight - el.clientHeight);
    if (reachable !== undefined && Math.abs(el.scrollTop - reachable) <= 1) {
      placedAtUnread.current = true;
      return;
    }
    virtualizer.scrollToIndex(unreadAt, { align: "start" });
  });

  useLayoutEffect(() => {
    if (requestedJump === null || !byId.has(requestedJump)) return;
    jump(requestedJump);
    useAppStore.getState().setMessageJump(view, null);
  }, [requestedJump, byId, jump, view]);
  // The line the reader just sent is the last row, so this is the pill they did
  // not have to find.
  useEffect(() => {
    if (!requestedLatest || rows.length === 0) return;
    void jumpLatest();
    useAppStore.getState().setLatestJump(view, false);
  }, [requestedLatest, rows.length, jumpLatest, view]);
  useEffect(() => {
    if (!flashId) return;
    const id = setTimeout(() => setFlashId(null), FLASH_MS);
    return () => clearTimeout(id);
  }, [flashId]);

  const parentOf = useCallback((msgid: string) => byId.get(msgid), [byId]);

  // Nothing is drawn optimistically.
  const react = useCallback(
    (msgid: string, emoji: string, active: boolean) => {
      void ipc.react(network, target, msgid, emoji, active).catch(() => undefined);
    },
    [network, target],
  );

  const reply = useCallback(
    (msgid: string) => useAppStore.getState().setReplyTo(network, target, msgid),
    [network, target],
  );

  const items = virtualizer.getVirtualItems();

  return (
    <div
      className="flex h-full min-h-0 flex-col"
      data-ui="timeline"
      style={{ "--timeline-reading-measure": readingMeasure(measure) } as CSSProperties}
    >
      <div className="relative min-h-0 flex-1">
        <div
          ref={scrollRef}
          onScroll={onScroll}
          onWheel={takeOver}
          onPointerDown={takeOver}
          onKeyDown={takeOver}
          data-testid="timeline-scroller"
          className="h-full overflow-x-hidden overflow-y-auto"
          style={{ overflowAnchor: "none" }}
        >
          {/* At least the pane's height, so a conversation too short to fill it
              sits on the composer, where the next line lands. */}
          <div className="flex min-h-full flex-col">
            {/* Sticky inside the scroller rather than absolute over it, and of no
                height so it takes no room in the flow. The band stops passing
                clicks through to the row it paints over (#584), and a wheel finds
                the scroller in its own ancestors — over a sibling it found
                nothing, and the strip the band covers stopped scrolling. */}
            {stickyAuthor !== null && (
              <div className="sticky top-0 z-10 h-0 shrink-0">
                <StickyAuthor message={stickyAuthor} />
              </div>
            )}
            {head !== null && (
              <div
                ref={headRef}
                data-testid="timeline-head"
                className={clsx("shrink-0 px-4 py-1 text-center text-[11px]", rows.length > 0 && "mt-auto")}
                style={{ color: loadError ? "var(--danger)" : "var(--text-faint)" }}
              >
                {head}
              </div>
            )}
            <div
              data-testid="timeline-sizer"
              className={clsx("relative w-full shrink-0", head === null && rows.length > 0 && "mt-auto")}
              style={{ height: virtualizer.getTotalSize() }}
            >
              {items.map((item) => (
                <div
                  key={item.key}
                  data-index={item.index}
                  ref={virtualizer.measureElement}
                  className="absolute top-0 left-0 w-full"
                  style={{ transform: `translateY(${item.start - headPx}px)` }}
                >
                  {renderRow(rows[item.index]!, {
                    ownNick,
                    highlight,
                    parentOf,
                    onJump: jump,
                    canTag,
                    onReact: react,
                    onReply: reply,
                    flashId,
                    present: roster,
                    focusedGroup,
                    onFocusGroup: (group) => setFocusedGroup(group === focusedGroup ? null : group),
                  })}
                </div>
              ))}
            </div>
            {rows.length === 0 && (
              <div
                className="grid flex-1 place-items-center text-[12px]"
                style={{ color: "var(--text-muted)" }}
              >
                {catchUp ? "Nothing to catch up on" : "Nothing here yet"}
              </div>
            )}
          </div>
        </div>
        {focusedGroup !== null && (
          <button
            type="button"
            onClick={() => setFocusedGroup(null)}
            className="absolute top-3 right-3 z-10 rounded-[var(--radius-md)] border border-[var(--border-default)] bg-[var(--surface-overlay)] px-2.5 py-1 text-[12px] text-[var(--text-primary)] shadow-[var(--shadow-overlay)] hover:bg-[var(--surface-hover)]"
          >
            Show all conversations
          </button>
        )}
        {!caughtUp && seam !== null ? (
          <CatchUpControls
            messages={seam.messages}
            mentions={mentions.length}
            onUnread={jumpUnread}
            onMention={jumpMention}
            onLatest={() => void jumpLatest()}
          />
        ) : (!following || detachedAt !== null) && rows.length > 0 ? (
          <button
            type="button"
            onClick={() => void jumpLatest()}
            className="absolute bottom-3 left-1/2 z-10 -translate-x-1/2 rounded-[var(--radius-md)] border border-[var(--border-default)] bg-[var(--surface-overlay)] px-2.5 py-1 font-[family-name:var(--font-ui)] text-[12px] text-[var(--text-primary)] shadow-[var(--shadow-overlay)] hover:bg-[var(--surface-hover)]"
          >
            Jump to latest
          </button>
        ) : null}
      </div>

      <TypingIndicator network={network} target={target} />
    </div>
  );
}

function StickyAuthor({ message }: { message: ChatMessage }) {
  const { align, clock, clockSide, nickAtRail, nickBrackets, nickColors, spine } = useAppStore(
    (s) => s.presentation,
  );
  const name = nickBrackets ? `<${message.sender.nick}>` : message.sender.nick;
  const nameColor = nickColors ? nickColor(message.sender.nick) : "var(--text-primary)";
  const layout = timelineBlockLayout(spine, clockSide, clock, nickAtRail);

  return (
    <div
      aria-hidden="true"
      className="absolute top-0 left-0 z-10 w-full bg-[var(--surface-base)]"
      data-ui="sticky-author"
    >
      <div
        className="grid"
        style={{
          width: "100%",
          maxWidth: layout.maxWidth,
          marginInline: align === "center" ? "auto" : undefined,
          gridTemplateColumns: layout.columns,
          paddingLeft: "var(--timeline-rail-pad)",
          paddingRight: "16px",
        }}
      >
        {layout.clockAtRail && layout.clockColumn !== null && (
          <div style={{ gridColumn: layout.clockColumn, gridRow: 1 }}>
            <Clock at={message.timestamp} column />
          </div>
        )}
        {/* Mirrors the block below it exactly, down to which column carries
            the name — a sticky header the reader is scrolling past that
            disagreed with the row underneath about where the name sits would
            read as a glitch rather than as the same run. Each of these two
            names its own row: two items that share no column and leave the
            row to auto-placement do not reliably land in the same one. The
            brackets sit outside the part that shrinks, the name's box is a
            maximum rather than a flex remainder, and `text-align: right` on
            the run is what hugs a short name to the spine — as it is below. */}
        {nickAtRail && layout.nickColumn !== null ? (
          <span
            className="block text-right font-[family-name:var(--font-mono)] text-[13px] font-semibold whitespace-nowrap"
            style={{
              gridColumn: layout.nickColumn,
              gridRow: 1,
              width: `${nickRailWidth(nickBrackets)}ch`,
              color: nameColor,
            }}
            title={message.sender.nick}
          >
            {nickBrackets && "<"}
            <span
              className="inline-block truncate align-bottom"
              style={{ maxWidth: `${NICK_RAIL_CHARS}ch` }}
            >
              {message.sender.nick}
            </span>
            {nickBrackets && ">"}
          </span>
        ) : (
          <div
            data-ui="message-head"
            className="flex items-baseline gap-2"
            style={{ gridColumn: layout.contentColumn, gridRow: 1 }}
          >
            {clockSide === "left" && <Clock at={message.timestamp} />}
            <span
              data-ui="message-nick"
              className="font-[family-name:var(--font-mono)] text-[13px] font-semibold"
              style={{ color: nameColor }}
            >
              {name}
            </span>
            {clockSide === "right" && <Clock at={message.timestamp} />}
          </div>
        )}
      </div>
    </div>
  );
}

function shortcut(action: ActionId): string {
  const binding = DEFAULT_BINDINGS.find((candidate) => candidate.action === action);
  return binding ? displayChord(binding.chord) : "";
}

function CatchUpControls({
  messages,
  mentions,
  onUnread,
  onMention,
  onLatest,
}: {
  messages: number;
  mentions: number;
  onUnread: () => void;
  onMention: () => void;
  onLatest: () => void;
}) {
  return (
    <div
      className="absolute right-3 bottom-3 flex items-center overflow-hidden rounded border text-[11px] shadow-[var(--shadow-overlay)]"
      style={{
        borderColor: "var(--border-strong)",
        background: "var(--surface-raised)",
        color: "var(--text-muted)",
      }}
      aria-label="Unread messages"
    >
      <button
        type="button"
        className="px-2.5 py-1.5 hover:bg-[var(--surface-hover)] focus-visible:bg-[var(--surface-hover)]"
        onClick={onUnread}
        title={`Unread messages (${shortcut("timeline.unread")})`}
      >
        {messages} unread
      </button>
      {mentions > 0 && (
        <button
          type="button"
          className="border-l px-2.5 py-1.5 hover:bg-[var(--surface-hover)] focus-visible:bg-[var(--surface-hover)]"
          style={{ borderColor: "var(--border-subtle)", color: "var(--divider-unread)" }}
          onClick={onMention}
          title={`Next mention (${shortcut("timeline.nextMention")})`}
        >
          {mentions} {mentions === 1 ? "mention" : "mentions"}
        </button>
      )}
      <button
        type="button"
        className="border-l px-2.5 py-1.5 hover:bg-[var(--surface-hover)] focus-visible:bg-[var(--surface-hover)]"
        style={{ borderColor: "var(--border-subtle)", color: "var(--accent)" }}
        onClick={onLatest}
        title={`Latest message (${shortcut("timeline.latest")})`}
      >
        Latest
      </button>
    </div>
  );
}

/** Whichever of two messages the conversation reached first, either of them
 * possibly being absent. */
function olderOf(
  a: ChatMessage | undefined,
  b: ChatMessage | undefined,
): ChatMessage | undefined {
  if (!a) return b;
  if (!b) return a;
  return Date.parse(a.timestamp) <= Date.parse(b.timestamp) ? a : b;
}

/** Asks the server for the page behind `oldest`, and answers whether another
 * may be behind that one — or that the server has not said yet. */
async function pageBack(
  network: string,
  target: string,
  oldest: ChatMessage | undefined,
): Promise<PageBackOutcome> {
  if (!oldest) return "end";
  // The ask is named by the message it is behind, which is what the guard is
  // armed with and so what the batch answering it has to come back carrying.
  return ipc.pageBack(
    network,
    target,
    oldest.timestamp,
    oldest.idIsLocal ? null : oldest.id,
    oldest.id,
  );
}

/** What the head of the scrolled content says about the history above it. */
function historyHead(
  timeline: TimelineState,
  loadError: string | null,
  waiting: boolean,
  loading: boolean,
): string | null {
  if (loadError !== null) return loadError;
  if (loading) return "Loading older messages";
  // Said in the faint colour the rest of these are, because a page the server
  // is taking its time over is not a failure to report.
  if (waiting) return "The server has not sent this page yet";
  return timeline.hasMore ? null : "Beginning of history";
}

export interface RowContext {
  ownNick: string | null;
  /** The reader's nick and the words beside it. */
  highlight: HighlightRule;
  parentOf: (msgid: string) => ChatMessage | undefined;
  onJump: (msgid: string) => void;
  canTag: boolean;
  onReact: (msgid: string, emoji: string, active: boolean) => void;
  onReply: (msgid: string) => void;
  flashId: string | null;
  present: ReadonlySet<string>;
  focusedGroup: string | null;
  onFocusGroup: (group: string | null) => void;
}

const IMPORTANT_CATCH_UP_KINDS = new Set<ChatMessage["kind"]>(["kick", "topic"]);

function catchUpMessages(
  messages: readonly ChatMessage[],
  unreadFrom: string | null,
  highlight: HighlightRule,
  present?: ReadonlySet<string>,
): ChatMessage[] {
  if (unreadFrom === null) return [];
  const unread = messages.findIndex((message) => message.id === unreadFrom);
  if (unread === -1) return [];

  const included = new Set<number>();
  for (let index = unread; index < messages.length; index += 1) {
    if (!isCatchUpMessage(messages[index]!, highlight, present)) continue;
    if (index > 0) included.add(index - 1);
    included.add(index);
    if (index + 1 < messages.length) included.add(index + 1);
  }

  return [...included]
    .sort((a, b) => a - b)
    .map((index) => messages[index]!);
}

function isCatchUpMessage(
  message: ChatMessage,
  highlight: HighlightRule,
  present?: ReadonlySet<string>,
): boolean {
  return (
    isHighlight(message, highlight, present) ||
    message.replyTo !== null ||
    (message.reactions?.length ?? 0) > 0 ||
    IMPORTANT_CATCH_UP_KINDS.has(message.kind)
  );
}

/** One row of a conversation, whichever of the five kinds it is. */
export function renderRow(row: TimelineRow, context: RowContext) {
  return <Row row={row} context={context} />;
}

/** A component rather than a branch in `renderRow`, so the kind of the theme in
 * force is read from the store. */
function Row({ row, context }: { row: TimelineRow; context: RowContext }) {
  const classic = useClassic();
  if (row.kind === "unread")
    return <UnreadDivider seam={row.seam} marker={classic === null ? "pill" : classic.marker} />;
  if (row.kind === "history") return <HistoryDivider opens={row.opens} />;
  if (row.kind === "gap") return <GapDivider />;
  if (classic !== null) {
    if (row.kind === "date") return <ClassicDay at={row.at} classic={classic} />;
    if (row.kind === "system")
      return <ClassicSystem messages={row.messages} classic={classic} ownNick={context.ownNick} />;
    return <ClassicBlock messages={row.messages} classic={classic} context={context} />;
  }
  if (row.kind === "date") return <DateSeparator at={row.at} />;
  if (row.kind === "system")
    return <SystemMessage messages={row.messages} ownNick={context.ownNick} />;
  return (
    <MessageBlock
      messages={row.messages}
      group={row.group}
      opensGroup={row.opensGroup}
      {...context}
    />
  );
}
