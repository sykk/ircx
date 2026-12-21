import { useId, useState } from "react";
import clsx from "clsx";
import { Group, Note, SecondaryButton } from "@/components/onboarding/fields";
import type { Overrides, Theme } from "@/lib/theme";
import { selectOverrides } from "@/lib/theme/session";
import { ACCENTS, accentTokens, type Accent } from "./accents";
import {
  AlignField,
  BracketsField,
  ClockEmphasisField,
  ClockFormatField,
  ClockPlaceField,
  CompactRunsField,
  CompactSidebarField,
  Control,
  DensityControl,
  IrcFormattingField,
  LayoutControl,
  MeasureField,
  MonoField,
  NickAtRailField,
  NickEveryLineField,
  ProseField,
  ScaleStepper,
  SpeakerColour,
  SpineField,
  TextSize,
  Timestamps,
} from "./lookFields";
import { PartPanel } from "./PartPanel";
import { partsFor, type PartId } from "./parts";

/** The parts of a classic line whose words and order the line builder sets. */
const WRITTEN: ReadonlySet<PartId> = new Set(["nick", "time", "message", "system"]);

/**
 * The controls beside the preview: the few that change a look the most, then
 * everything else behind Fine-tune. With a part of the preview picked, that
 * part's settings and colours stand in for all of them.
 *
 * Only what the theme in force answers to is offered. A classic theme writes
 * its lines from its own formats and reads none of the spine, layout, bracket
 * or width settings, and a control that changes nothing on the preview beside
 * it reads as broken.
 */
export function Controls({
  theme,
  themeId,
  overrides,
  part,
  onPart,
  onEditTokens,
  onEditLines,
}: {
  /** The theme in force, or null when the one named is not installed. */
  theme: Theme | null;
  themeId: string;
  overrides: Overrides;
  part: PartId | null;
  onPart: (part: PartId | null) => void;
  onEditTokens: () => void;
  onEditLines: () => void;
}) {
  const [tuning, setTuning] = useState(false);
  const tuningId = useId();
  const pickerId = useId();
  const modern = theme?.manifest.kind !== "classic";

  return (
    <div className="flex min-w-0 flex-col gap-4 rounded-[var(--radius-lg)] border border-[var(--border-default)] bg-[var(--surface-raised)] p-4">
      {theme !== null && (
        /* Clicking the preview needs a pointer; this is the same choice for a
           keyboard, and what says which part is being styled. It stays put
           when the controls under it change, so focus has somewhere to be. */
        <div className="flex flex-col gap-1.5">
          <label htmlFor={pickerId} className="text-[12px] text-[var(--text-secondary)]">
            Styling
          </label>
          <select
            id={pickerId}
            value={part ?? ""}
            onChange={(event) =>
              onPart(partsFor(modern).find(({ id }) => id === event.target.value)?.id ?? null)
            }
            className="h-8 w-full rounded-[var(--radius-sm)] border border-[var(--border-default)] bg-[var(--surface-base)] px-2 text-[13px] text-[var(--text-primary)]"
          >
            <option value="">The whole look</option>
            {partsFor(modern).map(({ id, name }) => (
              <option key={id} value={id}>
                {name}
              </option>
            ))}
          </select>
        </div>
      )}

      {theme !== null && part !== null ? (
        <>
          <PartPanel key={`${theme.id} ${part}`} theme={theme} part={part} />
          {!modern && WRITTEN.has(part) && (
            <SecondaryButton onClick={onEditLines}>Change how lines are written…</SecondaryButton>
          )}
          <SecondaryButton onClick={() => onPart(null)}>Back to the whole look</SecondaryButton>
        </>
      ) : (
        <>
          {modern && <LayoutControl />}
          <DensityControl />
          <TextSize />
          <AccentRow theme={theme} themeId={themeId} overrides={overrides} />
          <SpeakerColour modern={modern} />
          <Timestamps theme={theme} modern={modern} />

          <div className="flex flex-col gap-2 border-t border-[var(--border-subtle)] pt-4">
            {!modern && <SecondaryButton onClick={onEditLines}>Line builder…</SecondaryButton>}
            <SecondaryButton onClick={onEditTokens}>All colours…</SecondaryButton>
            <button
              type="button"
              aria-expanded={tuning}
              aria-controls={tuning ? tuningId : undefined}
              onClick={() => setTuning(!tuning)}
              className="flex h-8 items-center justify-center gap-1.5 rounded-[var(--radius-sm)] border border-[var(--border-default)] px-3 text-[12px] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
            >
              Fine-tune
              <span aria-hidden>{tuning ? "\u2212" : "+"}</span>
            </button>
          </div>

          {tuning && (
            <div id={tuningId} className="flex flex-col gap-4">
              <FineTune modern={modern} />
            </div>
          )}
        </>
      )}
    </div>
  );
}

/** Everything the controls above do not cover, or cover only in combination. */
function FineTune({ modern }: { modern: boolean }) {
  return (
    <>
      <Group title="Timestamps">
        <ClockFormatField />
        {/* Offered even with the clock off, where they change nothing: hiding
            them would move the controls below every time somebody tried Off. */}
        {modern && (
          <>
            <ClockPlaceField />
            <ClockEmphasisField />
          </>
        )}
      </Group>

      {modern && (
        <Group title="Layout">
          <AlignField />
          <MeasureField />
          <SpineField />
          <NickAtRailField />
          <NickEveryLineField />
          <CompactRunsField />
          <BracketsField />
        </Group>
      )}

      <Group title="Text">
        <ProseField />
        <MonoField />
        <IrcFormattingField />
      </Group>

      <Group title="Window">
        <ScaleStepper />
        <Note>Scales the whole window, the way a browser&rsquo;s zoom does.</Note>
        <CompactSidebarField />
      </Group>
    </>
  );
}

/**
 * The accent, as seven values. The way to any other is *All colours*, below.
 *
 * Written as an override on the theme in force rather than as a setting of its
 * own, because that is what an accent is: one of the theme's tokens, and the
 * record is keyed by theme so a blue chosen against dark surfaces does not
 * follow the reader onto the light ones.
 */
function AccentRow({
  theme,
  themeId,
  overrides,
}: {
  theme: Theme | null;
  themeId: string;
  overrides: Overrides;
}) {
  const inForce = (overrides[themeId]?.["--accent"] ?? theme?.tokens["--accent"] ?? "").toLowerCase();

  function choose(accent: Accent) {
    selectOverrides({
      ...overrides,
      [themeId]: {
        ...overrides[themeId],
        ...accentTokens(accent, theme?.manifest.appearance ?? "dark"),
      },
    });
  }

  return (
    <Control label="Accent">
      <div role="radiogroup" aria-label="Accent colour" className="flex flex-wrap gap-1.5">
        {ACCENTS.map((accent) => {
          const chosen = accent.base.toLowerCase() === inForce;
          return (
            <button
              key={accent.base}
              type="button"
              role="radio"
              aria-checked={chosen}
              aria-label={accent.name}
              title={accent.name}
              onClick={() => choose(accent)}
              style={{ background: accent.base }}
              /* One ring, drawn outside the swatch. Inside it would eat the
                 colour the swatch exists to show, and a second ring in the
                 accent would be the chosen colour marking itself. */
              className={clsx(
                "h-6 w-6 rounded-[var(--radius-sm)] border border-[var(--border-default)]",
                chosen && "outline outline-2 outline-offset-2 outline-[var(--text-primary)]",
              )}
            />
          );
        })}
      </div>
    </Control>
  );
}
