import type { CSSProperties } from "react";
import clsx from "clsx";
import { Icon } from "@/components/common/Icon";
import { BUILT_IN_SOURCES, type Overrides, type Theme } from "@/lib/theme";
import { selectTheme } from "@/lib/theme/session";

/** The ground a theme is built on, the colour it points with, and its text:
 * enough to tell two dark themes apart in a list. */
const CHIPS: readonly string[] = ["--surface-base", "--accent", "--text-primary"];

const BUILT_IN = new Set(BUILT_IN_SOURCES.map((source) => source.id));

/**
 * Every theme that loaded, the ones that ship apart from the ones that were
 * added.
 *
 * A list and not a row of samples: the preview beside it is the theme in force
 * drawn in full, so a small picture of each one says less than choosing it.
 */
export function ThemeList({
  themes,
  themeId,
  overrides,
}: {
  themes: readonly Theme[];
  themeId: string;
  overrides: Overrides;
}) {
  const groups = [
    { title: "Built in", themes: themes.filter((theme) => BUILT_IN.has(theme.id)) },
    { title: "Added", themes: themes.filter((theme) => !BUILT_IN.has(theme.id)) },
  ].filter((group) => group.themes.length > 0);

  return (
    <>
      {groups.map((group) => (
        <section key={group.title} className="flex flex-col gap-1.5">
          <h3 className="px-2 text-[10px] font-semibold tracking-[0.09em] text-[var(--text-muted)] uppercase">
            {group.title}
          </h3>
          <ul className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-0.5">
            {group.themes.map((theme) => (
              <li key={theme.id}>
                <ThemeRow
                  theme={theme}
                  edits={overrides[theme.id]}
                  chosen={theme.id === themeId}
                />
              </li>
            ))}
          </ul>
        </section>
      ))}
    </>
  );
}

/** One theme. The chips are painted by putting its tokens on their own box as
 * inline custom properties, with the reader's edits over them, so they show
 * the theme as this person has it while the row keeps the theme in force. */
function ThemeRow({
  theme,
  edits,
  chosen,
}: {
  theme: Theme;
  edits: Record<string, string> | undefined;
  chosen: boolean;
}) {
  const { name, author, version, kind } = theme.manifest;
  return (
    <button
      type="button"
      aria-pressed={chosen}
      title={`${name} ${version} · ${author}`}
      onClick={() => selectTheme(theme.id)}
      className={clsx(
        "flex w-full items-center gap-2.5 rounded-[var(--radius-md)] px-2 py-1.5 text-left",
        chosen ? "bg-[var(--surface-active)]" : "hover:bg-[var(--surface-hover)]",
      )}
    >
      <span
        aria-hidden
        style={{ ...theme.tokens, ...edits } as CSSProperties}
        className="flex shrink-0 overflow-hidden rounded-[var(--radius-sm)] border border-[var(--border-strong)]"
      >
        {CHIPS.map((token) => (
          <span key={token} className="h-6 w-2" style={{ background: `var(${token})` }} />
        ))}
      </span>
      <span className="flex min-w-0 flex-1 flex-col">
        <span className="truncate text-[13px] text-[var(--text-primary)]">{name}</span>
        <span className="text-[11px] text-[var(--text-muted)]">{kind}</span>
      </span>
      {chosen && (
        <span aria-hidden className="shrink-0 text-[var(--accent)]">
          <Icon name="check" size={12} />
        </span>
      )}
    </button>
  );
}
