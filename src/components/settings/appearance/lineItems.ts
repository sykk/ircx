import {
  escapeLiteral,
  parseFormat,
  type ClassicField,
  type ClassicRole,
  type FormatKind,
} from "@/lib/theme/classic";

/**
 * A format as pieces a person can pick up and move.
 *
 * A format holds its spaces inside its words, as ` has joined `. A piece holds
 * the space in front of it instead, so moving one takes its own space along
 * and never leaves two together or none.
 */
export type LineItem = { id: number; gap: string } & (
  | { kind: "words"; text: string; role: ClassicRole | null }
  | { kind: "field"; field: ClassicField }
);

/** Closing brackets with a space after them, or everything up to an opening
 * bracket with a space before it, or up to the end; and the space after. */
const PIECES = /([\])>]+(?=\s)|.+?(?=\s+[[(<]+$)|.+)(\s*)/gs;

let nextId = 0;
const newId = () => (nextId += 1);

export function itemsOf(format: string, event: FormatKind): LineItem[] {
  const parsed = parseFormat(format, event);
  if ("problem" in parsed) return [];
  const items: LineItem[] = [];
  let gap = "";
  for (const segment of parsed.segments) {
    if (segment.kind === "literal") {
      const text = segment.text.trim();
      if (text === "") {
        gap += segment.text;
        continue;
      }
      const at = segment.text.indexOf(text);
      gap += segment.text.slice(0, at);
      /* A bracket that closes one thing, the words, and a bracket that opens
       * the next are three pieces, though a format writes them as one. */
      for (const [, piece = "", space = ""] of text.matchAll(PIECES)) {
        items.push({ id: newId(), gap, kind: "words", text: piece, role: null });
        gap = space;
      }
      gap = segment.text.slice(at + text.length);
      continue;
    }
    items.push(
      segment.kind === "field"
        ? { id: newId(), gap, kind: "field", field: segment.field }
        : { id: newId(), gap, kind: "words", text: segment.text, role: segment.role },
    );
    gap = "";
  }
  return items;
}

export function formatOf(items: readonly LineItem[]): string {
  return items
    .map((item, index) => {
      const gap = index === 0 ? "" : item.gap;
      if (item.kind === "field") return `${gap}{${item.field}}`;
      if (item.role === null) return gap + escapeLiteral(item.text);
      // A role's words end at the first brace, so it cannot hold one.
      const text = item.text.replace(/[{}]/g, "");
      return text === "" ? gap : `${gap}{${item.role}:${text}}`;
    })
    .join("");
}

export function newField(field: ClassicField): LineItem {
  return { id: newId(), gap: " ", kind: "field", field };
}

export function newWords(): LineItem {
  return { id: newId(), gap: " ", kind: "words", text: "text", role: null };
}

export function moveItem(items: readonly LineItem[], from: number, to: number): LineItem[] {
  const next = [...items];
  const [moved] = next.splice(from, 1);
  if (moved === undefined) return next;
  next.splice(to, 0, moved);
  /* Whichever piece was first had no space to bring, having had nothing in
   * front of it. */
  return next.map((item, index) =>
    index > 0 && item.id === items[0]?.id && item.gap === "" ? { ...item, gap: " " } : item,
  );
}

export type TimePlace = "start" | "end" | "none";

/** Where a line has its time, or null where it is somewhere in the middle. */
export function timePlaceOf(items: readonly LineItem[]): TimePlace | null {
  const at = items.findIndex((item) => item.kind === "field" && item.field === "time");
  if (at === -1) return "none";
  if (at === 0) return "start";
  return at === items.length - 1 ? "end" : null;
}

export function withTimePlace(items: readonly LineItem[], place: TimePlace): LineItem[] {
  const at = items.findIndex((item) => item.kind === "field" && item.field === "time");
  if (place === "none") return items.filter((_, index) => index !== at);
  const held = at === -1 ? [...items, newField("time")] : [...items];
  return moveItem(held, at === -1 ? held.length - 1 : at, place === "start" ? 0 : held.length - 1);
}

export type NickStyle = "none" | "angle" | "square" | "colon";

export const NICK_STYLES: readonly { id: NickStyle; name: string }[] = [
  { id: "none", name: "None" },
  { id: "angle", name: "<nick>" },
  { id: "square", name: "[nick]" },
  { id: "colon", name: "nick:" },
];

const WRAP: Record<NickStyle, readonly [string, string]> = {
  none: ["", ""],
  angle: ["<", ">"],
  square: ["[", "]"],
  colon: ["", ":"],
};

/** Where the name is, with the membership mark that is written against it, and
 * what is written against the two of them on either side. */
function aroundNick(items: readonly LineItem[]) {
  const nick = items.findIndex((item) => item.kind === "field" && item.field === "nick");
  if (nick === -1) return null;
  const before = items[nick - 1];
  const start =
    before?.kind === "field" && before.field === "mode" && items[nick]!.gap === ""
      ? nick - 1
      : nick;
  const lead = items[start - 1];
  const tail = items[nick + 1];
  return {
    start,
    end: nick,
    open: lead?.kind === "words" && items[start]!.gap === "" ? lead.text : "",
    close: tail?.kind === "words" && tail.gap === "" ? tail.text : "",
  };
}

/** How the name is set off, or null for something none of the styles is. */
export function nickStyleOf(items: readonly LineItem[]): NickStyle | null {
  const around = aroundNick(items);
  if (around === null) return null;
  return (
    NICK_STYLES.find(({ id }) => WRAP[id][0] === around.open && WRAP[id][1] === around.close)?.id ??
    null
  );
}

export function withNickStyle(items: readonly LineItem[], style: NickStyle): LineItem[] {
  const around = aroundNick(items);
  if (around === null) return [...items];
  const { start, end, open, close } = around;
  const [opening, closing] = WRAP[style];

  const before = items.slice(0, open === "" ? start : start - 1);
  const after = items.slice(end + (close === "" ? 1 : 2));
  const name = items.slice(start, end + 1);
  const gap = open === "" ? name[0]!.gap : items[start - 1]!.gap;
  const words = (text: string, space: string): LineItem => ({
    id: newId(),
    gap: space,
    kind: "words",
    text,
    role: null,
  });

  const middle =
    opening === ""
      ? name.map((item, index) => (index === 0 ? { ...item, gap } : item))
      : [words(opening, gap), ...name.map((item, index) => (index === 0 ? { ...item, gap: "" } : item))];
  if (closing !== "") middle.push(words(closing, ""));
  return [
    ...before,
    ...middle,
    ...after.map((item, index) => (index === 0 && item.gap === "" ? { ...item, gap: " " } : item)),
  ];
}
