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

/**
 * Whether a row the virtualiser has just measured at a new height is one the
 * pane should be paid back for. Its own rule, term for term, minus the clause
 * that declines while the reader is scrolling up (#611).
 *
 * A row measured for the first time is compensated wherever it *starts* above
 * the fold, the whole of the block it was estimated at having been up there. A
 * row measured again is compensated only where it *ends* above the fold,
 * because one that spans the fold grew below the reader's eyes rather than
 * above them — the reader is inside that row, and #608's `grown` branch is what
 * answers for it.
 *
 * The clause taken out is deliberate upstream: it heads off re-measurements
 * chasing a scroll that is still moving. A conversation does not produce that
 * cascade. A row's height here is what its text and the pane's width make it,
 * so a row re-measured taller is a row whose content changed, and one that
 * merely scrolls back into the window measures what it measured before and asks
 * for nothing. What the clause costs is the case it cannot tell from a cascade:
 * a reaction landing on a line the reader has read past, a preview finishing, a
 * delivery failure gaining its reason. Each of them moves everything below it,
 * and the reader is below it.
 */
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
  // deadline with no answer. The request is still out and the page may still
  // arrive — and when it does, the conversation's oldest message is no longer
  // this one, which is what takes the line back off the head (#491).
  const [waitingBehind, setWaitingBehind] = useState<string | null>(null);
  // Whether the page in flight is one this pane asked for. `loadingOlder` is
  // the conversation's, and a split can hold one channel twice, so the store
  // alone says "loading" over a reader who asked for nothing (#516). The rest
  // of the head is already the pane's own: this is what makes that line so.
  const [askedForPage, setAskedForPage] = useState(false);
  const scrollRef = useRef<HTMLDivElement>(null);
  // Read once: from the restore onwards the scroller owns the position, and
  // reading it as a subscription would fight every scroll event with a stale
  // value. Cleared when the pane is back where it was and the reader has it.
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
  // it with. Both names have to reach the same message or a reply to your own
  // line quotes nothing.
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
  // down it. The virtualiser needs the offset to place rows and to scroll to
  // one; the rows themselves subtract it again, being laid out inside the list.
  const [headPx, setHeadPx] = useState(0);
  useLayoutEffect(() => {
    setHeadPx(headRef.current?.offsetHeight ?? 0);
  }, [head]);

  // React Compiler cannot memoize around the virtualiser's mutable instance, so
  // it skips this component. That is the trade for variable-height rows.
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
  // it belongs: `shouldAdjustScrollPositionOnItemSizeChange` is declared on the
  // virtualiser and read off it, and nothing copies it out of the options it is
  // passed in. Assigned in the render rather than in an effect because rows are
  // measured in this commit's ref callbacks, which run first.
  virtualizer.shouldAdjustScrollPositionOnItemSizeChange = paysForGrowthAbove;

  /**
   * Where a message's own line starts and ends inside its row, and undefined
   * where the row is not on the screen to be measured.
   *
   * The DOM rather than the virtualiser, which measures rows and cannot answer
   * this. It is the distance between two boxes inside one row, so the transform
   * the row is drawn at — a render behind on the commit a page lands in, which
   * is what #477 is about — cancels out of it.
   *
   * Both edges, because a message that rewraps is taller than it was and the
   * anchor holds whichever of the two the reader can see (#613).
   *
   * Undefined rather than zero, and the difference is the whole of what makes
   * this safe. The rows rendered on the commit a page lands in are the ones the
   * *old* scroll offset asks for, which after two hundred messages arrive above
   * the reader is a window that does not hold them; answering 0 there would move
   * every reader by the name over their own run. The anchor keeps what it last
   * measured for exactly this.
   */
  const lineBoxInRow = useCallback((id: string) => {
    const drawn = scrollRef.current?.querySelectorAll<HTMLElement>("[data-msgid]");
    // Compared rather than selected on: an id is the server's or this client's
    // and neither is written to be a selector, and `CSS.escape` is not in every
    // environment this renders in.
    const line = [...(drawn ?? [])].find((candidate) => candidate.dataset.msgid === id);
    const row = line?.closest<HTMLElement>("[data-index]");
    if (!line || !row) return undefined;
    const box = line.getBoundingClientRect();
    const top = row.getBoundingClientRect().top;
    return { top: box.top - top, bottom: box.bottom - top };
  }, []);

  /** The row drawn at a place in the list, or null where it is off the screen.
   * An index is this component's own number and safe to select on, which an id
   * is not. */
  const drawnRow = useCallback(
    (index: number) => scrollRef.current?.querySelector<HTMLElement>(`[data-index="${index}"]`) ?? null,
    [],
  );

  // The anchor works in messages, the virtualiser in rows, and this is the
  // whole of the translation. A row that holds none — a date, a seam — cannot
  // name the reader's place, so the search runs forward to one that can.
  const offsets = useMemo<Offsets>(
    () => ({
      offsetOfMessage: (id) => {
        const index = rowIndexOfMessage(rows, id);
        if (index === -1) return undefined;
        // For the side effect, and it is the whole reason the anchor works.
        // `getOffsetForIndex` reads a cache of the measurements rather than the
        // measurements, and rows measured in this commit's ref callbacks are
        // not in it yet; `getTotalSize` is the public call that recomputes
        // them. Without this the offset is the one the estimate gave, which is
        // the bug the anchor is here to fix (#477).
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
          // often not among them. The row's own name is what this answered
          // before #608, and the anchor's later commits ask again.
          if (drawn === null || start === undefined) return first.id;
          const top = drawn.getBoundingClientRect().top;
          let found = first.id;
          // The last line the offset has reached, which is the one it is drawn
          // inside. Rects for the lines of one row rather than of the pane:
          // the reader is inside this row and no other can hold their eyes.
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

  // `headPx` and not the head itself: it is the margin the offsets above were
  // measured against, and the anchor needs both to tell one from the other on
  // the commit they disagree.
  const { record: recordAnchor, release: releaseAnchor } = usePrependAnchor(
    scrollRef,
    headRef,
    visibleMessages,
    offsets,
    headPx,
    view,
  );

  // What the rows are known to measure — the number the sizer below is drawn
  // at. It changes on the commit a measurement lands in, which is the commit
  // the tail moves in with no message arriving.
  const measuredPx = virtualizer.getTotalSize();

  // On the messages rather than the row count: a message that merges into the
  // row already open moves the tail without adding a row, and a console's whole
  // content is the kind of row that merges.
  //
  // And on the measurements, because a row is measured as its element mounts —
  // after this has already scrolled to the end against the estimate the row was
  // drawn at. One taller than the estimate leaves the pane short by the
  // difference, which an ordinary conversation hides: the next line along
  // scrolls the pane again and takes the shortfall with it. #594 is the
  // arrangement where no next line comes — a refusal lands in the same commit as
  // the line it refuses, so the pair moves the tail once, and the `+m` channel
  // that refused says nothing after.
  useLayoutEffect(() => {
    if (followingRef.current && rows.length > 0) {
      probe("follow", { view, rows: rows.length });
      virtualizer.scrollToIndex(rows.length - 1, { align: "end" });
    }
  }, [visibleMessages, rows.length, measuredPx, virtualizer, view]);

  // Through the virtualiser rather than by assigning `scrollTop`: an offset is
  // only a place at the width it was measured at, and a rebuilt pane is a
  // different width (#307).
  //
  // Re-asserted every render until the reader takes over, rather than done once.
  // A pane is rebuilt before it is laid out and before its archive has been read
  // back, so the first attempt often has no row to scroll to or no room to
  // scroll in; and even after it lands, the virtualiser goes on adjusting the
  // scroller as it measures rows for real, which walks the pane back to the top.
  // Landing is therefore not the end of it. Once the row is where it should be
  // this does nothing, so the loop settles as soon as the measurements do.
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

  /** The reader has taken the pane over, so stop putting it back. Anything that
   * moves a scroller by hand — a wheel, a drag of the bar, a key — rather than
   * `scroll` itself, which the restore also raises.
   *
   * The anchor stands down on the same signal and for the same reason (#532):
   * while a landed page is still measuring, a `scrollTop` that moved is the
   * virtualiser correcting itself rather than anybody reading. */
  const takeOver = useCallback(() => {
    restoreTo.current = null;
    releaseAnchor();
  }, [releaseAnchor]);

  /** Says which of the three things happened, because the caller below cannot
   * tell them apart from the outside and one of them is not an answer: a call
   * that skipped because a read was already running looks exactly like a read
   * that came back with nothing. */
  const loadOlder = useCallback(async (): Promise<"skipped" | "read" | "failed"> => {
    const key = targetKey(network, target);
    const store = useAppStore.getState();
    // A channel restored across a restart has no entry at all until something
    // is filed under it, and that is exactly the pane with an archive to read.
    const current = store.timelines[key] ?? EMPTY_TIMELINE;
    if (!current.hasMore) return "skipped";
    // A read for this very page is already out, from this pane or the one
    // beside it. Either way the answer is owed to this reader too, so the pane
    // is waiting on it and says so.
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
      // the next scroll and the server is not asked at all. A short one is the
      // archive running out, which is not the same as the history running out:
      // what is behind it is on the server, and #472 is that this used to be
      // where the pane gave up and said so.
      // The oldest of the window and the page together, read after the await
      // rather than from the snapshot taken before it. `older[0]` is the
      // conversation's oldest only while the page is behind the window, and a
      // pane opening on an empty timeline has no message to ask the archive
      // from — so it asks with `before` null, which is answered with the newest
      // page the archive holds. The server's own history lands while that read
      // is in flight, and asking from today's row asks again for the page that
      // just arrived (#496).
      const live = useAppStore.getState().timelines[key] ?? current;
      const oldest = olderOf(older[0], live.messages[0]);
      let more = older.length === PAGE_SIZE;
      let outcome: PageBackOutcome | null = null;
      if (!more) {
        // Armed before the ask goes out rather than after its answer comes
        // back, because the window a second identical request can open in is
        // the round trip itself — the same msgid asked again by every scroll
        // event of one wheel burst, which is what #487 was. The answer and the
        // page it describes cross on different channels, so the page can land
        // first, and a guard armed afterwards would be armed against a batch
        // that had already gone by.
        useAppStore.getState().setAskedBehind(key, oldest?.id ?? null);
        outcome = await pageBack(network, target, oldest);
        // A server that has not answered yet has not said the history ends
        // here either, so the pane keeps both the page it is owed and the one
        // that may be behind it.
        more = outcome !== "end";
        if (outcome === "more") {
          // The guard comes off in the store, and only for the batch naming
          // this ask (#540) — so finding it off is that batch having landed,
          // which is what cannot be read off the messages themselves: the page
          // this call is holding has not been filed yet, and the answer's own
          // rows look new until it is.
          const held = useAppStore.getState().timelines[key];
          const answered = (held?.askedBehind ?? null) !== (oldest?.id ?? null);
          const stillOldest = (held?.messages[0]?.id ?? oldest?.id) === oldest?.id;
          // The page came back, and there was nothing in it this reader did not
          // already hold. That is the server saying it has nothing behind this
          // message, whatever the page's size said about fullness, so the pane
          // stops paging and says where the history ends rather than refusing
          // every later scroll in silence.
          if (answered && stillOldest) more = false;
        } else {
          // Only a page still coming is worth refusing a scroll for. Nothing
          // went out for `deferred`: the conversation's own first page is
          // already on its way and is what answered, and that page says nothing
          // about what is behind the window — so a reader who scrolls again is
          // asking a question nobody has put yet. `waiting` is the round trip
          // already spent, and #500 is that the reader may ask again for a page
          // the server never sent.
          useAppStore.getState().setAskedBehind(key, null);
        }
      }
      setWaitingBehind(outcome === "waiting" ? (oldest?.id ?? null) : null);
      // Where the history ends when the answer carries nothing new is the
      // store's to say, off the batch that names this ask (#540) — and it is
      // said whichever way round the batch and this answer arrive, because
      // `prependHistory` writes `hasMore` with an `&&` and paging stopped stays
      // stopped.
      useAppStore.getState().prependHistory(key, older, more);
      return "read";
    } catch (e) {
      setLoadError(String(e));
      useAppStore.getState().setLoadingOlder(key, false);
      return "failed";
    }
  }, [network, target]);

  // A pane holding less than a screenful cannot be scrolled, so the handler
  // below never fires and the rest of the archive is out of reach. Priming it
  // with a single page is not enough: a run of joins and quits folds into one
  // digest row, so a channel whose history is mostly presence comes back short
  // however much is behind it, and 200 more messages can add no height at all
  // (#331). So this reads until there is something to scroll.
  //
  // Bounded at both ends. `hasMore` goes false at the start of the archive, and
  // `TIMELINE_CAP` is as much as the window is meant to hold — the same answer
  // `messagesAppended` gives at the other end. A page that adds nothing stops
  // it too, which is what a failed read looks like from here.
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
      // running out of things to ask for. Latching on it stopped the loop after
      // one page, which is the whole of what #331 was.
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
    // The anchor putting the pane back, telling the virtualiser so. It has
    // recorded the reader's place itself, and everything below would read this
    // as the reader having moved: the follow state, the row the pane is
    // remembered at, and whether to ask for another page.
    if (raisedByAnchor(event.nativeEvent)) return;
    // Every write to `scrollTop` raises one of these, whoever made it — the
    // reader's wheel, the anchor, and the virtualiser correcting for a row it
    // has just measured. A pane that moves with nothing in this trace moved
    // because its content did.
    probe("scroll", { view, top: el.scrollTop, sh: el.scrollHeight, ch: el.clientHeight });
    recordAnchor();
    // A pane waiting to be put back is at the top because nothing has moved it
    // yet, not because anybody read their way there. Recording that would
    // overwrite the row it is being put back to, which is how the position used
    // to be lost rather than merely missed (#307).
    if (restoreTo.current !== null) return;
    const following = el.scrollHeight - el.scrollTop - el.clientHeight < STUCK_PX;
    followingRef.current = following;
    setFollowing(following);
    if (following && seam !== null) setCaughtUp(true);
    // The row at the top of the screen, not the offset it happens to sit at: a
    // rebuilt pane comes back a different width, where the same offset is a
    // different message. A pane at the live edge has no row to name — it wants
    // whatever is newest, which is what `null` says.
    //
    // Off the measurement cache rather than off `getVirtualItems`, which
    // reports the window last rendered: the virtualiser and this handler both
    // answer the same scroll event, and the one that runs first sees the range
    // from before it. Offsets are measured from the top of the scroller, the
    // head included, so `scrollTop` is the right question to ask.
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
    // the tail back before scrolling to it — the control that exists to end
    // the detachment otherwise confirmed it instead.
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
      // the ask is filed the way the composer files it after sending a line:
      // the effect below runs it again once the tail has rows, and the window
      // is no longer detached by then.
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
  // A retargeted pane mounts before it has a height. Keep asking until the
  // reachable seam offset holds, then leave the scroller to the reader.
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
  // not have to find. Held rather than cleared while the pane has nothing to
  // scroll to, the way the jump above waits for its message to be present: a
  // conversation being read back from the archive can be asked before it has a
  // row.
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

  // Nothing is drawn optimistically. A chip changes when the backend emits the
  // reaction back, which it does for our own copy as well as everyone else's,
  // so a send that never reaches the server leaves the chips where they were.
  // That is the report the rejection is swallowed in favour of: a reaction is
  // not worth interrupting the reader for.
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
          {/* Sticky inside the scroller rather than absolute over it, and of no
              height so it takes no room in the flow. The band stops passing
              clicks through to the row it paints over (#584), and a wheel finds
              the scroller in its own ancestors — over a sibling it found
              nothing, and the strip the band covers stopped scrolling. */}
          {stickyAuthor !== null && (
            <div className="sticky top-0 z-10 h-0">
              <StickyAuthor message={stickyAuthor} />
            </div>
          )}
          {head !== null && (
            <div
              ref={headRef}
              data-testid="timeline-head"
              className="px-4 py-1 text-center text-[11px]"
              style={{ color: loadError ? "var(--danger)" : "var(--text-faint)" }}
            >
              {head}
            </div>
          )}
          <div
            data-testid="timeline-sizer"
            className="relative w-full"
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
              className="grid h-full place-items-center text-[12px]"
              style={{ color: "var(--text-muted)" }}
            >
              {catchUp ? "Nothing to catch up on" : "Nothing here yet"}
            </div>
          )}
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

/**
 * Whichever of two messages the conversation reached first, either of them
 * possibly being absent. A stamp that will not parse loses, which sends the
 * server the one that will.
 */
function olderOf(
  a: ChatMessage | undefined,
  b: ChatMessage | undefined,
): ChatMessage | undefined {
  if (!a) return b;
  if (!b) return a;
  return Date.parse(a.timestamp) <= Date.parse(b.timestamp) ? a : b;
}

/**
 * Asks the server for the page behind `oldest`, and answers whether another may
 * be behind that one — or that the server has not said yet.
 *
 * No message to ask from means an empty conversation, where the page a join asks
 * for is what fills it and there is nothing to reach back past. A msgid is sent
 * only where the server minted it — the same rule as a reaction's — because a
 * local id names nothing it can resolve, and the timestamp beside it is what
 * every server can answer.
 */
async function pageBack(
  network: string,
  target: string,
  oldest: ChatMessage | undefined,
): Promise<PageBackOutcome> {
  if (!oldest) return "end";
  // The ask is named by the message it is behind, which is what the guard is
  // armed with and so what the batch answering it has to come back carrying.
  // A local id names nothing a server can resolve but names this ask perfectly
  // well: it never leaves the client.
  return ipc.pageBack(
    network,
    target,
    oldest.timestamp,
    oldest.idIsLocal ? null : oldest.id,
    oldest.id,
  );
}

/**
 * What the head of the scrolled content says about the history above it. It is
 * a line of the timeline rather than a layer over one: "Beginning of history"
 * is permanent for every conversation whose archive and whose server have both
 * run out, and being scrolled to the top is exactly when a layer would cover
 * something.
 */
function historyHead(
  timeline: TimelineState,
  loadError: string | null,
  waiting: boolean,
  loading: boolean,
): string | null {
  if (loadError !== null) return loadError;
  if (loading) return "Loading older messages";
  // Said in the faint colour the rest of these are, because a page the server
  // is taking its time over is not a failure to report: it arrives and draws,
  // and this line goes when it does. Reporting it as one is what told the
  // reader to reconnect a network that was answering (#491).
  if (waiting) return "The server has not sent this page yet";
  return timeline.hasMore ? null : "Beginning of history";
}

export interface RowContext {
  ownNick: string | null;
  /** The reader's nick and the words beside it. Carried with the rest of the
   * row's context so the appearance preview, which builds one of these by
   * hand, decides loudness the way the client does. */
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

export function catchUpMessages(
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

export function isCatchUpMessage(
  message: ChatMessage,
  highlight: HighlightRule,
  present?: ReadonlySet<string>,
): boolean {
  return (
    isHighlight(message, highlight, present) ||
    message.replyTo !== null ||
    (message.reactions?.length ?? 0) > 0 ||
    (message.raisedBy?.length ?? 0) > 0 ||
    IMPORTANT_CATCH_UP_KINDS.has(message.kind)
  );
}

/** One row of a conversation, whichever of the five kinds it is. Exported so
 * the appearance preview draws its sample channel down this same path: a
 * preview that reimplemented the rows would be a drawing of the settings
 * rather than the settings. */
export function renderRow(row: TimelineRow, context: RowContext) {
  return <Row row={row} context={context} />;
}

/** A component rather than a branch in `renderRow`, so the kind of the theme
 * in force is read from the store: a classic theme writes the same rows one
 * line per event. */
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
