import type { ReactNode } from "react";
import { longAgo, shortAgo } from "@/lib/ago";
import { nickColor } from "@/lib/nickColor";
import type { Member } from "@/types";
import type { Activity, Composition, Joined } from "./people";

const REASON_WORDS: Record<Activity["reason"], string> = {
  replied: "replied to you",
  mentioned: "mentioned you",
  talking: "talking",
};

interface PeopleViewProps {
  channel: string;
  members: readonly Member[];
  composition: Composition;
  activity: readonly Activity[];
  talking: number;
  operators: readonly Member[];
  joined: readonly Joined[];
  joinedCount: number;
  now: number;
  onSelect: (member: Member) => void;
  onMenu: (member: Member, x: number, y: number) => void;
  /** Starts a search with what was typed, which the full list answers. */
  onSearch: (text: string) => void;
  onBrowse: () => void;
}

/**
 * The roster people first: who is in the conversation now, who runs the
 * channel, and who just arrived, with everyone else one step away. A large
 * channel lists the useful part and says how many remain, and the search or
 * "Browse everyone" is the route to the rest.
 */
export function PeopleView({
  channel,
  members,
  composition,
  activity,
  talking,
  operators,
  joined,
  joinedCount,
  now,
  onSelect,
  onMenu,
  onSearch,
  onBrowse,
}: PeopleViewProps) {
  return (
    <div data-ui="people" className="min-h-0 flex-1 overflow-y-auto px-2 pt-1 pb-3">
      <Summary
        channel={channel}
        total={members.length}
        composition={composition}
        talking={talking}
      />

      <div className="px-1 pb-2">
        <input
          type="search"
          value=""
          aria-label={`Search ${channel} members`}
          placeholder="Search people"
          onChange={(event) => onSearch(event.target.value)}
          className="h-7 w-full rounded-[var(--radius-sm)] border border-[var(--border-subtle)] bg-transparent px-2 font-[family-name:var(--font-ui)] text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
        />
      </div>

      {/* A channel call's "In the call" section goes here, above the
          conversation, when calls reach channels. */}
      {activity.length > 0 && (
        <Section title="In this conversation" count={talking}>
          {activity.map((entry) => (
            <PersonRow
              key={entry.member.nick}
              member={entry.member}
              detail={REASON_WORDS[entry.reason]}
              strong={entry.reason !== "talking"}
              at={entry.at}
              now={now}
              onSelect={onSelect}
              onMenu={onMenu}
            />
          ))}
        </Section>
      )}

      {operators.length > 0 && (
        <Section title="Operators" count={operators.length}>
          <p className="flex flex-wrap gap-x-2 gap-y-0.5 px-2 py-0.5">
            {operators.map((member) => (
              <NameButton
                key={member.nick}
                member={member}
                onSelect={onSelect}
                onMenu={onMenu}
              />
            ))}
          </p>
        </Section>
      )}

      {joined.length > 0 && (
        <Section title="Joined in the last hour" count={joinedCount}>
          {joined.map((entry) => (
            <PersonRow
              key={entry.member.nick}
              member={entry.member}
              detail={null}
              strong={false}
              at={entry.at}
              now={now}
              onSelect={onSelect}
              onMenu={onMenu}
            />
          ))}
        </Section>
      )}

      <Section title="Members" count={members.length}>
        <button
          type="button"
          onClick={onBrowse}
          className="w-full rounded-[var(--radius-sm)] px-2 py-1 text-left font-[family-name:var(--font-ui)] text-[12px] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
        >
          Browse everyone, A to Z
        </button>
      </Section>
    </div>
  );
}

/** How many, what they are, and how many are talking. */
function Summary({
  channel,
  total,
  composition,
  talking,
}: {
  channel: string;
  total: number;
  composition: Composition;
  talking: number;
}) {
  const parts: { key: keyof Composition; one: string; many: string; color: string }[] = [
    { key: "ops", one: "op", many: "ops", color: "var(--accent)" },
    { key: "voiced", one: "voiced", many: "voiced", color: "var(--accent-muted)" },
    { key: "members", one: "member", many: "members", color: "var(--text-faint)" },
    { key: "away", one: "away", many: "away", color: "var(--border-default)" },
  ];
  const shown = parts.filter((part) => composition[part.key] > 0);
  const counted = (part: (typeof parts)[number]) =>
    `${composition[part.key]} ${composition[part.key] === 1 ? part.one : part.many}`;
  const said = shown.map(counted).join(", ");

  return (
    <div data-ui="people-summary" className="px-1 pt-1 pb-2 font-[family-name:var(--font-ui)]">
      <p className="flex items-baseline gap-2 text-[12px] text-[var(--text-secondary)]">
        <span className="min-w-0 truncate">
          <span className="font-semibold text-[var(--text-primary)] tabular-nums">{total}</span>{" "}
          {total === 1 ? "person" : "people"} in {channel}
        </span>
        {talking > 0 && (
          <span className="ml-auto shrink-0 text-[11px] text-[var(--text-muted)] tabular-nums">
            {talking} talking
          </span>
        )}
      </p>
      {total > 0 && (
        <>
          <div
            role="img"
            aria-label={said}
            className="mt-1.5 flex h-1.5 overflow-hidden rounded-full"
          >
            {shown.map((part) => (
              <span
                key={part.key}
                style={{ flexGrow: composition[part.key], background: part.color }}
              />
            ))}
          </div>
          <p aria-hidden className="mt-1 flex flex-wrap gap-x-2 text-[10px] text-[var(--text-muted)]">
            {shown.map((part) => (
              <span key={part.key} className="flex items-center gap-1 tabular-nums">
                <span className="size-1.5 rounded-full" style={{ background: part.color }} />
                {counted(part)}
              </span>
            ))}
          </p>
        </>
      )}
    </div>
  );
}

/** A heading in the shape the A to Z list's have, so a theme styling one
 * styles both. */
function Section({ title, count, children }: { title: string; count: number; children: ReactNode }) {
  return (
    <section className="pt-2">
      <div
        data-ui="member-group-header"
        className="flex items-end px-2 pb-1 font-[family-name:var(--font-ui)] text-[11px] whitespace-nowrap text-[var(--text-muted)]"
      >
        <h3 className="tracking-wide uppercase">
          {title}
          <span data-ui="member-count">
            <span data-ui="member-count-separator"> · </span>
            {count}
          </span>
        </h3>
      </div>
      <div role="list">{children}</div>
    </section>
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

function PersonRow({
  member,
  detail,
  strong,
  at,
  now,
  onSelect,
  onMenu,
}: {
  member: Member;
  detail: string | null;
  strong: boolean;
  at: string;
  now: number;
  onSelect: (member: Member) => void;
  onMenu: (member: Member, x: number, y: number) => void;
}) {
  const sigil = member.prefixes[0];
  const when = longAgo(at, now);
  return (
    <button
      type="button"
      role="listitem"
      aria-haspopup="menu"
      aria-label={`${member.nick}${detail ? `, ${detail}` : ""}, ${when}${member.away !== null ? ", away" : ""}`}
      data-member={member.nick}
      {...personHandlers(member, onSelect, onMenu)}
      className="flex h-[26px] w-full items-center gap-1.5 rounded-[var(--radius-sm)] px-2 text-left hover:bg-[var(--surface-hover)] focus-visible:bg-[var(--surface-hover)] focus-visible:outline-none"
    >
      <span
        aria-hidden
        data-ui="member-sigil"
        data-sigil={sigil ?? ""}
        className="w-3 shrink-0 font-mono text-[var(--text-muted)]"
      >
        {sigil ?? ""}
      </span>
      <span title={member.nick} className="min-w-0 truncate" style={{ color: nickColor(member.nick) }}>
        {member.nick}
      </span>
      {detail && (
        <span
          className={`min-w-0 truncate font-[family-name:var(--font-ui)] text-[11px] ${
            strong ? "text-[var(--text-secondary)]" : "text-[var(--text-muted)]"
          }`}
        >
          {detail}
        </span>
      )}
      <span
        aria-hidden
        title={new Date(at).toLocaleString()}
        className="ml-auto shrink-0 font-[family-name:var(--font-ui)] text-[10px] text-[var(--text-faint)] tabular-nums"
      >
        {shortAgo(at, now)}
      </span>
    </button>
  );
}

/** One name in the operators' row: the colour, and "away" written beside it
 * rather than a mark that has to be learned. */
function NameButton({
  member,
  onSelect,
  onMenu,
}: {
  member: Member;
  onSelect: (member: Member) => void;
  onMenu: (member: Member, x: number, y: number) => void;
}) {
  const away = member.away !== null;
  return (
    <button
      type="button"
      role="listitem"
      aria-haspopup="menu"
      aria-label={`${member.nick}${away ? ", away" : ""}`}
      data-member={member.nick}
      {...personHandlers(member, onSelect, onMenu)}
      className="inline-flex max-w-full items-baseline gap-1 rounded-[var(--radius-sm)] hover:bg-[var(--surface-hover)] focus-visible:bg-[var(--surface-hover)] focus-visible:outline-none"
    >
      <span
        className="truncate"
        style={{ color: nickColor(member.nick), opacity: away ? 0.6 : undefined }}
      >
        {member.nick}
      </span>
      {away && (
        <span className="font-[family-name:var(--font-ui)] text-[10px] text-[var(--text-faint)]">
          away
        </span>
      )}
    </button>
  );
}
