import { useRef, useState, type PointerEvent } from "react";
import clsx from "clsx";
import { CheckField, Note, SecondaryButton, SelectField, TextField } from "@/components/onboarding/fields";
import {
  FIELDS_FOR,
  parseFormat,
  type ClassicField,
  type ClassicRole,
  type FormatKind,
} from "@/lib/theme/classic";
import { formatOf, itemsOf, moveItem, newField, newWords, type LineItem } from "./lineItems";

const FIELD_NAMES: Record<ClassicField, string> = {
  time: "Time",
  date: "Date",
  nick: "Nickname",
  mode: "@ or +",
  userhost: "User and host",
  channel: "Channel",
  text: "Text",
  reason: "Reason",
  newnick: "New nickname",
  target: "Who was kicked",
  modes: "Modes",
};

const COLOURS: { value: ClassicRole | "plain"; label: string }[] = [
  { value: "plain", label: "Plain" },
  { value: "prefix", label: "Event marker" },
  { value: "event", label: "Mark on a /me line" },
  { value: "dim", label: "Time and small print" },
  { value: "bracket", label: "Brackets and separator" },
];

/** What a line cannot do without. Leaving out what was said, or who said it,
 * would lose it from the window altogether. */
const KEPT: Partial<Record<FormatKind, readonly ClassicField[]>> = {
  message: ["nick", "text"],
  action: ["nick", "text"],
  notice: ["nick", "text"],
  digest: ["text"],
};

/** How far a press travels before it is a drag and not a click. */
const DRAG = 4;

function fieldName(field: ClassicField, event: FormatKind): string {
  return event === "prompt" && field === "target" ? "Conversation" : FIELD_NAMES[field];
}

/**
 * One line as the pieces it is made of: drag them about, or choose one to
 * change, move or take away.
 *
 * The pieces are held here as well as in the format, because a format has
 * nowhere to keep one whose words have just been deleted to be typed again.
 * They are read afresh whenever the format changes from outside.
 */
export function LineEditor({
  event,
  label,
  format,
  onChange,
}: {
  event: FormatKind;
  /** What the line is, for a screen reader. */
  label: string;
  format: string;
  onChange: (format: string) => void;
}) {
  const [held, setHeld] = useState(() => ({ format, items: itemsOf(format, event) }));
  const [chosen, setChosen] = useState<number | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  if (held.format !== format) {
    setHeld({ format, items: itemsOf(format, event) });
    setChosen(null);
    setProblem(null);
  }

  const row = useRef<HTMLDivElement>(null);
  const press = useRef<{ id: number; x: number; y: number; dragging: boolean } | null>(null);

  const { items } = held;
  const at = items.findIndex((item) => item.id === chosen);
  const item = items[at];

  function commit(next: LineItem[]) {
    const written = formatOf(next);
    /* An empty prompt is no prompt. Any other line has to say something. */
    const parsed = event === "prompt" && written === "" ? null : parseFormat(written, event);
    if (parsed !== null && "problem" in parsed) {
      setProblem("A line needs at least one thing from the Add list on it.");
      setHeld({ format: held.format, items: next });
      return;
    }
    setProblem(null);
    setHeld({ format: written, items: next });
    onChange(written);
  }

  function change(patch: Partial<{ gap: string; text: string; role: ClassicRole | null }>) {
    commit(items.map((each) => (each.id === chosen ? ({ ...each, ...patch } as LineItem) : each)));
  }

  function drag(moved: PointerEvent) {
    const held = press.current;
    if (held === null || row.current === null) return;
    if (!held.dragging && Math.hypot(moved.clientX - held.x, moved.clientY - held.y) < DRAG) return;
    held.dragging = true;
    const from = items.findIndex((each) => each.id === held.id);
    const chips = [...row.current.querySelectorAll<HTMLElement>("[data-chip]")];
    const to = chips.findIndex((chip) => {
      const box = chip.getBoundingClientRect();
      return (
        moved.clientX >= box.left &&
        moved.clientX <= box.right &&
        moved.clientY >= box.top &&
        moved.clientY <= box.bottom
      );
    });
    if (from === -1 || to === -1 || to === from) return;
    /* Past the middle of the one it is over, or a short piece dragged over a
     * long one would change places with it on every move. */
    const box = chips[to]!.getBoundingClientRect();
    const own = chips[from]!.getBoundingClientRect();
    if (Math.abs(box.top - own.top) < box.height / 2) {
      const middle = box.left + box.width / 2;
      if (to > from ? moved.clientX < middle : moved.clientX > middle) return;
    }
    commit(moveItem(items, from, to));
  }

  const missing = FIELDS_FOR[event].filter(
    (field) => !items.some((each) => each.kind === "field" && each.field === field),
  );

  function add(what: string) {
    const field = missing.find((candidate) => candidate === what);
    const added = field === undefined ? newWords() : newField(field);
    const next = [...items];
    next.splice(at === -1 ? next.length : at + 1, 0, added);
    commit(next);
    setChosen(added.id);
  }

  const kept = item?.kind === "field" && (KEPT[event] ?? []).includes(item.field);

  return (
    <div className="flex flex-col gap-3">
      <div ref={row} role="group" aria-label={label} className="flex flex-wrap items-center gap-1.5">
        {items.map((each) => (
          <button
            key={each.id}
            type="button"
            data-chip
            aria-pressed={each.id === chosen}
            onClick={() => setChosen(each.id === chosen ? null : each.id)}
            onPointerDown={(event) => {
              if (event.button !== 0) return;
              press.current = { id: each.id, x: event.clientX, y: event.clientY, dragging: false };
              event.currentTarget.setPointerCapture(event.pointerId);
            }}
            onPointerMove={drag}
            onPointerUp={() => {
              /* The click that ends a drag would otherwise toggle the piece. */
              if (press.current?.dragging) setChosen(each.id === chosen ? null : chosen);
              press.current = null;
            }}
            onPointerCancel={() => {
              press.current = null;
            }}
            className={clsx(
              "h-7 max-w-full cursor-grab touch-none truncate rounded-[var(--radius-sm)] border px-2 text-[12px] active:cursor-grabbing",
              each.kind === "field"
                ? "bg-[var(--accent-muted)] text-[var(--accent)]"
                : "bg-[var(--surface-base)] font-[family-name:var(--font-mono)] text-[var(--text-primary)]",
              each.id === chosen ? "border-[var(--accent)]" : "border-[var(--border-default)]",
            )}
          >
            {each.kind === "field" ? fieldName(each.field, event) : each.text || " "}
          </button>
        ))}
        <select
          aria-label={`Add to ${label}`}
          value=""
          onChange={(event) => add(event.target.value)}
          className="h-7 w-[72px] rounded-[var(--radius-sm)] border border-dashed border-[var(--border-default)] bg-transparent px-1.5 text-[12px] text-[var(--text-secondary)]"
        >
          <option value="" disabled>
            Add
          </option>
          {missing.map((field) => (
            <option key={field} value={field}>
              {fieldName(field, event)}
            </option>
          ))}
          <option value="words">Words of your own</option>
        </select>
      </div>

      {problem !== null && <Note error>{problem}</Note>}

      {item !== undefined && (
        <div className="flex flex-col gap-3 rounded-[var(--radius-md)] border border-[var(--border-subtle)] p-3">
          {item.kind === "words" && (
            <div className="grid grid-cols-2 gap-3">
              <TextField label="Words" value={item.text} onChange={(text) => change({ text })} />
              <SelectField
                label="Colour"
                value={item.role ?? "plain"}
                options={COLOURS}
                onChange={(role) => change({ role: role === "plain" ? null : role })}
              />
            </div>
          )}
          {at > 0 && (
            <CheckField
              label="Space before it"
              checked={item.gap !== ""}
              onChange={(space) => change({ gap: space ? " " : "" })}
            />
          )}
          <div className="flex flex-wrap gap-2">
            <SecondaryButton disabled={at === 0} onClick={() => commit(moveItem(items, at, at - 1))}>
              Move left
            </SecondaryButton>
            <SecondaryButton
              disabled={at === items.length - 1}
              onClick={() => commit(moveItem(items, at, at + 1))}
            >
              Move right
            </SecondaryButton>
            {!kept && (
              <SecondaryButton
                onClick={() => {
                  setChosen(null);
                  commit(items.filter((each) => each.id !== item.id));
                }}
              >
                Remove
              </SecondaryButton>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
