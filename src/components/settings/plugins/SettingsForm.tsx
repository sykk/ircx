import { useState } from "react";
import { useAnnounce } from "@/hooks/useAnnounce";
import {
  CheckField,
  Note,
  PrimaryButton,
  SecondaryButton,
  SelectField,
  TextField,
} from "@/components/onboarding/fields";
import type { InstalledPlugin, PluginSetting } from "@/types";

/** One change to send: a key and its new value, or `null` to clear it. */
export interface SettingChange {
  key: string;
  value: string | null;
}

/** What a field shows before anything is typed: what the user entered, or
 * the default the plugin reads without it. A secret shows nothing, ever. */
function shown(setting: PluginSetting): string {
  if (setting.kind === "secret") return "";
  return setting.value ?? setting.default ?? (setting.kind === "toggle" ? "false" : "");
}

/**
 * The changes a draft makes, in the order the manifest declares the fields.
 * An emptied text or number field is cleared rather than kept empty, so the
 * plugin reads its default again; an untouched secret is left alone, because
 * the field never held it.
 */
export function changesOf(
  settings: readonly PluginSetting[],
  draft: Readonly<Record<string, string>>,
  cleared: ReadonlySet<string>,
): SettingChange[] {
  const changes: SettingChange[] = [];
  for (const setting of settings) {
    if (setting.kind === "secret") {
      const typed = draft[setting.key] ?? "";
      if (typed !== "") changes.push({ key: setting.key, value: typed });
      else if (cleared.has(setting.key) && setting.isSet)
        changes.push({ key: setting.key, value: null });
      continue;
    }
    const before = shown(setting);
    const now = draft[setting.key] ?? before;
    if (now === before) continue;
    const empty = now.trim() === "" && setting.kind !== "select";
    changes.push({ key: setting.key, value: empty ? null : now });
  }
  return changes;
}

/**
 * A plugin's settings, drawn from what its manifest declares. The plugin
 * draws nothing: it names the fields and their kinds, and this is the only
 * thing that puts them on screen.
 *
 * A secret is write-only. The field starts empty whether or not one is set,
 * says which, and replaces it when something is typed; Clear takes it out of
 * the keyring. Nothing the window is sent could show it, because the backend
 * never sends it.
 */
export function SettingsForm({
  plugin,
  error,
  busy,
  onSave,
  onCancel,
}: {
  plugin: InstalledPlugin;
  error: string | null;
  busy: boolean;
  onSave: (changes: SettingChange[]) => void;
  onCancel: () => void;
}) {
  useAnnounce(error);
  const [draft, setDraft] = useState<Record<string, string>>({});
  const [cleared, setCleared] = useState<ReadonlySet<string>>(new Set());
  const changes = changesOf(plugin.settings, draft, cleared);
  const set = (key: string, value: string) => setDraft({ ...draft, [key]: value });
  const holdsSecrets = plugin.settings.some((setting) => setting.kind === "secret");
  const mayReadSecrets = plugin.grants.permissions.includes("use-secrets");

  return (
    <form
      className="flex flex-col gap-4 p-6"
      onSubmit={(event) => {
        event.preventDefault();
        if (changes.length > 0) onSave(changes);
      }}
    >
      <header className="flex flex-col gap-1">
        <h2 className="text-[15px] font-medium text-[var(--text-primary)]">
          {plugin.name} settings
        </h2>
        <p className="text-[12px] text-[var(--text-secondary)]">{plugin.description}</p>
      </header>

      {holdsSecrets && !mayReadSecrets && (
        <Note>
          {plugin.name} cannot read the passwords and keys below until you allow
          it to under Permissions. You can enter them now.
        </Note>
      )}

      <div className="flex flex-col gap-3">
        {plugin.settings.map((setting) => (
          <Field
            key={setting.key}
            setting={setting}
            value={draft[setting.key] ?? shown(setting)}
            cleared={cleared.has(setting.key)}
            onChange={(value) => set(setting.key, value)}
            onClear={() => {
              setCleared(new Set([...cleared, setting.key]));
              set(setting.key, "");
            }}
          />
        ))}
      </div>

      {error !== null && (
        <p role="alert" className="text-[12px] text-[var(--danger)]">
          {error}
        </p>
      )}

      <div className="flex gap-2">
        <PrimaryButton disabled={busy || changes.length === 0}>Save</PrimaryButton>
        <SecondaryButton onClick={onCancel}>Back</SecondaryButton>
      </div>
    </form>
  );
}

function Field({
  setting,
  value,
  cleared,
  onChange,
  onClear,
}: {
  setting: PluginSetting;
  value: string;
  cleared: boolean;
  onChange: (value: string) => void;
  onClear: () => void;
}) {
  const hint = setting.help === "" ? undefined : setting.help;

  switch (setting.kind) {
    case "toggle":
      return (
        <CheckField
          label={setting.label}
          hint={hint}
          checked={value === "true"}
          onChange={(checked) => onChange(checked ? "true" : "false")}
        />
      );
    case "select": {
      // A select with nothing chosen and no default would otherwise show its
      // first option as if it had been picked.
      const unchosen = value === "";
      return (
        <SelectField
          label={setting.label}
          hint={hint}
          value={value}
          options={[
            ...(unchosen ? [{ value: "", label: "Not chosen" }] : []),
            ...setting.options,
          ]}
          onChange={onChange}
        />
      );
    }
    case "number":
      return (
        <TextField
          label={setting.label}
          hint={hint ?? range(setting)}
          value={value}
          inputMode="numeric"
          onChange={onChange}
        />
      );
    case "secret": {
      const isSet = setting.isSet && !cleared;
      return (
        <div className="flex items-end gap-2">
          <div className="min-w-0 flex-1">
            <TextField
              label={setting.label}
              type="password"
              value={value}
              onChange={onChange}
              placeholder={isSet ? "Set — type to replace it" : "Not set"}
              hint={
                cleared && setting.isSet
                  ? "Cleared when you save."
                  : (hint ?? "Kept in your system keyring, and never shown again.")
              }
            />
          </div>
          {isSet && (
            <SecondaryButton label={`Clear ${setting.label}`} onClick={onClear}>
              Clear
            </SecondaryButton>
          )}
        </div>
      );
    }
    case "text":
      return (
        <TextField
          label={setting.label}
          hint={setting.reaches ? reaching(hint) : hint}
          value={value}
          onChange={onChange}
          {...(setting.default !== null && { placeholder: setting.default })}
        />
      );
  }
}

/**
 * The hint under an address field the plugin may send to. Entering the
 * address is what lets it, so the field says so rather than the permission
 * list, which cannot name a host the user has not typed yet.
 */
function reaching(hint: string | undefined): string {
  const grant = "This plugin may send requests to the server at the address you enter.";
  return hint === undefined ? grant : `${hint} ${grant}`;
}

/** A number field's range in words, when the manifest gave one. */
function range(setting: PluginSetting): string | undefined {
  const { min, max } = setting;
  if (min !== null && max !== null) return `From ${min} to ${max}.`;
  if (min !== null) return `At least ${min}.`;
  if (max !== null) return `At most ${max}.`;
  return undefined;
}
