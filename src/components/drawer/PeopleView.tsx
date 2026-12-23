import { Fragment, useMemo, type ReactNode } from "react";
import { Verification } from "@/components/calls/Verification";
import { Icon } from "@/components/common/Icon";
import { longAgo, shortAgo } from "@/lib/ago";
import { nickColor } from "@/lib/nickColor";
import { mayTalk, roomStatus } from "@/lib/rooms";
import type { Call, Member, RoomPerson, VoiceRoom } from "@/types";
import { regularsOf, type Activity, type Joined } from "./people";
import { SectionHeading, Sigil } from "./Section";

const REASON_WORDS: Record<Activity["reason"], string> = {
  replied: "replied to you",
  mentioned: "mentioned you",
  talking: "talking",
};

interface PeopleViewProps {
  members: readonly Member[];
  activity: readonly Activity[];
  operators: readonly Member[];
  joined: readonly Joined[];
  joinedCount: number;
  /** The reader's own call, when it is with somebody in this channel. */
  call: { call: Call; peer: Member; self: Member | undefined } | undefined;
  /** The channel's voice room, when an op gave it one, with its people's
   * roster entries. */
  room:
    | {
        room: VoiceRoom;
        people: readonly RoomMember[];
        self: Member | undefined;
      }
    | undefined;
  onRoom: (join: boolean) => void;
  /** What joining would change, while the reader is asked; null otherwise. */
  joinAsk: readonly string[] | null;
  onJoinAnswer: (join: boolean) => void;
  now: number;
  onSelect: (member: Member) => void;
  onMenu: (member: Member, x: number, y: number) => void;
  onBrowse: () => void;
  onShowCall: (call: Call) => void;
}

/**
 * The roster people first: who is in the conversation now, who runs the
 * channel, and who just arrived, with everyone else one step away. A large
 * channel lists the useful part and says how many remain, and the search or
 * "Browse everyone" is the route to the rest.
 */
export function PeopleView({
  members,
  activity,
  operators,
  joined,
  joinedCount,
  call,
  room,
  now,
  onSelect,
  onMenu,
  onBrowse,
  onShowCall,
  onRoom,
  joinAsk,
  onJoinAnswer,
}: PeopleViewProps) {
  const regulars = useMemo(() => regularsOf(members), [members]);
  const named = new Set(
    [
      ...activity.map((entry) => entry.member),
      ...operators,
      ...regulars.listed,
      ...joined.map((entry) => entry.member),
      ...(call ? [call.peer, ...(call.self ? [call.self] : [])] : []),
      ...(room ? room.people.map((entry) => entry.member) : []),
      ...(room?.room.joined && room.self ? [room.self] : []),
    ].map((member) => member.nick),
  );
  const rest = members.length - named.size;

  return (
    <div data-ui="people" className="min-h-0 flex-1 overflow-y-auto px-2 pb-3">
      {/* "Your call", not "the call": a 1:1 call is between two people and has
          nothing to do with the channel they are both in. */}
      {call && (
        <section>
          <SectionHeading title={`In your call · ${call.self ? 2 : 1}`}>
            <button
              type="button"
              onClick={() => onShowCall(call.call)}
              className="h-5 rounded-[var(--radius-sm)] px-1.5 text-[var(--state-connected)] hover:bg-[var(--surface-hover)]"
            >
              Go to call
            </button>
          </SectionHeading>
          <div role="list">
            <CallRow
              member={call.peer}
              said={call.call.state === "onHold" ? "on hold" : "in your call"}
              icon={call.call.state === "onHold" ? "pause" : "voice"}
              onSelect={onSelect}
              onMenu={onMenu}
            />
            {call.self && (
              <CallRow
                member={call.self}
                said={call.call.muted ? "you, muted" : "you"}
                icon={call.call.muted ? "micOff" : "mic"}
                onSelect={onSelect}
                onMenu={onMenu}
              />
            )}
          </div>
        </section>
      )}

      {room && (
        <section data-ui="voice-room">
          <SectionHeading title={`In voice · ${room.people.length + (room.room.joined ? 1 : 0)}`}>
            <button
              type="button"
              onClick={() => onRoom(!room.room.joined)}
              className="h-5 rounded-[var(--radius-sm)] px-1.5 text-[var(--state-connected)] hover:bg-[var(--surface-hover)]"
            >
              {room.room.joined ? "Leave" : "Join"}
            </button>
          </SectionHeading>
          <div role="list">
            {room.room.joined && room.self && (
              <CallRow
                member={room.self}
                said={ownRoomWords(room.room)}
                icon={room.room.muted || !mayTalk(room.room) ? "micOff" : "mic"}
                onSelect={onSelect}
                onMenu={onMenu}
              />
            )}
            {room.people.map(({ member, person }) => (
              <Fragment key={member.nick}>
                <CallRow
                  member={member}
                  said={roomWords(person, room.room.joined)}
                  icon="voice"
                  talking={person.speaking}
                  onSelect={onSelect}
                  onMenu={onMenu}
                />
                {room.room.joined &&
                  person.trust !== null &&
                  person.trust !== "verified" &&
                  person.code !== null && (
                    <div className="px-2 pb-1">
                      <Verification
                        network={room.room.network}
                        nick={member.nick}
                        trust={person.trust}
                        code={person.code}
                      />
                    </div>
                  )}
              </Fragment>
            ))}
          </div>
          {joinAsk !== null && (
            <div
              role="alertdialog"
              aria-label="Join voice"
              className="mx-1 mb-1.5 flex flex-col gap-2 rounded-[var(--radius-md)] border border-[var(--border-default)] bg-[var(--surface-raised)] p-2 text-[11.5px] text-[var(--text-secondary)]"
            >
              {joinAsk.map((note) => (
                <p key={note}>{note}</p>
              ))}
              <div className="flex gap-1.5">
                <button
                  type="button"
                  autoFocus
                  onClick={() => onJoinAnswer(true)}
                  className="h-6 flex-1 rounded-[var(--radius-sm)] bg-[var(--accent)] font-medium text-[var(--text-inverse)] hover:bg-[var(--accent-hover)]"
                >
                  Join
                </button>
                <button
                  type="button"
                  onClick={() => onJoinAnswer(false)}
                  className="h-6 flex-1 rounded-[var(--radius-sm)] border border-[var(--border-default)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
                >
                  Cancel
                </button>
              </div>
            </div>
          )}
          {room.people.length === 0 && !room.room.joined && (
            <p className="px-2 pb-1 text-[11px] text-[var(--text-muted)]">Nobody is in voice</p>
          )}
        </section>
      )}

      {activity.length > 0 && (
        <section>
          <SectionHeading title="In this conversation" />
          <div role="list">
            {activity.map((entry) => (
              <ActivityRow
                key={entry.member.nick}
                entry={entry}
                now={now}
                onSelect={onSelect}
                onMenu={onMenu}
              />
            ))}
          </div>
        </section>
      )}

      {operators.length > 0 && (
        <section>
          <SectionHeading title="Operators" count={operators.length} group="operators" />
          <div role="list" className="flex flex-wrap gap-0.5 px-0.5">
            {operators.map((member) => (
              <PersonButton
                key={member.nick}
                member={member}
                label={`${member.nick}${member.away !== null ? ", away" : ""}`}
                onSelect={onSelect}
                onMenu={onMenu}
                className="inline-flex h-6 max-w-full px-1.5"
              >
                <Name member={member} />
                {member.away !== null && <Away />}
              </PersonButton>
            ))}
          </div>
        </section>
      )}

      {joined.length > 0 && (
        <section>
          <SectionHeading title="Joined in the last hour" count={joinedCount} />
          <div role="list">
            {joined.map(({ member, at }) => (
              <PersonButton
                key={member.nick}
                member={member}
                label={`${member.nick}, joined ${longAgo(at, now)}`}
                onSelect={onSelect}
                onMenu={onMenu}
                className="flex h-[26px] w-full px-2"
              >
                <Name member={member} />
                <When at={at} now={now} />
              </PersonButton>
            ))}
          </div>
        </section>
      )}

      <section>
        <SectionHeading title="Members" count={regulars.count} group="members" />
        {regulars.listed.length > 0 && (
          <div role="list">
            {regulars.listed.map((member) => (
              <PersonButton
                key={member.nick}
                member={member}
                label={`${member.nick}${member.away !== null ? ", away" : ""}`}
                onSelect={onSelect}
                onMenu={onMenu}
                className="flex h-[26px] w-full px-2"
              >
                <span className="min-w-0 truncate">
                  <Sigil sigil={member.prefixes[0]} />
                  <Name member={member} />
                </span>
                {member.away !== null && <Away />}
              </PersonButton>
            ))}
          </div>
        )}
        <button
          type="button"
          onClick={onBrowse}
          className="mt-1 flex h-9 w-full items-center gap-2 rounded-[var(--radius-sm)] bg-[var(--surface-raised)] px-2.5 text-left text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]"
        >
          <span className="min-w-0 flex-1 truncate">Browse everyone, A to Z</span>
          <Icon name="chevronRight" size={12} />
        </button>
      </section>

      {rest > 0 && (
        <p className="mx-1 mt-2 text-[10.5px] leading-normal text-[var(--text-muted)]">
          The other {rest} {rest === 1 ? "is" : "are"} a search or a click away.
        </p>
      )}
    </div>
  );
}

/** Enter or a click opens the details; the menu key or a right click the
 * actions, as on a row of the full list. */
function personHandlers(
  member: Member,
  onSelect: (member: Member) => void,
  onMenu: (member: Member, x: number, y: number) => void,
) {
  return {
    onClick: () => onSelect(member),
    onContextMenu: (event: React.MouseEvent) => {
      event.preventDefault();
      onMenu(member, event.clientX, event.clientY);
    },
    onKeyDown: (event: React.KeyboardEvent<HTMLElement>) => {
      if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
      event.preventDefault();
      const rect = event.currentTarget.getBoundingClientRect();
      onMenu(member, rect.left + 8, rect.top + 8);
    },
  };
}

/** One person, as a button on the column: hover, focus, details and actions
 * are the same wherever a name is listed. */
function PersonButton({
  member,
  label,
  className,
  children,
  onSelect,
  onMenu,
}: {
  member: Member;
  label: string;
  className: string;
  children: ReactNode;
  onSelect: (member: Member) => void;
  onMenu: (member: Member, x: number, y: number) => void;
}) {
  return (
    <button
      type="button"
      role="listitem"
      aria-haspopup="menu"
      aria-label={label}
      data-member={member.nick}
      {...personHandlers(member, onSelect, onMenu)}
      className={`items-center gap-2 rounded-[var(--radius-sm)] text-left hover:bg-[var(--surface-hover)] focus-visible:bg-[var(--surface-hover)] ${className}`}
    >
      {children}
    </button>
  );
}

/** Somebody in the conversation: who, and under the name, why they are here. */
function ActivityRow({
  entry: { member, reason, at },
  now,
  onSelect,
  onMenu,
}: {
  entry: Activity;
  now: number;
  onSelect: (member: Member) => void;
  onMenu: (member: Member, x: number, y: number) => void;
}) {
  const why = REASON_WORDS[reason];
  return (
    <PersonButton
      member={member}
      label={`${member.nick}, ${why}, ${longAgo(at, now)}${member.away !== null ? ", away" : ""}`}
      onSelect={onSelect}
      onMenu={onMenu}
      className="flex h-10 w-full px-2"
    >
      <span className="flex min-w-0 flex-1 flex-col gap-px">
        <span className="truncate text-[12.5px] leading-[1.25]">
          <Sigil sigil={member.prefixes[0]} />
          <Name member={member} />
        </span>
        <span
          className="truncate text-[10.5px] leading-[1.25]"
          style={{
            color: reason === "talking" ? "var(--text-muted)" : "var(--accent)",
          }}
        >
          {why}
        </span>
      </span>
      <When at={at} now={now} />
    </PersonButton>
  );
}

export interface RoomMember {
  member: Member;
  person: RoomPerson;
}

/** How a person in the room is doing, as far as the reader's end knows. */
function roomWords(person: RoomPerson, joined: boolean): string {
  const guest = person.guest ? ", guest" : "";
  if (!joined) return `in voice${guest}`;
  if (person.trust === "keyChanged") return "key changed";
  switch (person.link) {
    case "connected":
      return (person.speaking ? "talking" : "in voice") + guest;
    case "unreachable":
      return "couldn't reach";
    default:
      return "connecting";
  }
}

/** The reader's own row in the room. */
function ownRoomWords(room: VoiceRoom): string {
  const status = roomStatus(room);
  if (!status.ready) return `you, ${status.words?.toLowerCase() ?? "joining"}`;
  const words = ["you"];
  if (room.deafened) words.push("deafened");
  else if (!mayTalk(room)) words.push("listening");
  else if (room.muted) words.push("muted");
  if (room.server?.guest === true) words.push("guest");
  return words.join(", ");
}

/** Somebody in the reader's call. */
function CallRow({
  member,
  said,
  icon,
  talking = false,
  onSelect,
  onMenu,
}: {
  member: Member;
  said: string;
  icon: "voice" | "pause" | "mic" | "micOff";
  talking?: boolean;
  onSelect: (member: Member) => void;
  onMenu: (member: Member, x: number, y: number) => void;
}) {
  return (
    <PersonButton
      member={member}
      label={`${member.nick}, ${said}`}
      onSelect={onSelect}
      onMenu={onMenu}
      className="flex h-7 w-full px-2"
    >
      <span className="min-w-0 truncate">
        <Sigil sigil={member.prefixes[0]} />
        <Name member={member} />
      </span>
      <span
        className={`ml-auto shrink-0 ${talking ? "text-[var(--state-connected)]" : "text-[var(--text-muted)]"}`}
        title={said}
      >
        <Icon name={icon} size={12} />
      </span>
    </PersonButton>
  );
}

function Name({ member }: { member: Member }) {
  return (
    <span
      title={member.nick}
      className={`min-w-0 truncate ${member.away !== null ? "pr-0.5 italic" : ""}`}
      style={{ color: nickColor(member.nick) }}
    >
      {member.nick}
    </span>
  );
}

/** Written out rather than a mark that has to be learned. */
export function Away() {
  return <span className="shrink-0 text-[10px] text-[var(--text-muted)]">away</span>;
}

function When({ at, now }: { at: string; now: number }) {
  return (
    <span
      aria-hidden
      title={new Date(at).toLocaleString()}
      className="ml-auto shrink-0 font-mono text-[10px] text-[var(--text-muted)]"
    >
      {shortAgo(at, now)}
    </span>
  );
}
