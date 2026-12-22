import { useCallback, useMemo, useRef, useState, type RefObject } from "react";
import { ContextMenu, type ContextMenuState } from "@/components/common/ContextMenu";
import { useAnnounce } from "@/hooks/useAnnounce";
import { connectedCallOn, liveCalls } from "@/lib/calls";
import { addressNoticeSeen, joinedRoom, markAddressNoticeSeen } from "@/lib/rooms";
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
import { RosterHeader } from "./RosterHeader";
import { UserInspector } from "./UserInspector";
import { actionsFor, rankOf, recentSpeakers } from "./members";
import { activityIn, compositionOf, joinedRecently, operatorsOf } from "./people";

/** Shared so an absent lookup returns one stable reference, not a fresh literal. */
const NO_MEMBERS: Member[] = [];
const NO_MESSAGES: ChatMessage[] = [];
/** The same, for a network nobody on it is ignored on. */
const NOBODY: string[] = [];

/** The column until somebody drags it, which the people view, the full list and
 * the inspector share so moving between them does not move the conversation. */
const ROSTER_WIDTH = "300px";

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
  // A search opened and still empty has narrowed nothing.
  const looking = filter !== undefined && filter !== "";
  const people = selected === undefined && !looking && !browsing;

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

  const showCall = useAppStore((s) => s.showCall);
  const running = useAppStore((s) =>
    channel === undefined || !s.features.calls ? undefined : connectedCallOn(s.calls, channel.network),
  );
  const call = useMemo(() => {
    if (running === undefined) return undefined;
    const peer = members.find((m) => sameTarget(m.nick, running.peer));
    return peer && { call: running, peer, self };
  }, [running, members, self]);

  const voiceRoom = useAppStore((s) =>
    key === null || !s.features.calls ? undefined : s.voiceRooms[key],
  );
  const room = useMemo(() => {
    if (voiceRoom === undefined) return undefined;
    const people = voiceRoom.people.flatMap((person) => {
      const member = members.find((m) => sameTarget(m.nick, person.nick));
      return member ? [{ member, person }] : [];
    });
    return { room: voiceRoom, people, self };
  }, [voiceRoom, members, self]);
  // What joining would change, said before it does: the address shared,
  // once; a call put on hold; another room left.
  const [joinAsk, setJoinAsk] = useState<{ notes: string[]; notice: boolean } | null>(null);
  const changeRoom = useCallback(
    (join: boolean) => {
      if (channel === undefined) return;
      setActionError(null);
      setJoinAsk(null);
      const run = join
        ? ipc.joinVoiceRoom(channel.network, channel.name)
        : ipc.leaveVoiceRoom(channel.network);
      run.catch((reason: unknown) => {
        setActionError(typeof reason === "string" ? reason : "The voice room could not be changed.");
      });
    },
    [channel],
  );
  const toggleRoom = useCallback(
    async (join: boolean) => {
      if (!join || channel === undefined) return changeRoom(join);
      const state = useAppStore.getState();
      const notes: string[] = [];
      const relayOnly = addressNoticeSeen()
        ? true
        : await ipc.callSettings().then(
            (settings) => settings.relayOnly,
            () => false,
          );
      const notice = !relayOnly;
      if (notice) {
        notes.push(
          "The people in the room can see your IP address. Turn on relay only in Settings › Calls to hide it.",
        );
      }
      const call = liveCalls(state.calls).find((one) => one.state === "active");
      if (call) notes.push(`Joining puts your call with ${call.peer} on hold.`);
      const other = joinedRoom(state.voiceRooms);
      if (other && other.channel !== channel.name) notes.push(`Joining leaves voice in ${other.channel}.`);
      if (notes.length === 0) return changeRoom(true);
      setJoinAsk({ notes, notice });
    },
    [channel, changeRoom],
  );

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
    <div className="relative flex h-full min-h-0">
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
        /* Below 500px of pane the roster gives way and the conversation has the width. */
        className="flex h-full min-h-0 shrink-0 flex-col border-l border-[var(--border-subtle)] bg-[var(--surface-sidebar)] text-[12px] text-[var(--text-secondary)] @max-[500px]:hidden"
        style={{
          width: dragged === null ? ROSTER_WIDTH : `${dragged}px`,
        }}
      >
        {selected === undefined && (
          <RosterHeader
            channel={channel.name}
            total={members.length}
            composition={composition}
            talking={activity.talking}
            filter={filter}
            onFilter={narrow}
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

        {browsing && !looking && selected === undefined && (
          <div className="flex h-9 shrink-0 items-center gap-1 border-b border-[var(--border-subtle)] px-2">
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
            members={members}
            activity={activity.listed}
            operators={operators}
            joined={joined.listed}
            joinedCount={joined.count}
            call={call}
            room={room}
            onRoom={(join) => void toggleRoom(join)}
            joinAsk={joinAsk?.notes ?? null}
            onJoinAnswer={(yes) => {
              if (!yes) return setJoinAsk(null);
              if (joinAsk?.notice) markAddressNoticeSeen();
              changeRoom(true);
            }}
            onShowCall={showCall}
            now={now}
            onSelect={(member) => {
              setSelectedNick(member.nick);
              ref.current?.focus();
            }}
            onMenu={openMemberMenu}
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
            initialOrder={browsing && !looking ? "alphabetical" : "recent"}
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
      className="absolute inset-y-0 left-0 z-10 w-1 -translate-x-1/2 cursor-col-resize hover:bg-[var(--accent-muted)] @max-[500px]:hidden"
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
