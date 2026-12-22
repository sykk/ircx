import type { CSSProperties, ReactNode } from "react";
import { describeDay, describeSpan, type Seam } from "./rows";

/* csstype allows only the literal line styles here, and a var() is a string. */
const RULE_STYLE =
  "var(--timeline-rule-style)" as CSSProperties["borderTopStyle"];

/** A break across the pane. */
function Rule({
  tint,
  pill = false,
  children,
}: {
  tint: string;
  pill?: boolean;
  children: ReactNode;
}) {
  const line = (
    <span
      aria-hidden
      className="flex-1 border-t"
      style={{ borderColor: tint, borderTopStyle: RULE_STYLE }}
    />
  );
  return (
    <div
      className="flex items-center gap-3"
      style={{
        paddingInline: "var(--timeline-rail-pad)",
        paddingBlock: "var(--timeline-rule-gap)",
      }}
      role="separator"
    >
      {line}
      <span
        className={
          pill
            ? "rounded-full border px-3 py-0.5 text-[12px]"
            : "text-[11px] font-medium"
        }
        style={
          pill
            ? {
                color: tint,
                borderColor: `color-mix(in srgb, ${tint} 45%, transparent)`,
                background: `color-mix(in srgb, ${tint} 12%, transparent)`,
              }
            : { color: tint }
        }
      >
        {children}
      </span>
      {line}
    </div>
  );
}

export function DateSeparator({ at }: { at: string }) {
  return <Rule tint="var(--text-faint)">{describeDay(at)}</Rule>;
}

/** The whole sentence, for a screen reader and the tooltip. */
function clauses(seam: Seam): string {
  const size = [
    `${seam.messages} message${seam.messages === 1 ? "" : "s"}`,
    `${seam.people} ${seam.people === 1 ? "person" : "people"}`,
    describeSpan(seam.spanMs),
  ].join(", ");
  if (seam.mentions === 0) return size;
  return `${size} · ${seam.mentions} of them mention${seam.mentions === 1 ? "s" : ""} you`;
}

function shortSpan(ms: number): string {
  const minutes = Math.round(ms / 60_000);
  if (minutes < 1) return "<1 min";
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.round(minutes / 60);
  if (hours < 48) return `${hours} hr`;
  return `${Math.round(hours / 24)} days`;
}

/** The same four counts READABILITY.md asks the seam for, in the fewest words
 * that still say them: `9 new · 4 people · 21 min · 1 mention`. */
function shortClauses(seam: Seam): string {
  const parts = [
    `${seam.messages} new`,
    `${seam.people} ${seam.people === 1 ? "person" : "people"}`,
    shortSpan(seam.spanMs),
  ];
  if (seam.mentions > 0) parts.push(`${seam.mentions} mention${seam.mentions === 1 ? "" : "s"}`);
  return parts.join(" · ");
}

/** Where the server's own record of a conversation starts and stops. */
export function HistoryDivider({ opens }: { opens: boolean }) {
  return (
    <Rule tint="var(--text-faint)">
      {opens ? "From the server's history" : "Live from here"}
    </Rule>
  );
}

/** Where a window opened by a search jump stops and the present resumes. */
export function GapDivider() {
  return (
    <Rule tint="var(--text-faint)">Messages in between are not shown</Rule>
  );
}

/** The size of what is about to be read is the part a skim cannot recover. */
export function UnreadDivider({
  seam,
  marker = "pill",
}: {
  seam: Seam;
  marker?: "pill" | "rule" | "dashes" | "label";
}) {
  const words =
    seam.messages === 0 ? (
      "New messages"
    ) : (
      <span title={clauses(seam)}>
        <span aria-hidden>{shortClauses(seam)}</span>
        <span className="sr-only">{clauses(seam)}</span>
      </span>
    );
  if (marker === "pill" || marker === "rule") {
    return (
      <Rule tint="var(--divider-unread)" pill={marker === "pill"}>
        {words}
      </Rule>
    );
  }
  return (
    <div
      role="separator"
      className="whitespace-nowrap overflow-hidden text-[12px]"
      style={{
        paddingInline: "var(--timeline-rail-pad)",
        paddingBlock: "var(--timeline-rule-gap)",
        color: "var(--divider-unread)",
      }}
    >
      {marker === "dashes" ? <>── {words} ──</> : words}
    </div>
  );
}
