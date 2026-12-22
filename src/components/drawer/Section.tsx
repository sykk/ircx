import type { ReactNode } from "react";

/** The heading over a group in the member column, the same over the people
 * view's sections and the A to Z list's, so a theme styling one styles both.
 * The count is in a span of its own, so a theme's ui.css can set it as irssi
 * did, `-- operators (2)`, without the words changing. */
export function SectionHeading({
  title,
  count,
  group,
  children,
}: {
  title: string;
  count?: number;
  group?: string;
  /** A control for the group, beside its name. */
  children?: ReactNode;
}) {
  return (
    <div
      data-ui="member-group-header"
      data-group={group}
      className="mx-1 mt-3.5 mb-1.5 flex items-center gap-2 text-[10.5px] leading-4 whitespace-nowrap text-[var(--text-muted)]"
    >
      <h3 className="flex min-w-0 flex-1 items-center font-semibold tracking-[0.06em] uppercase">
        <span className="truncate">{title}</span>
        {count !== undefined && (
          <span
            data-ui="member-count"
            className="ml-auto pl-2 font-normal tracking-normal tabular-nums"
          >
            {count}
          </span>
        )}
      </h3>
      {children}
    </div>
  );
}

/** A channel rank in front of a name, in the colour the theme has for it. A
 * theme with none of its own draws every rank quiet. */
export function Sigil({ sigil }: { sigil: string | undefined }) {
  return (
    <span
      aria-hidden
      data-ui="member-sigil"
      data-sigil={sigil ?? ""}
      className="font-mono text-[10.5px]"
      style={{ color: sigilColor(sigil) }}
    >
      {sigil ?? ""}
    </span>
  );
}

function sigilColor(sigil: string | undefined): string {
  if (sigil === "@" || sigil === "~" || sigil === "&") return "var(--member-op, var(--text-muted))";
  if (sigil === "+" || sigil === "%") return "var(--member-voice, var(--text-muted))";
  return "var(--text-muted)";
}
