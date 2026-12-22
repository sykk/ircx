import { useMemo, useRef, useState, type ReactNode } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import type { Member } from "@/types";
import { MemberRow } from "./MemberRow";
import { SectionHeading } from "./Section";
import { GROUP_LABEL, filterMembers, groupMembers, toRows } from "./members";

const HEADER_HEIGHT = 36;
const ROW_HEIGHT = 26;

interface MemberListProps {
  members: Member[];
  recentNicks?: readonly string[];
  onSelect: (member: Member) => void;
  onMenu: (member: Member, x: number, y: number) => void;
  /** What the roster is narrowed to, or "" for a filter open and still empty. */
  filter: string;
  /** Which order it opens in; the reader can change it from the header. */
  initialOrder?: "recent" | "alphabetical";
}

export function MemberList({
  members,
  recentNicks = [],
  onSelect,
  onMenu,
  filter,
  initialOrder = "recent",
}: MemberListProps) {
  const [order, setOrder] = useState<"recent" | "alphabetical">(initialOrder);
  const rows = useMemo(() => {
    const narrowed = filterMembers(members, filter);
    return toRows(groupMembers(narrowed, order === "recent" ? recentNicks : undefined));
  }, [members, recentNicks, filter, order]);

  const scrollRef = useRef<HTMLDivElement>(null);
  // Nothing the virtualiser returns leaves this component, so the compiler
  // skipping it costs nothing.
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: (index) =>
      rows[index]?.kind === "header" ? HEADER_HEIGHT : ROW_HEIGHT,
    overscan: 12,
  });

  return (
    <div ref={scrollRef} className="min-h-0 flex-1 overflow-y-auto px-2 pb-3">
      {rows.length === 0 ? (
        <p className="px-1 py-4 text-[var(--text-muted)]">
          {filter === "" ? "No members" : `Nobody matching ${filter}`}
        </p>
      ) : (
        <div className="relative" style={{ height: virtualizer.getTotalSize() }}>
          {virtualizer.getVirtualItems().map((item) => {
            const row = rows[item.index];
            if (!row) return null;
            return (
              <div
                key={item.key}
                className="absolute top-0 left-0 w-full"
                style={{ height: item.size, transform: `translateY(${item.start}px)` }}
              >
                {row.kind === "header" ? (
                  <SectionHeading
                    title={GROUP_LABEL[row.group]}
                    count={row.count}
                    group={row.group}
                  >
                    {row.group === "members" && (
                      <span className="flex items-center gap-1">
                        <OrderButton
                          selected={order === "recent"}
                          label="Sort members by who spoke last"
                          onClick={() => setOrder("recent")}
                        >
                          recent
                        </OrderButton>
                        <span aria-hidden>·</span>
                        <OrderButton
                          selected={order === "alphabetical"}
                          label="Sort members A to Z"
                          onClick={() => setOrder("alphabetical")}
                        >
                          a–z
                        </OrderButton>
                      </span>
                    )}
                  </SectionHeading>
                ) : (
                  <MemberRow
                    member={row.member}
                    onSelect={onSelect}
                    onMenu={onMenu}
                  />
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

function OrderButton({
  selected,
  label,
  onClick,
  children,
}: {
  selected: boolean;
  label: string;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      aria-pressed={selected}
      onClick={onClick}
      className={selected ? "text-[var(--text-primary)]" : "hover:text-[var(--text-primary)]"}
    >
      {children}
    </button>
  );
}
