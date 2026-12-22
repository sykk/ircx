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
import { MemberList } from "./MemberList";
import { UserInspector } from "./UserInspector";
import { actionsFor, rankOf, recentSpeakers } from "./members";

/** Shared so an absent lookup returns one stable reference, not a fresh literal. */
const NO_MEMBERS: Member[] = [];
const NO_MESSAGES: ChatMessage[] = [];
/** The same, for a network nobody on it is ignored on. */
const NOBODY: string[] = [];

/** The roster is as wide as the names in it, not as wide as a column somebody chose. */
const ROSTER_MIN = "8rem";
/** What it used to always be. */
const ROSTER_MAX = "13rem";
/** Everything on a row that is not the name: list and row padding, the sigil
 * slot, the away marker, and their gaps. */
const ROSTER_GUTTER = "3.5rem";

/** What the names ask for, which is what the column is until somebody drags it
 * to a width of their own. */
export function rosterWidth(members: readonly Member[], inspecting: boolean): string {
  // The inspector is prose and a set of fields rather than a list of names, so
  // it takes the full column whatever the longest nick happens to be.
  if (inspecting) return ROSTER_MAX;
  const widest = members.reduce(
    (chars, member) => Math.max(chars, member.nick.length),
    0,
  );
  return `clamp(${ROSTER_MIN}, ${widest}ch + ${ROSTER_GUTTER}, ${ROSTER_MAX})`;
}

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
            } else if (view) toggleRoster(view, false);
            return;
          }
          // Typing opens the filter on the character that opened it.
          if (filter !== undefined || selected !== undefined) return;
          if (event.altKey || event.ctrlKey || event.metaKey) return;
          if (event.key.length !== 1 || event.key === " ") return;
          event.preventDefault();
          narrow(event.key);
        }}
        /* Below 440px of pane the roster gives way and the conversation has the width. */
        className="flex h-full min-h-0 shrink-0 flex-col font-mono @max-[440px]:hidden"
        style={{
          width:
            dragged === null
              ? rosterWidth(members, selected !== undefined)
              : `${dragged}px`,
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

        {selected === undefined ? (
          <MemberList
            members={members}
            recentNicks={recentNicks}
            onSelect={(member) => setSelectedNick(member.nick)}
            onMenu={openMemberMenu}
            filter={filter ?? ""}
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
