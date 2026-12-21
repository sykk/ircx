import { useId, type ReactNode } from "react";
import clsx from "clsx";
import { CheckField, Note, SelectField } from "@/components/onboarding/fields";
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
  type Presentation,
  type Theme,
  type TimelineAlign,
  type TimelineMeasure,
} from "@/lib/theme";
import { selectDensity, selectPresentation, selectSidebarCompact, selectTypography } from "@/lib/theme/session";
import { useAppStore } from "@/store";

/* The settings of the Appearance page, one component each. A setting is
 * offered in more than one place (the main controls, Fine-tune and the panel
 * for the part it changes), and one component is what keeps its name, its
 * choices and what it writes the same in all of them. */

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

export function LayoutControl() {
  const layout = layoutOf(useAppStore((s) => s.presentation));
  return (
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
  );
}

export function DensityControl() {
  const density = useAppStore((s) => s.density);
  return (
    <Control label="Density">
      <Segments<DensityId>
        label="Density"
        value={density}
        options={DENSITIES}
        onChange={selectDensity}
      />
    </Control>
  );
}

export function CompactSidebarField() {
  const compact = useAppStore((s) => s.sidebarCompact);
  return (
    <CheckField
      label="Compact sidebar"
      hint="Fits more networks and conversations without reducing text size."
      checked={compact}
      onChange={selectSidebarCompact}
    />
  );
}

export function ClockFormatField() {
  const presentation = useAppStore((s) => s.presentation);
  return (
    <SelectField<ClockFormat>
      label="Format"
      value={presentation.clock}
      options={CLOCK_FORMATS.map(({ id, name, example }) => ({
        value: id,
        label: example === null ? name : `${name} · ${example}`,
      }))}
      onChange={(clock) => selectPresentation({ clock })}
    />
  );
}

export function ClockPlaceField() {
  const presentation = useAppStore((s) => s.presentation);
  return (
    <SelectField<ClockSide>
      label="Place"
      value={presentation.clockSide}
      options={CLOCK_SIDES.map(({ id, name }) => ({ value: id, label: name }))}
      onChange={(clockSide) => selectPresentation({ clockSide })}
    />
  );
}

export function ClockEmphasisField() {
  const presentation = useAppStore((s) => s.presentation);
  return (
    <SelectField<ClockEmphasis>
      label="Emphasis"
      value={presentation.clockEmphasis}
      options={CLOCK_EMPHASES.map(({ id, name }) => ({ value: id, label: name }))}
      onChange={(clockEmphasis) => selectPresentation({ clockEmphasis })}
    />
  );
}

export function AlignField() {
  const presentation = useAppStore((s) => s.presentation);
  return (
    <SelectField<TimelineAlign>
      label="Conversation position"
      value={presentation.align}
      options={TIMELINE_ALIGNS.map(({ id, name }) => ({ value: id, label: name }))}
      onChange={(align) => selectPresentation({ align })}
    />
  );
}

export function MeasureField() {
  const presentation = useAppStore((s) => s.presentation);
  return (
    <SelectField<TimelineMeasure>
      label="Line width"
      value={presentation.measure}
      options={TIMELINE_MEASURES.map(({ id, name }) => ({ value: id, label: name }))}
      onChange={(measure) => selectPresentation({ measure })}
    />
  );
}

export function SpineField() {
  const presentation = useAppStore((s) => s.presentation);
  return (
    <CheckField
      label="Spine"
      hint="The rule at the rail. Its colour names the conversation a run belongs to, which nothing else on the row says."
      checked={presentation.spine}
      onChange={(spine) => selectPresentation({ spine })}
    />
  );
}

export function NickAtRailField() {
  const presentation = useAppStore((s) => s.presentation);
  return (
    <CheckField
      label="Nickname at the rail"
      hint="Right-aligned in a fixed column left of the spine. A long name is cut off rather than given more room."
      checked={presentation.nickAtRail}
      onChange={(nickAtRail) => selectPresentation({ nickAtRail })}
    />
  );
}

export function NickEveryLineField() {
  const presentation = useAppStore((s) => s.presentation);
  return (
    <CheckField
      label="Nickname on every line"
      hint="Each line states who said it and when, instead of the run stating it once above them."
      checked={presentation.nickEveryLine}
      onChange={(nickEveryLine) => selectPresentation({ nickEveryLine })}
    />
  );
}

export function CompactRunsField() {
  const presentation = useAppStore((s) => s.presentation);
  return (
    <CheckField
      label="Compact single-message runs"
      hint="Puts the nickname and time in front of the message when a run has only one line."
      checked={presentation.compactSingletons}
      onChange={(compactSingletons) => selectPresentation({ compactSingletons })}
    />
  );
}

export function BracketsField() {
  const presentation = useAppStore((s) => s.presentation);
  return (
    <CheckField
      label="Angle brackets around nicknames"
      hint="<alice> rather than alice, wherever the name is written."
      checked={presentation.nickBrackets}
      onChange={(nickBrackets) => selectPresentation({ nickBrackets })}
    />
  );
}

export function ProseField() {
  const typography = useAppStore((s) => s.typography);
  return (
    <SelectField
      label="Prose"
      value={typography.prose}
      options={PROSE_FACES.map((face) => ({ value: face.id, label: face.name }))}
      onChange={(prose) => selectTypography({ prose })}
    />
  );
}

export function MonoField() {
  const typography = useAppStore((s) => s.typography);
  return (
    <SelectField
      label="Identifiers and code"
      value={typography.mono}
      options={MONO_FACES.map((face) => ({ value: face.id, label: face.name }))}
      onChange={(mono) => selectTypography({ mono })}
    />
  );
}

export function IrcFormattingField() {
  const presentation = useAppStore((s) => s.presentation);
  return (
    <CheckField
      label="IRC colours and emphasis"
      hint="Draws the colour and bold codes other clients send, in this theme's colours rather than mIRC's. Off prints the text without them."
      checked={presentation.ircFormatting}
      onChange={(ircFormatting) => selectPresentation({ ircFormatting })}
    />
  );
}

export function TextSize() {
  const presentation = useAppStore((s) => s.presentation);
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
export function SpeakerColour({ modern }: { modern: boolean }) {
  const presentation = useAppStore((s) => s.presentation);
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
export function Timestamps({ theme, modern }: { theme: Theme | null; modern: boolean }) {
  const presentation = useAppStore((s) => s.presentation);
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

/** The window scale, stepped through `ZOOM_LEVELS`. A scale the list does not
 * hold — one left by an older build — reads as the nearest step below, so the
 * buttons still lead somewhere rather than both going dead. */
export function ScaleStepper() {
  const zoom = useAppStore((s) => s.typography.zoom);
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

export function Control({ label, children }: { label: string; children: ReactNode }) {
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
export function Segments<T extends string>({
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
