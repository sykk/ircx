import clsx from "clsx";

export function Badge({ count, highlight = false }: { count: number; highlight?: boolean }) {
  return (
    <span
      className={clsx(
        "inline-flex h-4 min-w-4 shrink-0 items-center justify-center rounded-full px-[5px] text-[10px] leading-none font-semibold tabular-nums",
        highlight
          ? "bg-[var(--badge-highlight-bg)] text-[var(--badge-highlight-text)]"
          : "bg-[var(--badge-bg)] text-[var(--badge-text)]",
      )}
    >
      {count > 999 ? "999+" : count}
    </span>
  );
}
