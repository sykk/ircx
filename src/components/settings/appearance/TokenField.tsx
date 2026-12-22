import { useState, type ReactNode } from "react";
import { SecondaryButton, SelectField, TextField } from "@/components/onboarding/fields";
import {
  AA_BODY,
  contrast,
  COOL_MAX,
  COOL_MIN,
  hue,
  SURFACES,
  toHex,
  TOKEN_CATALOGUE,
  tokenProblem,
  type Theme,
  type TokenSpec,
} from "@/lib/theme";
import { selectOverrides } from "@/lib/theme/session";
import { useAppStore } from "@/store";

/** One theme's edits, and the two ways to change them. */
export function useTokenEdits(theme: Theme) {
  const overrides = useAppStore((s) => s.overrides);

  /* The one thing held locally, and it is not a value: a refused value is never
   * committed, so there is nowhere else for its sentence to live. */
  const [refused, setRefused] = useState<{ token: string; problem: string } | null>(null);

  const edits = overrides[theme.id] ?? {};
  /* What the window is actually painting for this theme, which is what the
   * warnings have to be argued against. */
  const merged: Record<string, string> = { ...theme.tokens, ...edits };

  /* The gates in src/lib/theme/overrides.ts run when the record is read back at
   * the next launch, which is too late for a value typed now. */
  function change(token: string, value: string) {
    const problem = tokenProblem(token, value);
    if (problem !== null) {
      setRefused({ token, problem });
      return;
    }
    setRefused(null);
    selectOverrides({ ...overrides, [theme.id]: { ...edits, [token]: value } });
  }

  /* Deleting the key, never writing "". */
  function reset(token: string) {
    const rest = { ...edits };
    delete rest[token];
    setRefused(null);
    selectOverrides({ ...overrides, [theme.id]: rest });
  }

  function resetAll() {
    setRefused(null);
    selectOverrides({ ...overrides, [theme.id]: {} });
  }

  return { edits, merged, refused, change, reset, resetAll };
}

type TokenEdits = ReturnType<typeof useTokenEdits>;

/** One token under its plain name. */
export function TokenField({
  token,
  editing,
  showToken = false,
  usedBy,
}: {
  token: string;
  editing: TokenEdits;
  showToken?: boolean;
  /** Whose colour this is in the sample, for a palette entry that is only a
   * number otherwise. */
  usedBy?: string | undefined;
}) {
  const { edits, merged, refused, change, reset } = editing;
  const spec = TOKEN_CATALOGUE[token];
  if (spec === undefined) return null;
  const value = merged[token] ?? "";
  return (
    <Field
      token={token}
      spec={spec}
      showToken={showToken}
      usedBy={usedBy}
      value={value}
      overridden={token in edits}
      refused={refused?.token === token ? refused.problem : null}
      warnings={warningsFor(token, value, merged)}
      onChange={(next) => change(token, next)}
      onReset={() => reset(token)}
    />
  );
}

function plainName(token: string): string {
  return (TOKEN_CATALOGUE[token]?.name ?? token).toLowerCase();
}

function Field({
  token,
  spec,
  showToken,
  usedBy,
  value,
  overridden,
  refused,
  warnings,
  onChange,
  onReset,
}: {
  token: string;
  spec: TokenSpec;
  showToken: boolean;
  usedBy: string | undefined;
  value: string;
  overridden: boolean;
  refused: string | null;
  warnings: readonly string[];
  onChange: (value: string) => void;
  onReset: () => void;
}) {
  /* A refusal is the field's own error and takes the field's error styling. */
  const note: ReactNode =
    warnings.length === 0 && !showToken && usedBy === undefined ? undefined : (
      <>
        {showToken && <span className="font-mono text-[var(--text-faint)]">{token}</span>}
        {usedBy !== undefined && <span className="block">{usedBy}</span>}
        {warnings.map((warning) => (
          <span key={warning} className="block text-[var(--warning)]">
            {warning}
          </span>
        ))}
      </>
    );

  return (
    <div className="flex items-start gap-2">
      {spec.kind === "color" && (
        /* `<input type="color">` holds six digits and nothing else, so an
         * eight-digit hex shows here without its alpha and anything the picker
         * cannot represent. */
        <input
          type="color"
          aria-label={`Pick ${spec.name}`}
          value={toHex(value) ?? "#000000"}
          onChange={(event) => onChange(event.target.value)}
          className="mt-[22px] h-8 w-8 shrink-0 rounded-[var(--radius-sm)] border border-[var(--border-default)] bg-[var(--surface-base)]"
        />
      )}
      {/* On one line, so the swatch and Reset stay level with the field. A long
          name runs over the space above Reset, which is empty. */}
      <div className="min-w-0 flex-1 [&_label]:whitespace-nowrap">
        {spec.kind === "keyword" ? (
          <SelectField
            label={spec.name}
            value={value}
            options={(spec.options ?? []).map((option) => ({ value: option, label: option }))}
            onChange={onChange}
            hint={note}
          />
        ) : (
          <TextField
            label={spec.name}
            value={value}
            onChange={onChange}
            error={refused}
            hint={note}
          />
        )}
      </div>
      {overridden && (
        <span className="mt-[22px] shrink-0">
          <SecondaryButton label={`Reset ${spec.name}`} onClick={onReset}>
            Reset
          </SecondaryButton>
        </span>
      )}
    </div>
  );
}

/** The colours a nickname must stay clear of, because each one already means
 * something: three connection states and the three status colours. */
const RESERVED = [
  "--state-connected",
  "--state-connecting",
  "--state-error",
  "--danger",
  "--success",
  "--warning",
];

/** A length or a bare ratio, as src/styles/tokens.test.ts requires of every
 * `--timeline-` token. */
const MEASURE = /^\d+(\.\d+)?(px|rem|em|ch)?$/;

/** What is wrong with a value, said rather than enforced. */
function warningsFor(
  token: string,
  value: string,
  merged: Record<string, string>,
): string[] {
  const kind = TOKEN_CATALOGUE[token]?.kind;
  if (kind === "color" && !CSS.supports("color", value)) {
    return ["Not a colour, so nothing is drawn in it. Write one like #8ab4f8."];
  }
  if (kind === "length" && !CSS.supports("width", value)) {
    return ["Not a size, so it changes nothing. Write one like 12px."];
  }
  if (token.startsWith("--timeline-")) {
    return MEASURE.test(value.trim())
      ? []
      : [
          "Not a measure. A length like 12px or a bare ratio like 1.55 — anything else collapses the column instead of restyling it.",
        ];
  }
  if (!token.startsWith("--nick-")) return [];

  const nick = toHex(value);
  if (nick === null) return [];

  const found: string[] = [];

  for (const surface of SURFACES) {
    const behind = toHex(merged[`--${surface}`] ?? "");
    if (behind === null) continue;
    const ratio = contrast(nick, behind);
    if (ratio < AA_BODY) {
      found.push(
        `Reads at ${ratio.toFixed(1)}:1 on the ${plainName(`--${surface}`)}. A nickname is body text and wants ${AA_BODY}:1.`,
      );
    }
  }

  const nickHue = hue(nick);
  if (nickHue < COOL_MIN || nickHue > COOL_MAX) {
    found.push(
      `Hue ${Math.round(nickHue)}° is outside the ${COOL_MIN}–${COOL_MAX}° band the nick palette keeps to, which is what holds it clear of the colours that mean something.`,
    );
  }

  for (const name of RESERVED) {
    const reserved = toHex(merged[name] ?? "");
    if (reserved === null) continue;
    const apart = Math.abs(nickHue - hue(reserved));
    if (Math.min(apart, 360 - apart) <= 20) {
      found.push(
        `Within 20° of the ${plainName(name)} colour. A nickname wearing the colour that means an error is a lie the reader cannot see.`,
      );
    }
  }

  return found;
}
