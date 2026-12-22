import { useEffect, useRef } from "react";
import { Icon } from "@/components/common/Icon";
import type { Composition } from "./people";

interface RosterHeaderProps {
  channel: string;
  total: number;
  composition: Composition;
  talking: number;
  /** What the list is narrowed to, or undefined while nobody is looking for
   * anyone. */
  filter: string | undefined;
  onFilter: (text: string | null) => void;
}

/** How many are here, what they are, how many are talking, and the box that
 * finds one of them. It stays put whichever list is under it. */
export function RosterHeader({
  channel,
  total,
  composition,
  talking,
  filter,
  onFilter,
}: RosterHeaderProps) {
  const parts: { key: keyof Composition; one: string; many: string; color: string }[] = [
    { key: "ops", one: "op", many: "ops", color: "var(--accent)" },
    {
      key: "voiced",
      one: "voiced",
      many: "voiced",
      color: "var(--member-voice, var(--text-muted))",
    },
    { key: "members", one: "member", many: "members", color: "var(--border-strong)" },
    { key: "away", one: "away", many: "away", color: "var(--text-faint)" },
  ];
  const shown = parts.filter((part) => composition[part.key] > 0);
  const counted = (part: (typeof parts)[number]) =>
    `${composition[part.key]} ${composition[part.key] === 1 ? part.one : part.many}`;

  return (
    <div
      data-ui="people-summary"
      className="flex shrink-0 flex-col gap-2.5 border-b border-[var(--border-subtle)] px-3 pt-3.5 pb-2.5"
    >
      <p className="flex items-baseline gap-1.5 leading-[1.2] text-[var(--text-muted)]">
        <span className="text-[20px] font-semibold text-[var(--text-primary)]">{total}</span>
        <span className="min-w-0 truncate">
          {total === 1 ? "person" : "people"} in {channel}
        </span>
        {talking > 0 && (
          <span className="ml-auto shrink-0 text-[11px] text-[var(--state-connected)]">
            {talking} talking
          </span>
        )}
      </p>
      {total > 0 && (
        <>
          <div
            role="img"
            aria-label={shown.map(counted).join(", ")}
            className="flex h-1.5 gap-0.5 overflow-hidden rounded-[3px]"
          >
            {shown.map((part) => (
              <span
                key={part.key}
                title={counted(part)}
                className="min-w-1"
                style={{ flex: `${composition[part.key]} 1 0`, background: part.color }}
              />
            ))}
          </div>
          <p
            aria-hidden
            className="flex flex-wrap gap-x-2.5 gap-y-1 text-[10.5px] leading-[1.25] text-[var(--text-muted)]"
          >
            {shown.map((part) => (
              <span key={part.key} className="flex items-center gap-1">
                <span className="size-1.5 rounded-[2px]" style={{ background: part.color }} />
                {counted(part)}
              </span>
            ))}
          </p>
        </>
      )}
      <Search channel={channel} filter={filter} onFilter={onFilter} />
    </div>
  );
}

function Search({
  channel,
  filter,
  onFilter,
}: Pick<RosterHeaderProps, "channel" | "filter" | "onFilter">) {
  const ref = useRef<HTMLInputElement>(null);
  // The filter is also opened from the palette, and by typing anywhere in the
  // column; either way the next character belongs here.
  const looking = filter !== undefined;
  useEffect(() => {
    if (looking) ref.current?.focus();
  }, [looking]);

  return (
    <div
      data-ui="member-search"
      className="flex h-8 items-center gap-2 rounded-[var(--radius-md)] border border-[var(--border-default)] bg-[var(--surface-raised)] pr-2 pl-2.5 text-[var(--text-muted)] focus-within:border-[var(--accent)]"
    >
      <Icon name="search" size={12} />
      <input
        ref={ref}
        type="text"
        value={filter ?? ""}
        aria-label={`Find someone in ${channel}`}
        placeholder={`Find someone in ${channel}`}
        onChange={(event) => onFilter(event.target.value === "" ? null : event.target.value)}
        className="min-w-0 flex-1 bg-transparent text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
      />
      {filter !== undefined && filter !== "" && (
        <button
          type="button"
          aria-label="Clear search"
          title="Clear search"
          onClick={() => onFilter(null)}
          className="rounded-[var(--radius-sm)] p-1 hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
        >
          <Icon name="close" size={12} />
        </button>
      )}
    </div>
  );
}
