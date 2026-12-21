import { useId, useState } from "react";
import { CheckField, Group, Note, SecondaryButton, TextField } from "@/components/onboarding/fields";
import { ClassicLine } from "@/components/timeline/Classic";
import { formatClock } from "@/components/timeline/rows";
import type { Theme } from "@/lib/theme";
import {
  CLASSIC_EVENTS,
  FIELDS_FOR,
  formatText,
  NICK_COLUMN_MAX,
  NICK_COLUMN_MIN,
  SEPARATOR_MAX,
  type ClassicEvent,
  type ClassicField,
  type ClassicMarker,
  type ClassicTheme,
  type ClassicWrap,
} from "@/lib/theme/classic";
import { EVENT_NAMES, withClassicEdits, type ClassicEdits } from "@/lib/theme/classicEdits";
import { selectClassic } from "@/lib/theme/session";
import { useAppStore } from "@/store";
import { LineEditor } from "./LineEditor";
import {
  formatOf,
  itemsOf,
  NICK_STYLES,
  nickStyleOf,
  timePlaceOf,
  withNickStyle,
  withTimePlace,
} from "./lineItems";
import { LookBar } from "./LookBar";
import { Control, Segments } from "./lookFields";
import { Preview } from "./Preview";
import { PREVIEW_TARGET } from "./previewChannel";

/** What each line is shown saying. Most of these events are not in the sample
 * conversation, so each is drawn beside its own editor. */
const EXAMPLES: readonly { event: ClassicEvent; fields: Partial<Record<ClassicField, string>> }[] = [
  { event: "action", fields: { nick: "mira", mode: " ", text: "tries it on staging" } },
  { event: "notice", fields: { nick: "alex", mode: "@", text: "restarting in five minutes" } },
  { event: "join", fields: { nick: "opal", userhost: "opal@example.org", channel: PREVIEW_TARGET } },
  {
    event: "part",
    fields: { nick: "opal", userhost: "opal@example.org", channel: PREVIEW_TARGET, reason: "lunch" },
  },
  { event: "quit", fields: { nick: "kiwi", userhost: "kiwi@example.org", reason: "Ping timeout" } },
  { event: "nick", fields: { nick: "kiwi", userhost: "kiwi@example.org", newnick: "kiwi_away" } },
  { event: "topic", fields: { nick: "alex", channel: PREVIEW_TARGET, text: "ircd development" } },
  { event: "mode", fields: { nick: "mira", channel: PREVIEW_TARGET, modes: "+o sam" } },
  {
    event: "kick",
    fields: { nick: "alex", channel: PREVIEW_TARGET, target: "volt", reason: "flooding" },
  },
  { event: "digest", fields: { text: "12 joined, 3 left" } },
  { event: "day", fields: { date: new Date().toDateString() } },
];

const WRAPS: readonly { id: ClassicWrap; name: string }[] = [
  { id: "hang-text", name: "Under text" },
  { id: "hang-time", name: "Under name" },
  { id: "none", name: "Left edge" },
];

const MARKERS: readonly { id: ClassicMarker; name: string }[] = [
  { id: "rule", name: "Line" },
  { id: "dashes", name: "Dashes" },
  { id: "label", name: "Words only" },
];

const DEFAULT_COLUMN = 12;

/**
 * How a classic theme writes its lines, piece by piece.
 *
 * What it edits is the same `classic` section a theme.json holds, so a look
 * saved from here is a theme anybody could have written by hand.
 */
export function LineBuilder({
  theme,
  classic: base,
  onBack,
}: {
  theme: Theme;
  classic: ClassicTheme;
  onBack: () => void;
}) {
  const edits = useAppStore((s) => s.classicEdits[theme.id]);
  const classic = withClassicEdits(base, edits);
  const [open, setOpen] = useState<ClassicEvent | null>(null);
  const widthId = useId();

  const change = (next: ClassicEdits) => selectClassic(theme, next);
  const write = (event: ClassicEvent, format: string) => change({ formats: { [event]: format } });

  const message = formatText(classic.formats.message);
  const items = itemsOf(message, "message");
  /* A line that starts with its time and one that does not cannot be set in the
   * same columns, and moving it on a dozen lines by hand is nobody's idea of a
   * setting. */
  const place = timePlaceOf(items);
  const strays =
    place === null
      ? []
      : CLASSIC_EVENTS.filter(
          (event) =>
            FIELDS_FOR[event].includes("time") &&
            timePlaceOf(itemsOf(formatText(classic.formats[event]), event)) !== place,
        );
  function matchTimes() {
    if (place === null) return;
    const formats: ClassicEdits["formats"] = {};
    for (const event of strays) {
      const own = itemsOf(formatText(classic.formats[event]), event);
      formats[event] = formatOf(withTimePlace(own, place));
    }
    change({ formats });
  }

  const column = classic.nick === "inline" ? null : classic.nick;

  return (
    <div className="flex flex-col gap-6 px-6 py-6">
      <header className="flex items-start justify-between gap-6">
        <div className="flex flex-col gap-1">
          <h2 className="text-[22px] font-semibold text-[var(--text-primary)]">Line builder</h2>
          <p className="text-[12px] text-[var(--text-muted)]">
            How {theme.manifest.name} writes each line. Drag a piece to move it, or click it to
            change it.
          </p>
        </div>
        <SecondaryButton onClick={onBack}>Back</SecondaryButton>
      </header>

      <div className="grid items-start gap-4 @3xl:grid-cols-2">
        <div className="min-w-0 @3xl:sticky @3xl:top-6">
          <Preview modern={false} onPick={null} unread />
          <LookBar theme={theme} />
        </div>

        <div className="flex min-w-0 flex-col gap-4 rounded-[var(--radius-lg)] border border-[var(--border-default)] bg-[var(--surface-raised)] p-4 [&>*:first-child]:border-t-0 [&>*:first-child]:pt-0">
          <Group title="Messages">
            <LineEditor
              event="message"
              label="Message line"
              format={message}
              onChange={(format) => write("message", format)}
            />
            {strays.length > 0 && (
              <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
                <Note>Other lines have the time somewhere else.</Note>
                <SecondaryButton onClick={matchTimes}>Match them to this</SecondaryButton>
              </div>
            )}
            <Control label="Around the nickname">
              <Segments
                label="Around the nickname"
                value={nickStyleOf(items)}
                options={NICK_STYLES}
                onChange={(style) => write("message", formatOf(withNickStyle(items, style)))}
              />
            </Control>
            <Control label="Nickname place">
              <Segments
                label="Nickname place"
                value={column === null ? "inline" : "column"}
                options={[
                  { id: "inline", name: "In the line" },
                  { id: "column", name: "In a column" },
                ]}
                onChange={(place) =>
                  change({
                    nick:
                      place === "inline"
                        ? "inline"
                        : (column ??
                          (base.nick === "inline"
                            ? { column: DEFAULT_COLUMN, separator: "│" }
                            : base.nick)),
                  })
                }
              />
            </Control>
            {column === null ? (
              <Control label="Long lines continue">
                <Segments
                  label="Long lines continue"
                  value={classic.wrap}
                  options={WRAPS}
                  onChange={(wrap) => change({ wrap })}
                />
              </Control>
            ) : (
              <>
                <div className="flex flex-col gap-1.5">
                  <div className="flex items-baseline justify-between text-[12px]">
                    <label htmlFor={widthId} className="text-[var(--text-secondary)]">
                      Column width
                    </label>
                    <output htmlFor={widthId} className="text-[var(--text-muted)]">
                      {column.column} characters
                    </output>
                  </div>
                  <input
                    id={widthId}
                    type="range"
                    min={NICK_COLUMN_MIN}
                    max={NICK_COLUMN_MAX}
                    value={column.column}
                    onChange={(event) =>
                      change({ nick: { ...column, column: event.target.valueAsNumber } })
                    }
                    className="w-full accent-[var(--accent)]"
                  />
                </div>
                <TextField
                  label="After the column"
                  value={column.separator}
                  hint={`Up to ${SEPARATOR_MAX} characters, or nothing. A nickname too long for the column is cut off.`}
                  onChange={(text) =>
                    change({ nick: { ...column, separator: [...text].slice(0, SEPARATOR_MAX).join("") } })
                  }
                />
              </>
            )}
          </Group>

          <Group title="Other lines">
            <ul className="flex flex-col">
              {EXAMPLES.map(({ event, fields }) => (
                <EventLine
                  key={event}
                  event={event}
                  fields={fields}
                  classic={classic}
                  open={open === event}
                  onToggle={() => setOpen(open === event ? null : event)}
                  onChange={(format) => write(event, format)}
                />
              ))}
            </ul>
          </Group>

          <Group title="Around the conversation">
            <Control label="Unread line">
              <Segments
                label="Unread line"
                value={classic.marker}
                options={MARKERS}
                onChange={(marker) => change({ marker })}
              />
            </Control>
            <Control label="In front of what you type">
              <LineEditor
                event="prompt"
                label="Prompt"
                format={formatText(classic.prompt ?? [])}
                onChange={(prompt) => change({ prompt })}
              />
            </Control>
            <CheckField
              label="Square brackets in the status bar"
              hint="The bar along the bottom of the window."
              checked={classic.brackets}
              onChange={(brackets) => change({ brackets })}
            />
          </Group>
        </div>
      </div>
    </div>
  );
}

/** One event: how it reads now, and its pieces once opened. */
function EventLine({
  event,
  fields,
  classic,
  open,
  onToggle,
  onChange,
}: {
  event: ClassicEvent;
  fields: Partial<Record<ClassicField, string>>;
  classic: ClassicTheme;
  open: boolean;
  onToggle: () => void;
  onChange: (format: string) => void;
}) {
  const clock = useAppStore((s) => s.presentation.clock);
  const [now] = useState(() => new Date().toISOString());
  const id = useId();
  const name = EVENT_NAMES[event];

  return (
    <li className="flex flex-col gap-2 border-t border-[var(--border-subtle)] py-2.5 first:border-t-0">
      <button
        type="button"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        onClick={onToggle}
        className="flex items-baseline justify-between text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
      >
        {name}
        <span aria-hidden>{open ? "−" : "+"}</span>
      </button>
      <div className="rounded-[var(--radius-sm)] bg-[var(--surface-base)] px-2 py-1.5 text-[12px] text-[var(--text-secondary)]">
        <ClassicLine
          classic={classic}
          segments={classic.formats[event]}
          fields={{ ...fields, time: formatClock(now, clock) ?? "" }}
          /* What these say is a message's body, which is what the timeline
             lines the rest up from. */
          body={event === "action" || event === "notice" ? fields.text : undefined}
        />
      </div>
      {open && (
        <div id={id} className="flex flex-col gap-2">
          <LineEditor
            event={event}
            label={`${name} line`}
            format={formatText(classic.formats[event])}
            onChange={onChange}
          />
          {event === "digest" && <Note>A long run of joins and parts folds into this one line.</Note>}
        </div>
      )}
    </li>
  );
}
