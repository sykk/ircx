import { useId, useState, type ReactNode } from "react";
import clsx from "clsx";
import { CheckField, Group, Note, SecondaryButton, SelectField } from "@/components/onboarding/fields";
import {
  CLOCK_EMPHASES,
  CLOCK_FORMATS,
  CLOCK_SIDES,
  DENSITIES,
  MESSAGE_SIZES,
  MONO_FACES,
  PROSE_FACES,
  TIMELINE_ALIGNS,
  TIMELINE_MEASURES,
  ZOOM_LEVELS,
  type ClockEmphasis,
  type ClockFormat,
  type ClockSide,
  type DensityId,
  type Overrides,
  type Presentation,
  type Theme,
  type TimelineAlign,
  type TimelineMeasure,
  type Typography,
} from "@/lib/theme";
import {
  selectDensity,
  selectOverrides,
  selectPresentation,
  selectSidebarCompact,
  selectTypography,
} from "@/lib/theme/session";
import { ACCENTS, accentTokens, type Accent } from "./accents";

type LayoutId = "spine" | "column" | "lines";

/** The three ways a modern theme can set a name against what it said. Each is
 * three settings at once, because no one of them is a layout by itself. */
const LAYOUTS: readonly {
  id: LayoutId;
  name: string;
  sets: Pick<Presentation, "spine" | "nickAtRail" | "nickEveryLine">;
}[] = [
  { id: "spine", name: "Spine", sets: { spine: true, nickAtRail: false, nickEveryLine: false } },
  { id: "column", name: "Column", sets: { spine: true, nickAtRail: true, nickEveryLine: false } },
  { id: "lines", name: "Lines", sets: { spine: false, nickAtRail: false, nickEveryLine: true } },
];

/** The layout these settings amount to, or null for a mix made piece by piece
 * under Fine-tune. */
function layoutOf(presentation: Presentation): LayoutId | null {
  const match = LAYOUTS.find(
    ({ sets }) =>
      sets.spine === presentation.spine &&
      sets.nickAtRail === presentation.nickAtRail &&
      sets.nickEveryLine === presentation.nickEveryLine,
  );
  return match?.id ?? null;
}

/**
 * The controls beside the preview: the few that change a look the most, then
 * everything else behind Fine-tune.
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
  density,
  sidebarCompact,
  presentation,
  typography,
  onEditTokens,
}: {
  /** The theme in force, or null when the one named is not installed. */
  theme: Theme | null;
  themeId: string;
  overrides: Overrides;
  density: DensityId;
  sidebarCompact: boolean;
  presentation: Presentation;
  typography: Typography;
  onEditTokens: () => void;
}) {
  const [tuning, setTuning] = useState(false);
  const tuningId = useId();
  const modern = theme?.manifest.kind !== "classic";
  const layout = layoutOf(presentation);

  return (
    <div className="flex min-w-0 flex-col gap-4 rounded-[var(--radius-lg)] border border-[var(--border-default)] bg-[var(--surface-raised)] p-4">
      {modern && (
        <Control label="Layout">
          <Segments<LayoutId>
            label="Layout"
            value={layout}
            options={LAYOUTS}
            onChange={(id) => {
              const chosen = LAYOUTS.find((option) => option.id === id);
              if (chosen) selectPresentation(chosen.sets);
            }}
          />
          {layout === null && <Note>Your own mix, set under Fine-tune.</Note>}
        </Control>
      )}

      <Control label="Density">
        <Segments<DensityId>
          label="Density"
          value={density}
          options={DENSITIES}
          onChange={selectDensity}
        />
      </Control>

      <TextSize presentation={presentation} />
      <AccentRow theme={theme} themeId={themeId} overrides={overrides} />
      <SpeakerColour presentation={presentation} modern={modern} />
      <Timestamps theme={theme} presentation={presentation} modern={modern} />

      <div className="flex flex-col gap-2 border-t border-[var(--border-subtle)] pt-4">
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
          <FineTune
            modern={modern}
            presentation={presentation}
            typography={typography}
            sidebarCompact={sidebarCompact}
          />
        </div>
      )}
    </div>
  );
}

/** Everything the controls above do not cover, or cover only in combination. */
function FineTune({
  modern,
  presentation,
  typography,
  sidebarCompact,
}: {
  modern: boolean;
  presentation: Presentation;
  typography: Typography;
  sidebarCompact: boolean;
}) {
  return (
    <>
      <Group title="Timestamps">
        <SelectField<ClockFormat>
          label="Format"
          value={presentation.clock}
          options={CLOCK_FORMATS.map(({ id, name, example }) => ({
            value: id,
            label: example === null ? name : `${name} · ${example}`,
          }))}
          onChange={(clock) => selectPresentation({ clock })}
        />
        {modern && (
          <>
            {/* Offered even with the clock off, where they change nothing: hiding
                them would move the controls below every time somebody tried Off. */}
            <SelectField<ClockSide>
              label="Place"
              value={presentation.clockSide}
              options={CLOCK_SIDES.map(({ id, name }) => ({ value: id, label: name }))}
              onChange={(clockSide) => selectPresentation({ clockSide })}
            />
            <SelectField<ClockEmphasis>
              label="Emphasis"
              value={presentation.clockEmphasis}
              options={CLOCK_EMPHASES.map(({ id, name }) => ({ value: id, label: name }))}
              onChange={(clockEmphasis) => selectPresentation({ clockEmphasis })}
            />
          </>
        )}
      </Group>

      {modern && (
        <Group title="Layout">
          <SelectField<TimelineAlign>
            label="Conversation position"
            value={presentation.align}
            options={TIMELINE_ALIGNS.map(({ id, name }) => ({ value: id, label: name }))}
            onChange={(align) => selectPresentation({ align })}
          />
          <SelectField<TimelineMeasure>
            label="Line width"
            value={presentation.measure}
            options={TIMELINE_MEASURES.map(({ id, name }) => ({ value: id, label: name }))}
            onChange={(measure) => selectPresentation({ measure })}
          />
          <CheckField
            label="Spine"
            hint="The rule at the rail. Its colour names the conversation a run belongs to, which nothing else on the row says."
            checked={presentation.spine}
            onChange={(spine) => selectPresentation({ spine })}
          />
          <CheckField
            label="Nickname at the rail"
            hint="Right-aligned in a fixed column left of the spine. A long name is cut off rather than given more room."
            checked={presentation.nickAtRail}
            onChange={(nickAtRail) => selectPresentation({ nickAtRail })}
          />
          <CheckField
            label="Nickname on every line"
            hint="Each line states who said it and when, instead of the run stating it once above them."
            checked={presentation.nickEveryLine}
            onChange={(nickEveryLine) => selectPresentation({ nickEveryLine })}
          />
          <CheckField
            label="Compact single-message runs"
            hint="Puts the nickname and time in front of the message when a run has only one line."
            checked={presentation.compactSingletons}
            onChange={(compactSingletons) => selectPresentation({ compactSingletons })}
          />
          <CheckField
            label="Angle brackets around nicknames"
            hint="<alice> rather than alice, wherever the name is written."
            checked={presentation.nickBrackets}
            onChange={(nickBrackets) => selectPresentation({ nickBrackets })}
          />
        </Group>
      )}

      <Group title="Text">
        <SelectField
          label="Prose"
          value={typography.prose}
          options={PROSE_FACES.map((face) => ({ value: face.id, label: face.name }))}
          onChange={(prose) => selectTypography({ prose })}
        />
        <SelectField
          label="Identifiers and code"
          value={typography.mono}
          options={MONO_FACES.map((face) => ({ value: face.id, label: face.name }))}
          onChange={(mono) => selectTypography({ mono })}
        />
        <CheckField
          label="IRC colours and emphasis"
          hint="Draws the colour and bold codes other clients send, in this theme's colours rather than mIRC's. Off prints the text without them."
          checked={presentation.ircFormatting}
          onChange={(ircFormatting) => selectPresentation({ ircFormatting })}
        />
      </Group>

      <Group title="Window">
        <ScaleStepper zoom={typography.zoom} />
        <Note>Scales the whole window, the way a browser&rsquo;s zoom does.</Note>
        <CheckField
          label="Compact sidebar"
          hint="Fits more networks and conversations without reducing text size."
          checked={sidebarCompact}
          onChange={selectSidebarCompact}
        />
      </Group>
    </>
  );
}

function TextSize({ presentation }: { presentation: Presentation }) {
  const id = useId();
  const at = MESSAGE_SIZES.findIndex((size) => size.id === presentation.messageSize);
  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex items-baseline justify-between text-[12px]">
        <label htmlFor={id} className="text-[var(--text-secondary)]">
          Text size
        </label>
        <output htmlFor={id} className="text-[var(--text-muted)]">
          {presentation.messageSize}
        </output>
      </div>
      <input
        id={id}
        type="range"
        min={0}
        max={MESSAGE_SIZES.length - 1}
        step={1}
        value={at}
        aria-valuetext={presentation.messageSize}
        onChange={(event) => {
          const size = MESSAGE_SIZES[event.target.valueAsNumber];
          if (size) selectPresentation({ messageSize: size.id });
        }}
        className="w-full accent-[var(--accent)]"
      />
    </div>
  );
}

type SpeakerColourId = "conversations" | "speakers" | "coloured" | "plain";

/**
 * Whether people are told apart by colour, and whether the spine joins in.
 *
 * Two settings under one question. Without a spine, which is every classic
 * theme, only the first of them draws anything, and the choice is two wide.
 */
function SpeakerColour({ presentation, modern }: { presentation: Presentation; modern: boolean }) {
  const spine = modern && presentation.spine;
  const options: { id: SpeakerColourId; name: string }[] = spine
    ? [
        { id: "conversations", name: "Calm" },
        { id: "speakers", name: "Every speaker" },
        { id: "plain", name: "Plain" },
      ]
    : [
        { id: "coloured", name: "Coloured" },
        { id: "plain", name: "Plain" },
      ];
  const value: SpeakerColourId = !presentation.nickColors
    ? "plain"
    : !spine
      ? "coloured"
      : presentation.spineColors === "speakers"
        ? "speakers"
        : "conversations";
  const label = spine ? "Nickname and spine colour" : "Nickname colour";

  function choose(id: SpeakerColourId) {
    if (id === "plain") selectPresentation({ nickColors: false });
    else if (id === "coloured") selectPresentation({ nickColors: true });
    else
      selectPresentation({
        nickColors: true,
        spineColors: id === "speakers" ? "speakers" : "groups",
      });
  }

  return (
    <Control label={label}>
      <Segments label={label} value={value} options={options} onChange={choose} />
      {value === "conversations" && <Note>The spine is coloured only inside a conversation.</Note>}
    </Control>
  );
}

type TimestampId = "left" | "right" | "on" | "off";

/** Where the time goes, or that it goes nowhere. A classic theme's format has
 * already placed it, so there the choice is only whether it is written. */
function Timestamps({
  theme,
  presentation,
  modern,
}: {
  theme: Theme | null;
  presentation: Presentation;
  modern: boolean;
}) {
  const options: { id: TimestampId; name: string }[] = modern
    ? [
        { id: "left", name: "Before name" },
        { id: "right", name: "After name" },
        { id: "off", name: "Off" },
      ]
    : [
        { id: "on", name: "On" },
        { id: "off", name: "Off" },
      ];
  const { clock, clockSide } = presentation;
  const value: TimestampId | null =
    clock === "off" ? "off" : !modern ? "on" : clockSide === "before-spine" ? null : clockSide;

  function choose(id: TimestampId) {
    if (id === "off") {
      selectPresentation({ clock: "off" });
      return;
    }
    /* Coming back from Off needs a format, and Off replaced the one there was:
     * the theme's own, unless the theme is what turned it off. */
    const own = theme?.manifest.timeline.clock ?? "24h";
    const format = clock !== "off" ? {} : { clock: own === "off" ? ("24h" as const) : own };
    selectPresentation(id === "on" ? format : { ...format, clockSide: id });
  }

  return (
    <Control label="Timestamps">
      <Segments label="Timestamps" value={value} options={options} onChange={choose} />
      {value === null && <Note>Before the spine, set under Fine-tune.</Note>}
    </Control>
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

/** The window scale, stepped through `ZOOM_LEVELS`. A scale the list does not
 * hold — one left by an older build — reads as the nearest step below, so the
 * buttons still lead somewhere rather than both going dead. */
function ScaleStepper({ zoom }: { zoom: number }) {
  const at = Math.max(
    0,
    ZOOM_LEVELS.findLastIndex((level) => level <= zoom),
  );

  function step(by: number) {
    const next = ZOOM_LEVELS[at + by];
    if (next !== undefined) selectTypography({ zoom: next });
  }

  return (
    <div className="flex items-center gap-1">
      <StepButton label="Smaller" disabled={at === 0} onClick={() => step(-1)}>
        &minus;
      </StepButton>
      {/* `output` rather than a span: it is a value the two buttons compute,
          and a screen reader is told so when it changes. */}
      <output className="min-w-[4rem] text-center text-[13px] text-[var(--text-primary)]">
        {Math.round((ZOOM_LEVELS[at] ?? 1) * 100)}%
      </output>
      <StepButton
        label="Larger"
        disabled={at === ZOOM_LEVELS.length - 1}
        onClick={() => step(1)}
      >
        +
      </StepButton>
    </div>
  );
}

function StepButton({
  label,
  disabled,
  onClick,
  children,
}: {
  label: string;
  disabled: boolean;
  onClick: () => void;
  children: string;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      disabled={disabled}
      onClick={onClick}
      className="h-7 w-7 rounded-[var(--radius-sm)] border border-[var(--border-default)] text-[13px] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)] disabled:opacity-[var(--disabled-opacity)]"
    >
      {children}
    </button>
  );
}

function Control({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1.5">
      <h3 className="text-[12px] text-[var(--text-secondary)]">{label}</h3>
      {children}
    </div>
  );
}

/** A few named choices of equal standing. A radiogroup because the options are
 * exclusive and the chosen one is a state the window is in; `null` is a state
 * none of them describes. */
function Segments<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T | null;
  options: readonly { id: T; name: string }[];
  onChange: (value: T) => void;
}) {
  return (
    <div
      role="radiogroup"
      aria-label={label}
      /* Each as wide as its words need, sharing what is left: equal thirds cut
         the longest one off in a monospace face. */
      className="flex overflow-hidden rounded-[var(--radius-sm)] border border-[var(--border-default)]"
    >
      {options.map((option) => {
        const chosen = option.id === value;
        return (
          <button
            key={option.id}
            type="button"
            role="radio"
            aria-checked={chosen}
            onClick={() => onChange(option.id)}
            className={clsx(
              "flex-auto border-r border-[var(--border-default)] px-1 py-1.5 text-center whitespace-nowrap text-[12px] last:border-r-0 hover:bg-[var(--surface-hover)]",
              chosen ? "bg-[var(--accent-muted)] text-[var(--accent)]" : "text-[var(--text-secondary)]",
            )}
          >
            {option.name}
          </button>
        );
      })}
    </div>
  );
}
