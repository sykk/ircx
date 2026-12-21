import { useState } from "react";
import { Note, PrimaryButton, SecondaryButton, TextField } from "@/components/onboarding/fields";
import { reasonOr } from "@/lib/ipc";
import { lookChanges, type Theme } from "@/lib/theme";
import { revertLook, saveThemeAs } from "@/lib/theme/session";
import { useAppStore } from "@/store";

/** How many changes are named before the rest are counted. */
const NAMED = 3;

/**
 * What the reader has changed about the theme in force, and the two things to
 * do about it: put the theme back, or keep the result as a theme of their own.
 *
 * Always present, so that the preview above it does not move when the first
 * change is made.
 */
export function LookBar({ theme }: { theme: Theme }) {
  const edits = useAppStore((s) => s.overrides[theme.id]);
  const lines = useAppStore((s) => s.classicEdits[theme.id]);
  const choices = useAppStore((s) => s.presentationChoices);
  const typography = useAppStore((s) => s.typographyChoices);
  const density = useAppStore((s) => s.density);
  const changes = lookChanges(theme, {
    edits: edits ?? {},
    lines: lines ?? {},
    choices,
    typography,
    density,
  });

  const [name, setName] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  async function save(wanted: string) {
    setProblem(null);
    setSaving(true);
    try {
      await saveThemeAs(wanted);
      setName(null);
    } catch (reason) {
      setProblem(reasonOr(reason, "That theme could not be saved."));
    }
    setSaving(false);
  }

  const { name: themeName } = theme.manifest;
  const named = changes.slice(0, NAMED).join(", ");
  const rest = changes.length - NAMED;

  return (
    <section
      aria-label="Your changes to this theme"
      className="mt-3 flex flex-col gap-3 rounded-[var(--radius-lg)] border border-[var(--border-default)] bg-[var(--surface-raised)] px-4 py-3"
    >
      {name !== null && changes.length > 0 ? (
        <form
          className="flex flex-col gap-3"
          onSubmit={(event) => {
            event.preventDefault();
            if (!saving) void save(name);
          }}
        >
          <TextField
            label="Name of your theme"
            value={name}
            onChange={setName}
            error={problem}
            hint={`${themeName} goes back to how it shipped. Text size, nickname colours, IRC formatting and scale stay your settings in every theme.`}
            autoFocus
          />
          <div className="flex gap-2">
            <PrimaryButton disabled={saving || name.trim() === ""}>
              {saving ? "Saving" : "Save theme"}
            </PrimaryButton>
            <SecondaryButton
              disabled={saving}
              onClick={() => {
                setProblem(null);
                setName(null);
              }}
            >
              Cancel
            </SecondaryButton>
          </div>
        </form>
      ) : changes.length === 0 ? (
        <Note>{themeName}, as its author set it. Change anything and you can save it as your own theme.</Note>
      ) : (
        <div className="flex flex-col gap-2.5">
          <p className="text-[12px] text-[var(--text-secondary)]">
            <span className="text-[var(--text-primary)]">
              {changes.length === 1 ? "1 change" : `${changes.length} changes`} from {themeName}:
            </span>{" "}
            {named}
            {rest > 0 && ` and ${rest} more`}
          </p>
          <div className="flex gap-2">
            <PrimaryButton type="button" onClick={() => setName(`My ${themeName}`)}>
              Save as new theme…
            </PrimaryButton>
            <SecondaryButton label={`Revert to ${themeName}`} onClick={revertLook}>
              Revert
            </SecondaryButton>
          </div>
        </div>
      )}
    </section>
  );
}
