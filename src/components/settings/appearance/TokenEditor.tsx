import { Group, Note, SecondaryButton } from "@/components/onboarding/fields";
import { TOKEN_CATALOGUE, TOKEN_GROUPS, type Theme } from "@/lib/theme";
import { TokenField, useTokenEdits } from "./TokenField";

/**
 * One theme, token by token, with the value this person gave it.
 *
 * Every edit commits the moment it is made — there is no Apply button and no
 * draft held here — and that is a correctness requirement rather than a taste
 * for immediacy. `palette.toggle` is unconditional (src/hooks/useHotkeys.ts),
 * so Ctrl+K works with this sheet open: the command palette mounts, previews
 * themes as the selection moves, and its cleanup calls `applyTheme` on the way
 * out. Anything this component had painted out of its own state would be wiped
 * by that repaint and never come back. Routing every edit through the store and
 * src/lib/theme/apply.ts instead makes the palette's cleanup an idempotent
 * repaint of the same values.
 */
export function TokenEditor({ theme, onBack }: { theme: Theme; onBack: () => void }) {
  const editing = useTokenEdits(theme);
  const { edits, merged, resetAll } = editing;
  /* Only the tokens this theme defines: the classic ones are in the catalogue
   * for the themes that have them and mean nothing to the rest. */
  const tokensIn = (group: string) =>
    Object.entries(TOKEN_CATALOGUE).filter(
      ([token, spec]) => spec.group === group && token in theme.tokens,
    );
  const changed = Object.keys(edits).length;

  return (
    <div className="flex flex-col gap-4 p-6">
      <header className="flex items-start justify-between gap-4">
        <div className="flex min-w-0 flex-col gap-1">
          <h2 className="text-[15px] font-medium text-[var(--text-primary)]">
            {theme.manifest.name}
          </h2>
          <p className="text-[12px] text-[var(--text-secondary)]">
            {changed === 0
              ? "Every token as the theme's author set it."
              : `${changed} of the author's ${Object.keys(theme.tokens).length} tokens changed.`}
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {changed > 0 && (
            <SecondaryButton
              label={`Reset every token of ${theme.manifest.name}`}
              onClick={resetAll}
            >
              Reset all
            </SecondaryButton>
          )}
          <SecondaryButton onClick={onBack}>Back</SecondaryButton>
        </div>
      </header>

      {TOKEN_GROUPS.filter((group) => tokensIn(group).length > 0).map((group) => (
        <Group key={group} title={group}>
          {tokensIn(group).map(([token]) => (
            <TokenField key={token} token={token} editing={editing} showToken />
          ))}
          {group === "Timeline density" && (
            <Note>
              Compact and Read state these three themselves and win over an edit made
              here. Choose Comfortable to see one.
            </Note>
          )}
        </Group>
      ))}

      <Group title="As a theme.css">
        {/* Select and copy by hand. There is no clipboard plugin in
         * src-tauri/Cargo.toml and no capability granting one, and
         * navigator.clipboard under WebKitGTK on a custom scheme is not
         * dependable enough to hang a button on — a Copy button that silently
         * writes nothing is worse than no button. The window is
         * `user-select: none`, so the textarea carries `.selectable`
         * (src/styles/global.css) to be selectable at all. */}
        <Note>
          Every token, with the edits above merged in. Select it and copy it into a
          theme.css of your own.
        </Note>
        <textarea
          readOnly
          rows={12}
          spellCheck={false}
          aria-label={`${theme.manifest.name} as a theme.css`}
          value={themeCss(merged)}
          className="selectable w-full resize-y rounded-[var(--radius-sm)] border border-[var(--border-default)] bg-[var(--surface-base)] px-2.5 py-1.5 font-mono text-[12px] leading-6 text-[var(--text-primary)] outline-none"
        />
      </Group>
    </div>
  );
}

/** The merged tokens as a stylesheet. The order is the theme file's own, not
 * the catalogue's: merging an edit replaces a key in place, so what comes out
 * reads like the file it came from — surfaces first, measurements last —
 * rather than as an alphabetical list of everything. */
function themeCss(tokens: Record<string, string>): string {
  const body = Object.entries(tokens)
    .map(([name, value]) => `  ${name}: ${value};`)
    .join("\n");
  return `:root {\n${body}\n}\n`;
}
