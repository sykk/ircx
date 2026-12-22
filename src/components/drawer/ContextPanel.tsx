import { useCallback, useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { ContextMenu, type ContextMenuState } from "@/components/common/ContextMenu";
import { IconButton } from "@/components/common/IconButton";
import { useAnnounce } from "@/hooks/useAnnounce";
import { ipc } from "@/lib/ipc";
import { sendFileTo } from "@/lib/transfers";
import { useAppStore } from "@/store";
import { sameTarget, targetKey } from "@/store/keys";
import { useChannelForView, useNetwork, useView } from "@/store/selectors";
import type { ViewId } from "@/store/types";
import type { ChatMessage, Member } from "@/types";
import { useMinuteClock } from "@/hooks/useMinuteClock";
import { MemberList } from "./MemberList";
import { PeopleView } from "./PeopleView";
import { UserInspector } from "./UserInspector";
import { actionsFor, rankOf, recentSpeakers } from "./members";
import { activityIn, compositionOf, joinedRecently, operatorsOf } from "./people";

/** Shared so an absent lookup returns one stable reference, not a fresh literal. */
const NO_MEMBERS: Member[] = [];
const NO_MESSAGES: ChatMessage[] = [];
/** The same, for a network nobody on it is ignored on. */
const NOBODY: string[] = [];

/** The column until somebody drags it: room for a name, why it is listed and
 * when on one row, which the people view, the full list and the inspector
 * share so moving between them does not move the conversation. */
const ROSTER_WIDTH = "15rem";

/** The member list for one pane, drawn inside that pane. */
export function ContextPanel({ view }: { view: ViewId | null }) {
  const pane = useView(view);
  const channel = useChannelForView(view);
  const network = useNetwork(channel?.network);
  const key = channel === undefined ? null : targetKey(channel.network, channel.name);
  // One entry, not the whole map: subscribing to `s.members` re-rendered every
  // pane's panel on a join or part in any channel on any network.
  const members = useAppStore((s) => (key === null ? NO_MEMBERS : (s.members[key] ?? NO_MEMBERS)));
  const messages = useAppStore((s) =>
    key === null ? NO_MESSAGES : (s.timelines[key]?.messages ?? NO_MESSAGES),
  );
  const recentNicks = useMemo(() => recentSpeakers(messages), [messages]);
  const highlightWords = useAppStore((s) => s.highlightWords);
  const hushedNicks = useAppStore((s) => s.hushedNicks);
  const now = useMinuteClock();
  const ignored = useAppStore((s) =>
    channel === undefined ? NOBODY : (s.ignored[channel.network] ?? NOBODY),
  );
  const toggleRoster = useAppStore((s) => s.toggleRoster);
  const dcc = useAppStore((s) => s.features.dcc);
  const dragged = useAppStore((s) => s.rosterWidth);
  const ref = useRef<HTMLElement>(null);
  const [menu, setMenu] = useState<ContextMenuState | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  useAnnounce(actionError);

  // Undefined is no filter and the band above the list stays empty.
  const filter = useAppStore((s) => (view === null ? undefined : s.memberFilter[view]));
  const setFilter = useAppStore((s) => s.setMemberFilter);
  const narrow = useCallback(
    (text: string | null) => {
      if (view) setFilter(view, text);
    },
    [view, setFilter],
  );

  // The inspector belongs to the pane, not to the panel: retargeting the view
  // clears it in the store, so nothing here has to notice the channel changed.
  const selectedNick = pane?.selectedUser ?? null;
  const setViewSelectedUser = useAppStore((s) => s.setViewSelectedUser);
  const setSelectedNick = useCallback(
    (nick: string | null) => {
      if (view) setViewSelectedUser(view, nick);
    },
    [view, setViewSelectedUser],
  );

  const selected = members.find((m) => m.nick === selectedNick);
  const currentNick = network?.currentNick ?? null;

  // The full A to Z list, asked for by name; for this channel only, so the
  // next channel opens on its people again.
  const [browsingIn, setBrowsingIn] = useState<string | null>(null);
  const browsing = key !== null && browsingIn === key;
  const people = selected === undefined && filter === undefined && !browsing;

  const activity = useMemo(
    () =>
      activityIn(
        messages,
        members,
        { nick: currentNick, words: highlightWords, hushed: hushedNicks },
        now,
      ),
    [messages, members, currentNick, highlightWords, hushedNicks, now],
  );
  const joined = useMemo(() => joinedRecently(messages, members, now), [messages, members, now]);
  const composition = useMemo(() => compositionOf(members), [members]);
  const operators = useMemo(() => operatorsOf(members), [members]);
  const self =
    currentNick === null
      ? undefined
      : members.find((m) => sameTarget(m.nick, currentNick));

  const openMemberMenu = useCallback(
    (member: Member, x: number, y: number) => {
      if (channel === undefined) return;
      const allowed = actionsFor(self);
      const isIgnored = ignored.some((nick) => sameTarget(nick, member.nick));
      const isOp = rankOf(member) >= 3;
      const isVoiced = member.prefixes.includes("+");
      const run = async (input: string) => {
        setActionError(null);
        try {
          const outcome = await ipc.submitInput(channel.network, channel.name, input);
          if (outcome.kind === "rejected") setActionError(outcome.value);
        } catch (reason) {
          setActionError(
            typeof reason === "string" ? reason : "The command could not be sent.",
          );
        }
      };
      const message = async () => {
        setActionError(null);
        try {
          await ipc.openQuery(channel.network, member.nick);
        } catch (reason) {
          setActionError(typeof reason === "string" ? reason : "The query could not be opened.");
        }
      };
      const sendFile = async () => {
        setActionError(null);
        try {
          await sendFileTo(channel.network, member.nick);
        } catch (reason) {
          setActionError(typeof reason === "string" ? reason : "The file could not be offered.");
        }
      };

      setMenu({
        x,
        y,
        items: [
          {
            kind: "action",
            label: "Details",
            onClick: () => setSelectedNick(member.nick),
          },
          { kind: "separator" },
          { kind: "action", label: "Message", onClick: () => void message() },
          ...(dcc
            ? [{ kind: "action" as const, label: "Send a file…", onClick: () => void sendFile() }]
            : []),
          { kind: "action", label: "Whois", onClick: () => void run(`/whois ${member.nick}`) },
          {
            kind: "action",
            label: isIgnored ? "Stop ignoring" : "Ignore",
            onClick: () =>
              void run(`${isIgnored ? "/unignore" : "/ignore"} ${member.nick}`),
          },
          { kind: "separator" },
          {
            kind: "action",
            label: isOp ? "Take ops" : "Give ops",
            disabled: !allowed.op,
            onClick: () =>
              void run(`/mode ${channel.name} ${isOp ? "-o" : "+o"} ${member.nick}`),
          },
          {
            kind: "action",
            label: isVoiced ? "Take voice" : "Give voice",
            disabled: !allowed.voice,
            onClick: () =>
              void run(
                `/mode ${channel.name} ${isVoiced ? "-v" : "+v"} ${member.nick}`,
              ),
          },
          {
            kind: "action",
            label: "Kick",
            disabled: !allowed.kick,
            onClick: () => void run(`/kick ${channel.name} ${member.nick}`),
          },
          {
            kind: "action",
            label: "Ban",
            disabled: !allowed.ban,
            onClick: () => void run(`/mode ${channel.name} +b ${member.nick}!*@*`),
          },
        ],
      });
    },
    [channel, self, ignored, setSelectedNick, dcc],
  );

  // A query or a console has nobody to list, and an empty column standing in
  // for a roster is worse than the space it costs.
  if (channel === undefined) return null;

  return (
    <div className="flex h-full min-h-0">
      <RosterHandle roster={ref} width={dragged} />
      <aside
        ref={ref}
        aria-label={`${channel.name} members`}
        data-ui="members"
        tabIndex={-1}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.stopPropagation();
            // In the order they are drawn over each other.
            if (selectedNick !== null) setSelectedNick(null);
            else if (filter !== undefined) {
              narrow(null);
              ref.current?.focus();
            } else if (browsing) {
              setBrowsingIn(null);
              ref.current?.focus();
            } else if (view) toggleRoster(view, false);
            return;
          }
          // Typing opens the filter on the character that opened it, except in
          // a field that is already taking the typing.
          if (filter !== undefined || selected !== undefined) return;
          if (event.target instanceof HTMLInputElement) return;
          if (event.altKey || event.ctrlKey || event.metaKey) return;
          if (event.key.length !== 1 || event.key === " ") return;
          event.preventDefault();
          narrow(event.key);
        }}
        /* Below 440px of pane the roster gives way and the conversation has the width. */
        className="flex h-full min-h-0 shrink-0 flex-col font-mono @max-[440px]:hidden"
        style={{
          width: dragged === null ? ROSTER_WIDTH : `${dragged}px`,
        }}
      >
        <div
          data-ui="members-header"
          aria-hidden="true"
          className="h-10 shrink-0"
        />

        {filter !== undefined && selected === undefined && (
          <MemberFilter
            value={filter}
            channel={channel.name}
            onChange={narrow}
            onClear={() => {
              narrow(null);
              ref.current?.focus();
            }}
          />
        )}

        {actionError !== null && (
          <p
            role="alert"
            className="border-b border-[var(--border-subtle)] px-2 py-1 text-[var(--danger)]"
          >
            {actionError}
          </p>
        )}

        {browsing && filter === undefined && selected === undefined && (
          <div className="flex h-9 shrink-0 items-center gap-1 border-b border-[var(--border-subtle)] px-2 font-[family-name:var(--font-ui)] text-[12px]">
            <button
              type="button"
              onClick={() => {
                setBrowsingIn(null);
                ref.current?.focus();
              }}
              className="rounded-[var(--radius-sm)] px-1.5 py-0.5 whitespace-nowrap text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
            >
              ← People
            </button>
            <span className="ml-auto truncate text-[11px] text-[var(--text-muted)]">Everyone</span>
          </div>
        )}

        {people ? (
          <PeopleView
            channel={channel.name}
            members={members}
            composition={composition}
            activity={activity.listed}
            talking={activity.talking}
            operators={operators}
            joined={joined.listed}
            joinedCount={joined.count}
            now={now}
            onSelect={(member) => {
              setSelectedNick(member.nick);
              ref.current?.focus();
            }}
            onMenu={openMemberMenu}
            onSearch={(text) => narrow(text)}
            onBrowse={() => {
              setBrowsingIn(key);
              // The button that asked is gone with the view, and Escape is
              // read on the column.
              ref.current?.focus();
            }}
          />
        ) : selected === undefined ? (
          <MemberList
            members={members}
            recentNicks={recentNicks}
            onSelect={(member) => setSelectedNick(member.nick)}
            onMenu={openMemberMenu}
            filter={filter ?? ""}
            initialOrder={browsing && filter === undefined ? "alphabetical" : "recent"}
          />
        ) : (
          <UserInspector
            network={channel.network}
            member={selected}
            onBack={() => setSelectedNick(null)}
          />
        )}
      </aside>
      {menu !== null && <ContextMenu menu={menu} onClose={() => setMenu(null)} />}
    </div>
  );
}

/** What the roster is narrowed to, in the band above it. */
function MemberFilter({
  value,
  channel,
  onChange,
  onClear,
}: {
  value: string;
  channel: string;
  onChange: (text: string) => void;
  onClear: () => void;
}) {
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => ref.current?.focus(), []);

  return (
    <div className="flex h-11 shrink-0 items-center gap-1 border-b border-[var(--border-default)] px-2">
      <input
        ref={ref}
        type="text"
        value={value}
        aria-label={`Filter ${channel} members`}
        placeholder="Filter"
        onChange={(event) => onChange(event.target.value)}
        className="min-w-0 flex-1 bg-transparent font-mono text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
      />
      <IconButton icon="close" label="Clear filter" onClick={onClear} />
    </div>
  );
}

/** The roster's left edge, dragged. */
function RosterHandle({
  roster,
  width,
}: {
  roster: RefObject<HTMLElement | null>;
  width: number | null;
}) {
  const setRosterWidth = useAppStore((s) => s.setRosterWidth);
  const from = useRef<{ x: number; width: number } | null>(null);

  const drawn = () => roster.current?.getBoundingClientRect().width ?? 0;

  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label="Member list width"
      aria-valuenow={width ?? undefined}
      aria-valuemin={128}
      aria-valuemax={400}
      tabIndex={0}
      className="w-1 shrink-0 cursor-col-resize hover:bg-[var(--accent-muted)] @max-[440px]:hidden"
      onPointerDown={(event) => {
        event.currentTarget.setPointerCapture(event.pointerId);
        from.current = { x: event.clientX, width: drawn() };
      }}
      onPointerMove={(event) => {
        // Against the drag's start rather than the last move, so a pointer past
        // either end of the range comes back on the pixel it left rather than
        // where it has wandered to since.
        const start = from.current;
        if (start) setRosterWidth(start.width + (start.x - event.clientX));
      }}
      onPointerUp={(event) => {
        event.currentTarget.releasePointerCapture(event.pointerId);
        from.current = null;
      }}
      onKeyDown={(event) => {
        if (event.key === "ArrowLeft") setRosterWidth(drawn() + 16);
        else if (event.key === "ArrowRight") setRosterWidth(drawn() - 16);
        else return;
        event.preventDefault();
      }}
    />
  );
}
