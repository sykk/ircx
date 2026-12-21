/** What of the preview can be styled on its own. */
export type PartId =
  | "nick"
  | "time"
  | "spine"
  | "message"
  | "mention"
  | "system"
  | "conversation"
  | "window";

interface Part {
  id: PartId;
  name: string;
  /** What draws this part in the preview. The markers are the timeline's own,
   * since the preview is the timeline's own rows. */
  selector: string;
  /** The tokens it is drawn in, by kind of theme. One the theme in force does
   * not define is passed over. */
  modern: readonly string[];
  classic: readonly string[];
}

const NICKS = Array.from({ length: 10 }, (_, index) => `--nick-${index + 1}`);
const SPACING = ["--timeline-block-gap", "--timeline-row-pad-y", "--timeline-body-leading"];

const PARTS: readonly Part[] = [
  {
    id: "nick",
    name: "Nicknames",
    selector: '[data-part="nick"], [data-ui="message-nick"]',
    modern: NICKS,
    classic: [...NICKS, "--classic-bracket"],
  },
  {
    id: "time",
    name: "Timestamps",
    selector: 'time, [data-part="time"]',
    modern: ["--text-muted", "--text-faint"],
    classic: ["--classic-dim"],
  },
  {
    id: "spine",
    name: "Spine",
    selector: "[data-spine]",
    modern: ["--border-strong", "--timeline-spine-width", "--timeline-spine-gap", "--timeline-group-gap"],
    classic: [],
  },
  {
    id: "message",
    name: "Messages",
    selector: '[data-ui="message-row"]:not([data-highlight])',
    modern: ["--text-primary"],
    classic: ["--text-primary", "--classic-event"],
  },
  {
    id: "mention",
    name: "Mentions of you",
    selector: '[data-ui="message-row"][data-highlight]',
    modern: ["--mention-bg", "--accent-muted", "--accent"],
    classic: ["--mention-bg", "--accent-muted"],
  },
  {
    id: "system",
    name: "Joins and other events",
    selector: '[data-part="system"], [data-ui="classic-system"]',
    modern: ["--text-muted", "--text-faint"],
    classic: [
      "--classic-prefix",
      "--text-secondary",
      "--classic-host",
      "--classic-channel",
      "--classic-bracket",
    ],
  },
  {
    id: "conversation",
    name: "Conversation",
    selector: '[data-part="conversation"]',
    modern: ["--surface-base", ...SPACING, "--timeline-rail-pad", "--timeline-rule-style"],
    classic: ["--surface-base", ...SPACING, "--timeline-rail-pad"],
  },
  {
    id: "window",
    name: "Window around it",
    selector: '[data-part="window"]',
    modern: [
      "--surface-sidebar",
      "--surface-raised",
      "--surface-overlay",
      "--surface-active",
      "--border-subtle",
      "--border-default",
      "--radius-sm",
      "--radius-md",
      "--radius-lg",
    ],
    classic: [
      "--classic-bar",
      "--classic-bar-text",
      "--surface-sidebar",
      "--surface-raised",
      "--surface-overlay",
      "--border-subtle",
      "--border-default",
      "--member-op",
      "--member-voice",
    ],
  },
];

/** A classic line has no spine, so there is none to style. */
export function partsFor(modern: boolean): readonly Part[] {
  return modern ? PARTS : PARTS.filter((part) => part.id !== "spine");
}

export function partTokens(id: PartId, modern: boolean): readonly string[] {
  const part = PARTS.find((candidate) => candidate.id === id);
  return part === undefined ? [] : modern ? part.modern : part.classic;
}

/** How far outside a part a click still counts as on it. A spine is three
 * pixels wide, which nobody can hit. */
const REACH = 4;

/**
 * The part under a point, and the box it is drawn in.
 *
 * Found by measuring rather than by asking the document what is there: the
 * sample is inert, and hit testing passes over inert elements. Parts nest (a
 * nickname sits in a line, which sits in the conversation), so the smallest box
 * around the point is the one the reader is pointing at.
 */
export function partAt(
  root: HTMLElement,
  x: number,
  y: number,
  modern: boolean,
): { part: Part; box: DOMRect } | null {
  const conversation = root.querySelector('[data-part="conversation"]');
  const outside =
    conversation === null || !contains(conversation.getBoundingClientRect(), x, y, 0);

  let found: { part: Part; box: DOMRect } | null = null;
  for (const part of partsFor(modern)) {
    for (const element of root.querySelectorAll(part.selector)) {
      /* A row scrolled out of sight still has a box, and it lies over the
       * header or the composer. */
      if (outside && conversation?.contains(element)) continue;
      for (const box of element.getClientRects()) {
        if (!contains(box, x, y, REACH)) continue;
        if (found === null || area(box) < area(found.box)) found = { part, box };
      }
    }
  }
  return found;
}

function contains(box: DOMRect, x: number, y: number, reach: number): boolean {
  return (
    x >= box.left - reach && x <= box.right + reach && y >= box.top - reach && y <= box.bottom + reach
  );
}

function area(box: DOMRect): number {
  return box.width * box.height;
}
