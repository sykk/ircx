import { useState, type ReactNode } from "react";
import clsx from "clsx";
import {
  Group,
  LinkButton,
  Note,
  SelectField,
  CheckField,
} from "@/components/onboarding/fields";
import {
  CLOCK_FORMATS,
  CLOCK_SIDES,
  CLOCK_EMPHASES,
  SPINE_COLORS,
  DENSITIES,
  MESSAGE_SIZES,
  MONO_FACES,
  PROSE_FACES,
  TIMELINE_ALIGNS,
  TIMELINE_MEASURES,
  ZOOM_LEVELS,
  themeableChoices,
  type ClockFormat,
  type ClockSide,
  type ClockEmphasis,
  type SpineColors,
  type DensityId,
  type MessageSize,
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
  adoptThemeLook,
  selectSidebarCompact,
  selectTypography,
} from "@/lib/theme/session";
import { useAppStore } from "@/store";
import { ACCENTS, accentTokens, type Accent } from "./accents";

/**
 * The controls beside the preview, split by what they change. A theme carries
 * its own layout and faces now, so the Style tab says whether the reader's own
 * settings are covering them, and offers the way back.
 */
export function AppearanceRail({
  theme,
  themeId,
  overrides,
  density,
  sidebarCompact,
  presentation,
  typography,
  onEditTokens,
  themesPanel,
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
  themesPanel: ReactNode;
}) {
  const [tab, setTab] = useState<"style" | "messages" | "text">("style");

  return (
    <div className="relative min-w-0 rounded-[var(--radius-lg)] border border-[var(--border-default)] bg-[var(--surface-raised)]">
      <span className="absolute top-7 right-full hidden h-px w-5 bg-[var(--accent)] @4xl:block" />
      <div role="tablist" aria-label="Appearance controls" className="grid grid-cols-3 border-b border-[var(--border-subtle)] px-2">
        <RailTab name="Style" selected={tab === "style"} onClick={() => setTab("style")} />
        <RailTab name="Messages" selected={tab === "messages"} onClick={() => setTab("messages")} />
        <RailTab name="Text & scale" selected={tab === "text"} onClick={() => setTab("text")} />
      </div>

      <div role="tabpanel" aria-label={tab === "style" ? "Style" : tab === "messages" ? "Messages" : "Text & scale"} className="flex flex-col gap-4 p-4">
        {tab === "style" && (
          <>
            {themesPanel}
            <ThemeLook theme={theme} />
            <AccentRow
              theme={theme}
              themeId={themeId}
              overrides={overrides}
              onCustom={onEditTokens}
            />
          </>
        )}

        {tab === "messages" && (
          <>
            <Group title="Density">
              <ChoiceList
                label="Density"
                value={density}
                options={DENSITIES.map(({ id, name }) => ({ id, name }))}
                onChange={selectDensity}
              />
              <Note>Controls how much room the conversation takes.</Note>
            </Group>

            <Group title="Timeline">
              <SelectField<ClockFormat>
                label="Timestamp"
                value={presentation.clock}
                options={CLOCK_FORMATS.map(({ id, name, example }) => ({
                  value: id,
                  label: example === null ? name : `${name} · ${example}`,
                }))}
                onChange={(clock) => selectPresentation({ clock })}
              />

              {/* Offered even with the clock off, where it changes nothing: hiding it
                  would move the controls under it every time somebody tried Off. */}
              <SelectField<ClockSide>
                label="Timestamp place"
                value={presentation.clockSide}
                options={CLOCK_SIDES.map(({ id, name }) => ({ value: id, label: name }))}
                onChange={(clockSide) => selectPresentation({ clockSide })}
              />

              <SelectField<ClockEmphasis>
                label="Timestamp emphasis"
                value={presentation.clockEmphasis}
                options={CLOCK_EMPHASES.map(({ id, name }) => ({ value: id, label: name }))}
                onChange={(clockEmphasis) => selectPresentation({ clockEmphasis })}
              />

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

              <SelectField<SpineColors>
                label="Spine colour"
                value={presentation.spineColors}
                options={SPINE_COLORS.map(({ id, name }) => ({ value: id, label: name }))}
                onChange={(spineColors) => selectPresentation({ spineColors })}
              />

              <CheckField
                label="Nickname on every line"
                hint="Each line states who said it and when, instead of the run stating it once above them."
                checked={presentation.nickEveryLine}
                onChange={(nickEveryLine) => selectPresentation({ nickEveryLine })}
              />

              <CheckField
                label="Nickname at the rail"
                hint="Right-aligned in a fixed column left of the spine, instead of on its own line above the run. A long name is cut off rather than given more room."
                checked={presentation.nickAtRail}
                onChange={(nickAtRail) => selectPresentation({ nickAtRail })}
              />

              <CheckField
                label="Compact single-message runs"
                hint="Puts the nickname and time in front of the message when a run has only one line."
                checked={presentation.compactSingletons}
                onChange={(compactSingletons) => selectPresentation({ compactSingletons })}
              />

              <CheckField
                label="Angle brackets around nicknames"
                hint="<alice> rather than alice, wherever the name is written, as clients that named every line wrote it."
                checked={presentation.nickBrackets}
                onChange={(nickBrackets) => selectPresentation({ nickBrackets })}
              />

              <CheckField
                label="Nickname colours"
                hint="Uses colour to make speakers faster to spot. Names still identify them when this is off."
                checked={presentation.nickColors}
                onChange={(nickColors) => selectPresentation({ nickColors })}
              />

              <CheckField
                label="IRC colours and emphasis"
                hint="Draws the colour and bold codes other clients send, in this theme's colours rather than mIRC's. Off prints the text without them."
                checked={presentation.ircFormatting}
                onChange={(ircFormatting) => selectPresentation({ ircFormatting })}
              />
            </Group>
          </>
        )}

        {tab === "text" && (
          <>
            <Group title="Type">
              <SelectField<MessageSize>
                label="Message text"
                value={presentation.messageSize}
                options={MESSAGE_SIZES.map(({ id, name }) => ({ value: id, label: name }))}
                onChange={(messageSize) => selectPresentation({ messageSize })}
              />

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
            </Group>

            <Group title="Window scale">
              <ScaleStepper zoom={typography.zoom} />
              <Note>Scales the whole window, the way a browser&rsquo;s zoom does.</Note>
            </Group>

            <Group title="Sidebar">
              <CheckField
                label="Compact sidebar"
                hint="Fits more networks and conversations without reducing text size."
                checked={sidebarCompact}
                onChange={selectSidebarCompact}
              />
            </Group>
          </>
        )}
      </div>
    </div>
  );
}

function RailTab({
  name,
  selected,
  onClick,
}: {
  name: string;
  selected: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      role="tab"
      aria-selected={selected}
      onClick={onClick}
      className={clsx(
        "border-b-2 px-1 py-3 text-[12px]",
        selected
          ? "border-[var(--accent)] text-[var(--accent)]"
          : "border-transparent text-[var(--text-muted)] hover:text-[var(--text-primary)]",
      )}
    >
      {name}
    </button>
  );
}

/**
 * Whether the theme's look is the one on screen. The count is of the reader's
 * settings a theme could have supplied — a choice that happens to match the
 * theme still counts, being a choice that will outlast it.
 */
function ThemeLook({ theme }: { theme: Theme | null }) {
  const layout = useAppStore((s) => Object.keys(themeableChoices(s.presentationChoices)).length);
  const faces = useAppStore(
    (s) => Number(s.typographyChoices.prose !== undefined) + Number(s.typographyChoices.mono !== undefined),
  );
  const name = theme?.manifest.name ?? "this theme";
  const covering = layout + faces;

  return (
    <Group title="Theme look">
      {covering === 0 ? (
        <Note>The timeline layout and faces follow {name}.</Note>
      ) : (
        <>
          <button
            type="button"
            onClick={adoptThemeLook}
            className="self-start rounded-[var(--radius-sm)] border border-[var(--border-default)] px-2 py-1.5 text-[13px] text-[var(--text-primary)] hover:bg-[var(--surface-hover)]"
          >
            Use {name}'s layout and faces
          </button>
          <Note>
            {covering === 1 ? "One of your settings covers" : `${covering} of your settings cover`} the
            theme's own. Text size, nick colours, mIRC formatting and scale stay yours either way.
          </Note>
        </>
      )}
    </Group>
  );
}

/**
 * The accent, as seven values and a way out to all of them.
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
  onCustom,
}: {
  theme: Theme | null;
  themeId: string;
  overrides: Overrides;
  onCustom: () => void;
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
    <Group title="Accent">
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
      {/* Where the accent that is not one of the seven lives, along with every
          other token: the editor is per-theme and this is a theme's token. */}
      <LinkButton onClick={onCustom}>Custom…</LinkButton>
    </Group>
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

/** One of a few named choices, each with a line saying who it is for. A
 * radiogroup because that is what it is: the options are exclusive and the
 * chosen one is a state the window is in. */
function ChoiceList<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: readonly { id: T; name: string }[];
  onChange: (value: T) => void;
}) {
  return (
    <div role="radiogroup" aria-label={label} className="grid grid-cols-3 overflow-hidden rounded-[var(--radius-sm)] border border-[var(--border-default)]">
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
              "border-r border-[var(--border-default)] px-2 py-2 text-center text-[12px] last:border-r-0 hover:bg-[var(--surface-hover)]",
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
