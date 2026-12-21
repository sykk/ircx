import type { CSSProperties, ReactNode } from "react";
import { describeDay, describeSpan, type Seam } from "./rows";

/* csstype allows only the literal line styles here, and a var() is a string. */
const RULE_STYLE =
  "var(--timeline-rule-style)" as CSSProperties["borderTopStyle"];

/**
 * A break across the pane. It carries its own room rather than borrowing the
 * block gap: a rule set as tightly as the messages either side reads as one
 * more row of conversation, which is the one thing it is not.
 *
 * The line is drawn in the theme's `--timeline-rule-style`. A `pill` label sits
 * in a rounded field of its own tint, for the one rule the reader is meant to
 * act on.
 */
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

/** The same four counts READABILITY.md asks the seam for, in the fewest
 * words that still say them: `9 new · 4 people · 21 min · 1 mention`. A seam
 * is read in passing, and the sentence it replaces wrapped on a narrow pane. */
function shortClauses(seam: Seam): string {
  const parts = [
    `${seam.messages} new`,
    `${seam.people} ${seam.people === 1 ? "person" : "people"}`,
    shortSpan(seam.spanMs),
  ];
  if (seam.mentions > 0) parts.push(`${seam.mentions} mention${seam.mentions === 1 ? "" : "s"}`);
  return parts.join(" · ");
}

/**
 * Where the server's own record of a conversation starts and stops.
 *
 * In the date rule's grey rather than the unread seam's colour: this is a fact
 * about where the words came from, not something the reader has to act on. What
 * it buys is that a service replaying somebody's comings and goings as ordinary
 * messages reads as a transcript rather than as a person in the room. #221.
 */
export function HistoryDivider({ opens }: { opens: boolean }) {
  return (
    <Rule tint="var(--text-faint)">
      {opens ? "From the server's history" : "Live from here"}
    </Rule>
  );
}

/**
 * Where a window opened by a search jump stops and the present resumes. #618.
 *
 * In the date rule's grey for the reason the history rule is: it is a fact
 * about what the pane is holding, and the thing to act on is the pill below it
 * rather than the rule. What it says is not how much is missing — the client
 * does not know, having never asked — only that the two messages it sits
 * between are not each other's neighbours.
 */
export function GapDivider() {
  return (
    <Rule tint="var(--text-faint)">Messages in between are not shown</Rule>
  );
}

/** The size of what is about to be read is the part a skim cannot recover.
 *
 * A classic theme chooses how the marker is drawn — a plain rule, dashes round
 * the words, or the words alone — and never what it says. */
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
