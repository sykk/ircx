import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import clsx from "clsx";
import { Badge } from "@/components/common/Badge";
import { callToShow, isLive, liveCallWith, stateWords, useCallClock } from "@/lib/calls";
import { ipc } from "@/lib/ipc";
import { sendFileTo } from "@/lib/transfers";
import { Icon } from "@/components/common/Icon";
import { useHangingMenu } from "@/components/common/hangingMenu";
import { OverflowIcon } from "@/components/header/icons";
import { useAppStore } from "@/store";
import { sameTarget, targetKey, type TargetKey } from "@/store/keys";
import { splitOnHighlight, useActiveTarget, type HighlightRule } from "@/store/selectors";
import type { SidebarFilter } from "@/store/types";
import {
  SERVER_TARGET,
  type Call,
  type Channel,
  type ChatMessage,
  type Network,
  type Query,
} from "@/types";
import { plainText } from "@/components/timeline/Markdown";
import { useMinuteClock } from "@/hooks/useMinuteClock";
import { longAgo, shortAgo } from "@/lib/ago";
import { nickColor } from "@/lib/nickColor";
import { connectionColor, connectionDetail, connectionLabel } from "./connection";

type Row =
  | {
      id: string;
      kind: "network";
      network: Network;
      collapsed: boolean;
      pinned: boolean;
      unread: number;
      draft: boolean;
      attention: number;
    }
  | {
      id: TargetKey;
      kind: "channel";
      channel: Channel;
      draft: boolean;
      pinned: boolean;
    }
  | { id: TargetKey; kind: "query"; query: Query; draft: boolean; pinned: boolean };

/** One network's panel: the server's own row and every conversation on it. */
interface Panel {
  header: Extract<Row, { kind: "network" }>;
  channels: Extract<Row, { kind: "channel" }>[];
  queries: Extract<Row, { kind: "query" }>[];
}

/** Modes that make a channel non-public: key, invite only, secret, private. */
function isRestricted(channel: Channel): boolean {
  const flags = channel.modes.split(" ")[0] ?? "";
  return /[kisp]/.test(flags);
}

function byName(a: string, b: string): number {
  return a.localeCompare(b, undefined, { sensitivity: "base" });
}

export function SidebarNetworks() {
  const networks = useAppStore((s) => s.networks);
  const dcc = useAppStore((s) => s.features.dcc);
  const networkOrder = useAppStore((s) => s.networkOrder);
  const channels = useAppStore((s) => s.channels);
  const queries = useAppStore((s) => s.queries);
  const drafts = useAppStore((s) => s.drafts);
  const collapsedNetworks = useAppStore((s) => s.collapsedNetworks);
  const compact = useAppStore((s) => s.sidebarCompact);
  // A compact sidebar is one line a row by definition, so it has no room for
  // the second.
  const previews = useAppStore((s) => s.sidebarPreviews) && !compact;
  const lastLines = useAppStore((s) => s.lastLines);
  const highlightWords = useAppStore((s) => s.highlightWords);
  const hushedNicks = useAppStore((s) => s.hushedNicks);
  const now = useMinuteClock();
  const filter = useAppStore((s) => s.sidebarFilter);
  const pinnedNetworks = useAppStore((s) => s.pinnedNetworks);
  const pinnedTargets = useAppStore((s) => s.pinnedTargets);
  const active = useActiveTarget();
  const showTarget = useAppStore((s) => s.showTarget);
  const openConsole = useAppStore((s) => s.openConsole);
  const toggleNetworkCollapsed = useAppStore((s) => s.toggleNetworkCollapsed);
  const openSetup = useAppStore((s) => s.openSetup);
  const browseChannels = useAppStore((s) => s.browseChannels);
  const togglePinnedNetwork = useAppStore((s) => s.togglePinnedNetwork);
  const togglePinnedTarget = useAppStore((s) => s.togglePinnedTarget);
  const setSidebarFilter = useAppStore((s) => s.setSidebarFilter);

  // The store's list selectors build a fresh array per call, which React's
  // useSyncExternalStore treats as a changed snapshot.
  const panels = useMemo<Panel[]>(() => {
    const out: Panel[] = [];
    const pinned = new Set(pinnedTargets);
    for (const id of networkOrder) {
      const network = networks[id];
      if (!network) continue;

      const own = Object.values(channels)
        .filter(
          (c) =>
            c.network === id &&
            matchesSidebarFilter(filter, c.unread, c.highlights, drafts[targetKey(id, c.name)]),
        )
        .sort((a, b) => {
          const aPinned = pinned.has(targetKey(id, a.name));
          const bPinned = pinned.has(targetKey(id, b.name));
          return Number(bPinned) - Number(aPinned) || byName(a.name, b.name);
        });
      const talks = Object.values(queries)
        .filter(
          (q) =>
            q.network === id &&
            matchesSidebarFilter(filter, q.unread, q.unread, drafts[targetKey(id, q.nick)]),
        )
        .sort((a, b) => {
          const aPinned = pinned.has(targetKey(id, a.nick));
          const bPinned = pinned.has(targetKey(id, b.nick));
          return Number(bPinned) - Number(aPinned) || byName(a.nick, b.nick);
        });

      out.push({
        header: {
          id: `network:${id}`,
          kind: "network",
          network,
          collapsed: collapsedNetworks[id] ?? false,
          pinned: pinnedNetworks.includes(id),
          // A collapsed panel hides its queries with its channels, so the count
          // on the row has to answer for both.
          unread:
            own.reduce((n, c) => n + c.unread, 0) + talks.reduce((n, q) => n + q.unread, 0),
          draft: [...own, ...talks].some((target) =>
            Boolean(drafts[targetKey(id, "name" in target ? target.name : target.nick)]),
          ),
          attention:
            own.reduce((n, c) => n + c.highlights, 0) +
            talks.reduce((n, q) => n + q.unread, 0),
        },
        channels: own.map((channel) => ({
          id: targetKey(id, channel.name),
          kind: "channel" as const,
          channel,
          draft: Boolean(drafts[targetKey(id, channel.name)]),
          pinned: pinned.has(targetKey(id, channel.name)),
        })),
        queries: talks.map((query) => ({
          id: targetKey(id, query.nick),
          kind: "query" as const,
          query,
          draft: Boolean(drafts[targetKey(id, query.nick)]),
          pinned: pinned.has(targetKey(id, query.nick)),
        })),
      });
    }
    return out;
  }, [
    networks,
    networkOrder,
    channels,
    queries,
    drafts,
    collapsedNetworks,
    pinnedNetworks,
    pinnedTargets,
    filter,
  ]);

  const startupFailed = useAppStore((s) => s.startupFailure !== null);

  /** The panels flattened into what the arrow keys walk. */
  const rows = useMemo<Row[]>(
    () =>
      filter === null
        ? panels.flatMap((panel) =>
            panel.header.collapsed
              ? [panel.header]
              : [panel.header, ...panel.channels, ...panel.queries],
          )
        : panels.flatMap((panel) => [...panel.channels, ...panel.queries]),
    [filter, panels],
  );

  const [focusedId, setFocusedId] = useState<string | null>(null);
  /** The one network row showing its menu; only one is ever open. */
  const [menuFor, setMenuFor] = useState<string | null>(null);
  const buttons = useRef(new Map<string, HTMLButtonElement>());

  const tabbableId = rows.some((r) => r.id === focusedId) ? focusedId : rows[0]?.id;

  function focusRow(index: number) {
    const row = rows[Math.max(0, Math.min(rows.length - 1, index))];
    if (!row) return;
    setFocusedId(row.id);
    buttons.current.get(row.id)?.focus();
  }

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    const index = rows.findIndex((r) => r.id === tabbableId);
    const row = rows[index];
    if (!row) return;

    switch (event.key) {
      case "ArrowDown":
        focusRow(index + 1);
        break;
      case "ArrowUp":
        focusRow(index - 1);
        break;
      case "Home":
        focusRow(0);
        break;
      case "End":
        focusRow(rows.length - 1);
        break;
      case "ArrowRight":
        if (row.kind === "network" && row.collapsed) toggleNetworkCollapsed(row.network.id);
        else focusRow(index + 1);
        break;
      case "ArrowLeft":
        if (row.kind !== "network") {
          for (let i = index - 1; i >= 0; i--) {
            if (rows[i]?.kind === "network") {
              focusRow(i);
              break;
            }
          }
        } else if (row.kind === "network" && !row.collapsed) {
          toggleNetworkCollapsed(row.network.id);
        }
        break;
      default:
        return;
    }
    event.preventDefault();
  }

  // A network row opens that network's console, which is the first place a
  // person clicks when they want to know what the server said (#80).
  function activate(row: Row) {
    if (row.kind === "network") {
      openConsole(row.network.id);
      return;
    }
    const target = row.kind === "channel" ? row.channel.name : row.query.nick;
    const network = row.kind === "channel" ? row.channel.network : row.query.network;
    showTarget({ network, target });
  }

  /** Parts the channel if we are in it, drops it from the sidebar, and takes it
   * out of the set a restart reopens — all of which `close_target` does. */
  async function closeConversation(at: { network: string; target: string }) {
    setMenuFor(null);
    try {
      await ipc.closeTarget(at.network, at.target);
    } catch (reason) {
      console.warn("ircx could not close", at.target, reason);
    }
  }

  /** Picks a file and offers it to the person this query is with. */
  async function offerFile(network: string, nick: string) {
    setMenuFor(null);
    try {
      await sendFileTo(network, nick);
    } catch (reason) {
      console.warn("ircx could not offer a file to", nick, reason);
    }
  }

  /** Drops the network from the sidebar and disconnects it when it is running. */
  async function removeNetwork(network: Network) {
    try {
      await ipc.removeNetwork(network.id);
    } catch (reason) {
      console.warn("ircx could not remove", network.name, reason);
    }
  }

  /** Stops a network, or starts one that is stopped. */
  async function toggleConnection(network: Network) {
    setMenuFor(null);
    const running = network.status.state !== "disconnected";
    try {
      await (running ? ipc.disconnectNetwork(network.id) : ipc.connectNetwork(network.id));
    } catch (reason) {
      console.warn("ircx could not change", network.name, reason);
    }
  }

  async function reconnect(network: Network) {
    setMenuFor(null);
    try {
      await ipc.disconnectNetwork(network.id);
      await ipc.connectNetwork(network.id);
    } catch (reason) {
      console.warn("ircx could not reconnect", network.name, reason);
    }
  }

  function isSelected(row: Row): boolean {
    if (!active) return false;
    if (row.kind === "network") {
      return active.network === row.network.id && active.target === SERVER_TARGET;
    }
    const target = row.kind === "channel" ? row.channel.name : row.query.nick;
    const network = row.kind === "channel" ? row.channel.network : row.query.network;
    return active.network === network && sameTarget(active.target, target);
  }

  function renderRow(row: Row, networkLabel?: string) {
    const selected = isSelected(row);
    const tabbable = row.id === tabbableId;
    const registerButton = (el: HTMLButtonElement | null) => {
      if (el) buttons.current.set(row.id, el);
      else buttons.current.delete(row.id);
    };

    if (row.kind === "network") {
      return (
        <div
          key={row.id}
          className={clsx(
            "group sticky top-0 z-10 flex items-center bg-[var(--surface-sidebar)]",
            !selected && "hover:bg-[var(--surface-hover)]",
          )}
        >
          <NetworkRow
            row={row}
            selected={selected}
            tabbable={tabbable}
            onActivate={() => activate(row)}
            onCollapse={() => toggleNetworkCollapsed(row.network.id)}
            registerButton={registerButton}
            compact={compact}
            header={previews}
          />
          <NetworkMenu
            network={row.network}
            collapsed={row.collapsed}
            pinned={row.pinned}
            resting={selected}
            tabbable={tabbable}
            open={menuFor === row.network.id}
            onOpenChange={(open) => setMenuFor(open ? row.network.id : null)}
            onCollapse={() => toggleNetworkCollapsed(row.network.id)}
            onTogglePinned={() => togglePinnedNetwork(row.network.id)}
            onConnection={() => void toggleConnection(row.network)}
            onReconnect={() => void reconnect(row.network)}
            onRawLog={() => openConsole(row.network.id, true)}
            onBrowseChannels={() => browseChannels(row.network.id)}
            onSettings={() => openSetup(row.network.id)}
          />
          <CloseButton
            label={`Remove ${row.network.name}`}
            tabbable={tabbable}
            visible={selected}
            onClose={() => void removeNetwork(row.network)}
          />
        </div>
      );
    }

    const conversation =
      row.kind === "channel"
        ? { network: row.channel.network, target: row.channel.name }
        : { network: row.query.network, target: row.query.nick };

    return (
      <div
        key={row.id}
        className={clsx(
          "group relative flex items-center",
          selected
            ? "bg-[var(--surface-active)] before:absolute before:inset-y-0 before:left-0 before:w-0.5 before:bg-[var(--accent)]"
            : "hover:bg-[var(--surface-hover)]",
        )}
        onContextMenu={(event) => {
          // Right-click opens the same menu the button does, so the two are one
          // affordance rather than two behaviours to keep in step.
          event.preventDefault();
          setMenuFor(row.id);
        }}
      >
        <SidebarRow
          row={row}
          selected={selected}
          tabbable={tabbable}
          onActivate={() => activate(row)}
          registerButton={registerButton}
          compact={compact}
          level={networkLabel ? 1 : 2}
          networkLabel={networkLabel}
          preview={
            previews
              ? {
                  line: lastLines[row.id],
                  now,
                  rule: {
                    nick: networks[conversation.network]?.currentNick ?? null,
                    words: highlightWords,
                    hushed: hushedNicks,
                  },
                }
              : undefined
          }
        />
        <CloseButton
          label={
            row.kind === "channel"
              ? `Leave and close ${row.channel.name}`
              : `Close ${row.query.nick}`
          }
          tabbable={tabbable}
          visible={selected}
          onClose={() => void closeConversation(conversation)}
        />
        <ConversationMenu
          label={row.kind === "channel" ? row.channel.name : row.query.nick}
          leaves={row.kind === "channel"}
          pinned={row.pinned}
          open={menuFor === row.id}
          onOpenChange={(open) => setMenuFor(open ? row.id : null)}
          onTogglePinned={() => togglePinnedTarget(row.id)}
          onClose={() => void closeConversation(conversation)}
          onSendFile={
            row.kind === "query" && dcc
              ? () => void offerFile(row.query.network, row.query.nick)
              : undefined
          }
        />
      </div>

    );
  }

  return (
    <nav
      aria-label="Networks"
      data-ui="sidebar"
      className="flex h-full min-w-0 flex-col border-r border-[var(--border-subtle)] bg-[var(--surface-sidebar)]"
    >
      <div className={clsx("flex items-center pr-1.5", compact ? "pt-2" : "pt-3")}>
        <SectionLabel>Networks</SectionLabel>
        <span className="flex-1" />
        <button
          type="button"
          aria-label="Add a network"
          title="Add a network"
          onClick={() => openSetup(null)}
          className="rounded-[var(--radius-sm)] p-1 text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
        >
          <Icon name="plus" size={12} />
        </button>
      </div>

      {filter !== null && (
        <div className="flex items-center gap-1 px-3 pb-1 text-[11px] text-[var(--text-muted)]">
          <span>
            {SIDEBAR_FILTER_LABELS[filter]} — {rows.length}{" "}
            {rows.length === 1 ? "conversation" : "conversations"}
          </span>
          <button
            type="button"
            aria-label="Clear sidebar filter"
            title="Show all conversations"
            onClick={() => setSidebarFilter(null)}
            className="rounded-[var(--radius-sm)] p-0.5 hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
          >
            <Icon name="close" size={10} />
          </button>
        </div>
      )}

      {Object.keys(networks).length === 0 ? (
        // Silent rather than empty-handed while the window is saying it could
        // not read its own data.
        startupFailed ? null : (
          <p className="px-3 py-2 text-[12px] text-[var(--text-muted)]">
            No networks configured.
          </p>
        )
      ) : filter !== null && rows.length === 0 ? (
        <p className="px-3 py-2 text-[12px] text-[var(--text-muted)]">
          No matching conversations.
        </p>
      ) : (
        <div
          className="min-h-0 flex-1 overflow-y-auto pb-2"
          onKeyDown={onKeyDown}
          onFocus={(event) => {
            const id = (event.target as HTMLElement).dataset["rowId"];
            if (id) setFocusedId(id);
          }}
        >
          <div role="tree" aria-label="Networks and conversations">
            {filter === null
              ? panels.map((panel) => (
                  <div
                    key={panel.header.id}
                    role="none"
                    className={compact ? "mb-0" : "mb-1"}
                  >
                    {renderRow(panel.header)}
                    {!panel.header.collapsed && (
                      <div role="group" aria-label={panel.header.network.name}>
                        {panel.channels.map((row) => renderRow(row))}
                        {panel.channels.length > 0 && panel.queries.length > 0 && (
                          <div
                            className={clsx(
                              "mx-3 border-t border-[var(--border-subtle)]",
                              compact ? "my-0.5" : "my-1",
                            )}
                          />
                        )}
                        {panel.queries.map((row) => renderRow(row))}
                      </div>
                    )}
                  </div>
                ))
              : rows.map((row) => {
                  if (row.kind === "network") return renderRow(row);
                  const network =
                    row.kind === "channel" ? row.channel.network : row.query.network;
                  return renderRow(row, networks[network]?.name ?? network);
                })}
          </div>
        </div>
      )}
    </nav>
  );
}

const SIDEBAR_FILTER_LABELS: Record<Exclude<SidebarFilter, null>, string> = {
  unread: "Unread",
  mentions: "Mentions",
  drafts: "Drafts",
};

function matchesSidebarFilter(
  filter: SidebarFilter,
  unread: number,
  mentions: number,
  draft: boolean | undefined,
): boolean {
  if (filter === "unread") return unread > 0;
  if (filter === "mentions") return mentions > 0;
  if (filter === "drafts") return draft === true;
  return true;
}

function SectionLabel({ children }: { children: string }) {
  return (
    <h2 className="px-3 pb-1 text-[10px] font-semibold tracking-[0.09em] text-[var(--text-muted)] uppercase">
      {children}
    </h2>
  );
}

interface RowProps {
  selected: boolean;
  tabbable: boolean;
  onActivate: () => void;
  registerButton: (el: HTMLButtonElement | null) => void;
  compact: boolean;
}

function NetworkRow({
  row,
  selected,
  tabbable,
  onActivate,
  onCollapse,
  registerButton,
  compact,
  header,
}: RowProps & {
  row: Extract<Row, { kind: "network" }>;
  onCollapse: () => void;
  /** Set small, as a heading over two-line rows rather than one row among them. */
  header: boolean;
}) {
  const detail = connectionDetail(row.network.status);
  const currentNick =
    row.network.currentNick !== null && row.network.currentNick !== row.network.configuredNick
      ? row.network.currentNick
      : null;
  return (
    <button
      data-row-id={row.id}
      role="treeitem"
      type="button"
      tabIndex={tabbable ? 0 : -1}
      ref={registerButton}
      onClick={onActivate}
      aria-expanded={!row.collapsed}
      aria-level={1}
      aria-selected={selected}
      aria-label={`${row.network.name}, ${connectionLabel(row.network.status)}${detail ? `, ${detail}` : ""}${currentNick ? `, current nick ${currentNick}` : ""}${row.pinned ? ", pinned" : ""}`}
      title={`Server messages from ${row.network.name}`}
      className={clsx(
        "flex min-w-0 flex-1 items-center gap-2 px-3",
        header
          ? "text-[11px] font-semibold text-[var(--text-muted)]"
          : "text-[12px] font-medium text-[var(--text-primary)]",
        compact ? "h-6" : "h-8",
      )}
    >
      <span
        aria-hidden="true"
        title={`${row.collapsed ? "Show" : "Hide"} ${row.network.name} conversations`}
        onClick={(event) => {
          event.stopPropagation();
          onCollapse();
        }}
        className="hidden w-2 shrink-0 cursor-pointer justify-center text-[9px] text-[var(--text-faint)] group-hover:flex"
      >
        {row.collapsed ? "▸" : "▾"}
      </span>
      <StatusDot network={row.network} />
      <span className="truncate">{row.network.name}</span>
      {detail && (
        <span
          className={clsx(
            "min-w-0 truncate text-[10px] font-normal",
            row.network.status.state === "failed"
              ? "text-[var(--danger)]"
              : "text-[var(--text-muted)]",
          )}
        >
          {detail}
        </span>
      )}
      <span className="flex-1" />
      {currentNick && (
        <span
          className="shrink-0 font-mono text-[10px] font-normal text-[var(--warning)]"
          title={`Current nick: ${currentNick}`}
        >
          {currentNick}
        </span>
      )}
      {row.pinned && <PinnedMark />}
      {row.collapsed && row.draft && <DraftMark />}
      {row.collapsed && row.attention > 0 && <Badge count={row.attention} highlight />}
      {row.collapsed && row.attention === 0 && row.unread > 0 && (
        <UnreadMark count={row.unread} />
      )}
    </button>
  );
}

function SidebarRow({
  row,
  selected,
  tabbable,
  onActivate,
  registerButton,
  compact,
  level,
  networkLabel,
  preview,
}: RowProps & {
  row: Exclude<Row, { kind: "network" }>;
  level: 1 | 2;
  networkLabel: string | undefined;
  /** Undefined when previews are off; `line` undefined when nothing has been
   * said there that this client kept. */
  preview: Preview | undefined;
}) {
  const line = preview?.line;
  // A call with this person takes the second line while it is live, or when
  // it was missed after the last thing said, which is what the row would
  // otherwise be showing.
  const call = useAppStore((s) =>
    row.kind === "query" && preview !== undefined && s.features.calls
      ? callToShow(s.calls, row.query.network, row.query.nick)
      : undefined,
  );
  const showCall =
    call !== undefined &&
    (isLive(call) || line === undefined || Date.parse(call.started) > Date.parse(line.timestamp));
  const twoLines = line !== undefined || showCall;
  const shared = {
    "data-row-id": row.id,
    role: "treeitem",
    type: "button" as const,
    tabIndex: tabbable ? 0 : -1,
    ref: registerButton,
    onClick: onActivate,
  };

  if (row.kind === "query") {
    return (
      <button
        {...shared}
        aria-level={level}
        aria-selected={selected}
        aria-label={`${row.query.nick}${networkLabel ? `, network ${networkLabel}` : ""}${row.query.online ? "" : ", offline"}${row.draft ? ", draft" : ""}${row.pinned ? ", pinned" : ""}${showCall ? `, ${callSpoken(call)}` : line && preview ? `, ${spoken(line, preview.now, true)}` : ""}`}
        className={rowClass(selected, compact, twoLines)}
      >
        <span className="flex w-full min-w-0 items-center gap-2">
          {/* Where a channel draws its sigil, a query draws whether the other
              person is there — the network's own dot belonged here only while
              queries were listed away from the network they are on. */}
          <Dot
            color={row.query.online ? "var(--state-connected)" : "var(--state-disconnected)"}
          />
          {/* Quieter rather than badged. `online` is false only because a quit
              was seen and nothing has been heard since. */}
          <span
            className="truncate"
            style={row.query.online ? undefined : { color: "var(--text-muted)" }}
          >
            {row.query.nick}
        </span>
        <span className="flex-1" />
        {networkLabel && <NetworkTag name={networkLabel} />}
        {showCall && preview ? (
          <CallWhen call={call} now={preview.now} />
        ) : (
          line && preview && <When line={line} now={preview.now} />
        )}
        {row.draft && <DraftMark />}
        {row.pinned && <PinnedMark />}
        {row.query.muted && <MutedMark />}
        {!showCall && <CallMark network={row.query.network} nick={row.query.nick} />}
        {row.query.unread > 0 && <Badge count={row.query.unread} />}
        </span>
        {showCall ? (
          <CallLine call={call} />
        ) : (
          line && preview && <PreviewLine line={line} rule={preview.rule} sender={false} />
        )}
      </button>
    );
  }

  const name = row.channel.name;
  const restricted = isRestricted(row.channel);

  return (
    <button
      {...shared}
      aria-level={level}
      aria-selected={selected}
      aria-label={`${name}${networkLabel ? `, network ${networkLabel}` : ""}${restricted ? ", restricted" : ""}${row.draft ? ", draft" : ""}${row.pinned ? ", pinned" : ""}${line && preview ? `, ${spoken(line, preview.now, false)}` : ""}`}
      className={rowClass(selected, compact, twoLines)}
    >
      <span className="flex w-full min-w-0 items-center gap-2">
        <span className="flex w-2 shrink-0 justify-center text-[var(--text-faint)]">
          {channelSigil(name)}
      </span>
      <span className="truncate">{stripSigil(name)}</span>
      <span className="flex-1" />
      {networkLabel && <NetworkTag name={networkLabel} />}
      {line && preview && <When line={line} now={preview.now} />}
      {row.draft && <DraftMark />}
      {row.pinned && <PinnedMark />}
      {restricted && (
        <span className="text-[var(--text-faint)]">
          <Icon name="lock" size={12} />
        </span>
      )}
      {row.channel.muted && <MutedMark />}
      {row.channel.highlights > 0 && <Badge count={row.channel.highlights} highlight />}
      {row.channel.highlights === 0 && row.channel.unread > 0 && (
        <UnreadMark count={row.channel.unread} />
      )}
      </span>
      {line && preview && <PreviewLine line={line} rule={preview.rule} sender />}
    </button>
  );
}

interface Preview {
  line: ChatMessage | undefined;
  now: number;
  /** Whose name, and which words, are the reader's own on this network. */
  rule: HighlightRule;
}

/** The row read aloud: who said what, and when, so a screen reader hears what
 * the second line shows. */
function spoken(line: ChatMessage, now: number, query: boolean): string {
  const when = longAgo(line.timestamp, now);
  if (line.redactedBy) return `last message removed, ${when}`;
  const who = line.sender.isSelf ? "you" : line.sender.nick;
  const said = plainText(line.text);
  return query && !line.sender.isSelf ? `${said}, ${when}` : `${who}: ${said}, ${when}`;
}

/** A call in the row's words, for a screen reader. */
function callSpoken(call: Call): string {
  return isLive(call) ? stateWords(call.state, call.peer).toLowerCase() : "missed call";
}

/** "now" for a call that is live; when it rang, for one that was missed. */
function CallWhen({ call, now }: { call: Call; now: number }) {
  return (
    <span
      aria-hidden
      className="shrink-0 text-[10px] text-[var(--text-faint)] tabular-nums"
      title={new Date(call.started).toLocaleString()}
    >
      {isLive(call) ? "now" : shortAgo(call.started, now)}
    </span>
  );
}

/** The second line given over to a call: how long it has run, that it is
 * ringing, or that it was missed. */
function CallLine({ call }: { call: Call }) {
  const elapsed = useCallClock(call);
  const live = isLive(call);
  const connected = call.state === "active" || call.state === "onHold";
  const words = !live
    ? "Missed call"
    : connected && elapsed !== null
      ? `${stateWords(call.state, call.peer)} · ${elapsed}`
      : stateWords(call.state, call.peer);
  const color = !live
    ? "var(--danger)"
    : call.state === "incoming" || call.state === "onHold"
      ? "var(--warning)"
      : "var(--accent)";
  return (
    <span
      aria-hidden
      data-ui="sidebar-call"
      className="flex w-full min-w-0 items-center gap-1 pl-4 text-[11px]"
      style={{ color }}
    >
      <Icon name="phone" size={12} />
      <span className="truncate tabular-nums">{words}</span>
    </span>
  );
}

/** When the line was said, beside the name it was said under. */
function When({ line, now }: { line: ChatMessage; now: number }) {
  return (
    <span
      aria-hidden
      className="shrink-0 text-[10px] text-[var(--text-faint)] tabular-nums"
      title={new Date(line.timestamp).toLocaleString()}
    >
      {shortAgo(line.timestamp, now)}
    </span>
  );
}

/** The second line: who spoke, in their colour, and what they said, with the
 * reader's own name marked where it was said. `sender` is off for a query,
 * where everything is from the one person the row already names, except what
 * the reader said there themselves. */
function PreviewLine({
  line,
  rule,
  sender,
}: {
  line: ChatMessage;
  rule: HighlightRule;
  sender: boolean;
}) {
  const redacted = Boolean(line.redactedBy);
  const who = line.sender.isSelf ? "you" : line.sender.nick;
  const named = sender || line.sender.isSelf;
  const text = redacted ? "" : plainText(line.text);
  return (
    <span
      aria-hidden
      data-ui="sidebar-preview"
      className="block w-full min-w-0 truncate pl-4 text-[11px] text-[var(--text-muted)]"
    >
      {named && (
        <span style={line.sender.isSelf ? undefined : { color: nickColor(line.sender.nick) }}>
          {line.kind === "action" ? `* ${who} ` : `${who}: `}
        </span>
      )}
      {!named && line.kind === "action" && `* ${who} `}
      {redacted ? (
        <em className="text-[var(--text-faint)]">message removed</em>
      ) : line.sender.isSelf ? (
        text
      ) : (
        splitOnHighlight(text, rule).map((run, index) =>
          run.mine ? (
            <mark
              key={index}
              className="rounded-[var(--radius-sm)] px-0.5"
              style={{ background: "var(--accent-muted)", color: "var(--text-primary)" }}
            >
              {run.text}
            </mark>
          ) : (
            <span key={index}>{run.text}</span>
          ),
        )
      )}
    </span>
  );
}

function NetworkTag({ name }: { name: string }) {
  return (
    <span
      className="max-w-20 shrink-0 truncate rounded-[var(--radius-sm)] border border-[var(--border-default)] px-1 font-mono text-[9px] leading-[14px] text-[var(--text-faint)]"
      title={name}
    >
      {name}
    </span>
  );
}

function DraftMark() {
  return (
    <span className="text-[var(--text-faint)]" title="Unsent draft" aria-label="Draft" role="img">
      <Icon name="draft" size={12} />
    </span>
  );
}

function PinnedMark() {
  return (
    <span className="text-[var(--text-faint)]" title="Pinned" aria-label="Pinned" role="img">
      <Icon name="pin" size={12} />
    </span>
  );
}

/** Why a conversation is quiet, where somebody would go looking for it. */
/** A call with this person, ringing or running. */
function CallMark({ network, nick }: { network: string; nick: string }) {
  const call = useAppStore((s) => liveCallWith(s.calls, network, nick));
  if (call === undefined) return null;
  const ringing = call.state === "incoming";
  return (
    <span
      className={ringing ? "text-[var(--warning)]" : "text-[var(--accent)]"}
      title={ringing ? `${nick} is calling` : "In a call"}
      aria-label={ringing ? `${nick} is calling` : "In a call"}
      role="img"
    >
      <Icon name="phone" size={12} />
    </span>
  );
}

function MutedMark() {
  return (
    <span className="text-[var(--text-faint)]" title="Muted" aria-label="Muted" role="img">
      <Icon name="bellOff" size={12} />
    </span>
  );
}

/** Collapse, the protocol log, and the network's saved settings, all named in
 * words — #80 is a report that none of the three could be found. */
function NetworkMenu({
  network,
  collapsed,
  pinned,
  resting,
  tabbable,
  open,
  onOpenChange,
  onCollapse,
  onTogglePinned,
  onConnection,
  onReconnect,
  onRawLog,
  onBrowseChannels,
  onSettings,
}: {
  network: Network;
  collapsed: boolean;
  pinned: boolean;
  /** Drawn without a hover, because this network's console is the one on show. */
  resting: boolean;
  tabbable: boolean;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onCollapse: () => void;
  onTogglePinned: () => void;
  onConnection: () => void;
  onReconnect: () => void;
  onRawLog: () => void;
  onBrowseChannels: () => void;
  onSettings: () => void;
}) {
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  /** Stable, because the placing effect takes it as a dependency. */
  const anchorToButton = useCallback(() => button.current, []);
  const menu = useHangingMenu(open, anchorToButton);

  useEffect(() => {
    if (!open) return;
    const closeOutside = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) onOpenChange(false);
    };
    window.addEventListener("pointerdown", closeOutside, true);
    return () => window.removeEventListener("pointerdown", closeOutside, true);
  }, [open, onOpenChange]);

  const choose = (run: () => void) => () => {
    onOpenChange(false);
    run();
  };

  return (
    <div
      ref={root}
      className="relative"
      onKeyDown={(event) => {
        if (!open) return;
        if (event.key === "Escape") {
          onOpenChange(false);
          button.current?.focus();
        } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
          // The tree owns the arrow keys everywhere else in the sidebar; while
          // the menu is open they belong to it.
          const items = [
            ...event.currentTarget.querySelectorAll<HTMLElement>('[role="menuitem"]'),
          ];
          const down = event.key === "ArrowDown";
          const at = items.indexOf(document.activeElement as HTMLElement);
          // From the button itself, down starts at the first item, up at the last.
          const next = at === -1 ? (down ? 0 : -1) : at + (down ? 1 : -1);
          items[((next % items.length) + items.length) % items.length]?.focus();
        } else {
          return;
        }
        event.preventDefault();
        event.stopPropagation();
      }}
    >
      <button
        ref={button}
        type="button"
        aria-label={`${network.name} actions`}
        title={`${network.name} actions`}
        aria-haspopup="menu"
        aria-expanded={open}
        tabIndex={tabbable ? 0 : -1}
        onClick={() => onOpenChange(!open)}
        className={clsx(
          "mr-1.5 rounded-[var(--radius-sm)] p-1",
          open ? "text-[var(--accent)]" : "text-[var(--text-muted)] hover:text-[var(--text-primary)]",
          open || resting ? "block" : "hidden group-hover:block group-focus-within:block",
        )}
      >
        <OverflowIcon size={12} />
      </button>

      {open && (
        <div
          ref={menu}
          role="menu"
          aria-label={`${network.name} actions`}
          className="fixed z-[100] w-44 rounded-[var(--radius-md)] border border-[var(--border-default)] bg-[var(--surface-overlay)] p-1 shadow-[var(--shadow-overlay)]"
        >
          <MenuItem onClick={choose(onCollapse)}>
            {collapsed ? "Show conversations" : "Hide conversations"}
          </MenuItem>
          <MenuItem onClick={choose(onTogglePinned)}>
            {pinned ? "Unpin network" : "Pin network"}
          </MenuItem>
          <MenuItem onClick={choose(onConnection)}>
            {network.status.state === "disconnected" ? "Connect" : "Disconnect"}
          </MenuItem>
          {(network.status.state === "failed" || network.status.state === "reconnecting") && (
            <MenuItem onClick={choose(onReconnect)}>Reconnect now</MenuItem>
          )}
          <MenuItem onClick={choose(onBrowseChannels)}>Browse channels</MenuItem>
          <MenuItem onClick={choose(onRawLog)}>Raw protocol log</MenuItem>
          <MenuItem onClick={choose(onSettings)}>{network.name} settings</MenuItem>
        </div>
      )}
    </div>
  );
}

/** Closes a conversation or removes a network. */
function CloseButton({
  label,
  tabbable,
  visible,
  onClose,
}: {
  label: string;
  tabbable: boolean;
  visible: boolean;
  onClose: () => void;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      tabIndex={tabbable ? 0 : -1}
      onClick={(event) => {
        event.stopPropagation();
        onClose();
      }}
      className={clsx(
        "mr-1.5 rounded-[var(--radius-sm)] p-1 text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]",
        visible ? "block" : "hidden group-hover:block group-focus-within:block",
      )}
    >
      <Icon name="close" size={12} />
    </button>
  );
}

/** Hoisted so its identity is stable: an arrow written at the call site is a
 * new function every render, and the placing effect takes it as a dependency. */
const anchorToRow = (menu: HTMLElement) => menu.parentElement;

/** What can be done to one conversation beyond the ×. */
function ConversationMenu({
  label,
  leaves,
  pinned,
  open,
  onOpenChange,
  onTogglePinned,
  onClose,
  onSendFile,
}: {
  label: string;
  /** A channel is parted when it closes, which everyone in it sees. */
  leaves: boolean;
  pinned: boolean;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onTogglePinned: () => void;
  onClose: () => void;
  /** Absent for a channel: a file is offered to one person, and a channel row
   * names a room rather than somebody to offer it to. */
  onSendFile?: (() => void) | undefined;
}) {
  /* The row this was right-clicked on, which is the menu's own parent and the
   * full width of the sidebar. */
  const menu = useHangingMenu(open, anchorToRow);

  /* A right-click leaves focus where it was, so the menu's own key handler
   * never sees Escape and the only way out was to pick something. */
  useEffect(() => {
    if (!open) return;
    const closeOutside = (event: PointerEvent) => {
      if (!menu.current?.contains(event.target as Node)) onOpenChange(false);
    };
    const closeOnEscape = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape") return;
      onOpenChange(false);
      event.preventDefault();
      event.stopPropagation();
    };
    window.addEventListener("pointerdown", closeOutside, true);
    window.addEventListener("keydown", closeOnEscape, true);
    return () => {
      window.removeEventListener("pointerdown", closeOutside, true);
      window.removeEventListener("keydown", closeOnEscape, true);
    };
  }, [open, onOpenChange, menu]);

  if (!open) return null;

  const close = () => {
    onOpenChange(false);
    onClose();
  };

  return (
    <div
      ref={menu}
      role="menu"
      aria-label={`${label} actions`}
      className="fixed z-[100] w-44 rounded-[var(--radius-md)] border border-[var(--border-default)] bg-[var(--surface-overlay)] p-1 shadow-[var(--shadow-overlay)]"
    >
      <MenuItem
        onClick={() => {
          onOpenChange(false);
          onTogglePinned();
        }}
      >
        {pinned ? "Unpin" : "Pin"}
      </MenuItem>
      {onSendFile && (
        <MenuItem
          onClick={() => {
            onOpenChange(false);
            onSendFile();
          }}
        >
          Send a file…
        </MenuItem>
      )}
      <MenuItem onClick={close}>{leaves ? "Leave and close" : "Close"}</MenuItem>
    </div>
  );
}

function MenuItem({ onClick, children }: { onClick: () => void; children: ReactNode }) {
  return (
    <button
      type="button"
      role="menuitem"
      onClick={onClick}
      className="w-full truncate rounded-[var(--radius-sm)] px-2 py-1 text-left text-[12px] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
    >
      {children}
    </button>
  );
}

function rowClass(selected: boolean, compact: boolean, twoLines = false): string {
  return clsx(
    // `min-w-0` so a long preview truncates rather than widening the row and
    // pushing its menu past the sidebar's edge.
    "flex w-full min-w-0 rounded-[var(--radius-sm)] pr-3 pl-5 text-left text-[12px]",
    twoLines ? "flex-col justify-center gap-0.5 py-1" : "items-center gap-2",
    twoLines ? "min-h-11" : compact ? "h-6" : "h-7",
    selected
      ? "bg-[var(--surface-active)] text-[var(--text-primary)]"
      : "text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]",
  );
}

function StatusDot({ network }: { network: Network }) {
  return <Dot color={connectionColor(network.status)} />;
}

function Dot({ color }: { color: string }) {
  return <span className="h-2 w-2 shrink-0 rounded-full" style={{ background: color }} />;
}

function UnreadMark({ count }: { count: number }) {
  const label = `${count} unread message${count === 1 ? "" : "s"}`;
  return (
    <span
      className="h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--accent)]"
      role="img"
      aria-label={label}
      title={label}
    />
  );
}

function channelSigil(name: string): string {
  return name.startsWith("&") ? "&" : "#";
}

function stripSigil(name: string): string {
  if (!/^[#&+!]/.test(name)) return name;
  const remainder = name.slice(1);
  return /^[#&+!]/.test(remainder) ? name : remainder;
}
