import { useMemo, useState } from "react";
import { Icon, type IconName } from "@/components/common/Icon";
import { formatBytes } from "@/lib/bytes";
import { chooseFiles, ipc, reasonOr } from "@/lib/ipc";
import { useAppStore } from "@/store";
import type { ComposerAction, PluginActionIcon, PluginRequestProgress } from "@/types";

/** Every glyph a plugin may name, drawn by the client. */
const GLYPHS: Record<PluginActionIcon, IconName> = {
  paperclip: "paperclip",
  upload: "upload",
  image: "image",
  link: "link",
  code: "code",
  smile: "smile",
  clock: "clock",
};

/**
 * The buttons plugins add beside the composer. Each is the plugin's label, or
 * one of the client's own glyphs if the plugin named one, and nothing else: the
 * host draws it, and the tooltip names the plugin, because two plugins may both
 * offer "Upload" and the reader should know whose code a press runs.
 *
 * An action that picks files opens the picker first and hands the plugin only
 * what was chosen. Cancelling the picker presses nothing.
 */
export function PluginActionButtons({
  network,
  target,
  onError,
}: {
  network: string;
  target: string;
  onError: (reason: string | null) => void;
}) {
  const actions = useAppStore((s) => s.pluginActions);
  const [busy, setBusy] = useState<string | null>(null);
  if (actions.length === 0) return null;

  const press = async (action: ComposerAction) => {
    onError(null);
    let files: string[] = [];
    if (action.picksFiles) {
      let picked: string[] | null;
      try {
        picked = await chooseFiles(`${action.label} in ${target}`);
      } catch (reason) {
        onError(reasonOr(reason, "The file picker could not be opened."));
        return;
      }
      if (picked === null || picked.length === 0) return;
      files = picked;
    }
    const key = `${action.plugin}/${action.id}`;
    setBusy(key);
    try {
      const outcome = await ipc.pressPluginAction(network, target, action.plugin, action.id, files);
      if (outcome.kind === "rejected") onError(outcome.value);
    } catch (reason) {
      onError(reasonOr(reason, `${action.label} did not run.`));
    }
    setBusy(null);
  };

  return (
    <>
      {actions.map((action) => {
        const key = `${action.plugin}/${action.id}`;
        return (
          <button
            key={key}
            type="button"
            data-ui="plugin-action"
            disabled={busy === key}
            onClick={() => void press(action)}
            title={`${action.label}, from ${action.pluginName}`}
            aria-label={`${action.label}, from ${action.pluginName}`}
            className={`mb-0.5 shrink-0 rounded-[var(--radius-sm)] text-[12px] text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)] disabled:opacity-[var(--disabled-opacity)] ${action.icon ? "p-1" : "px-1.5 py-0.5"}`}
          >
            {action.icon ? <Icon name={GLYPHS[action.icon]} /> : action.label}
          </button>
        );
      })}
    </>
  );
}

/**
 * The requests plugins started from this conversation, each with how far it
 * has got and a Cancel. Gone once a request ends: what the plugin made of the
 * answer arrives in the conversation as an ordinary message.
 */
export function PluginRequests({ network, target }: { network: string; target: string }) {
  const all = useAppStore((s) => s.pluginRequests);
  const running = useMemo(
    () =>
      Object.values(all).filter(
        (request) => request.network === network && request.target === target,
      ),
    [all, network, target],
  );
  if (running.length === 0) return null;
  return (
    <ul className="mb-1 flex flex-col gap-1" aria-label="Plugin requests">
      {running.map((request) => (
        <PluginRequestRow key={request.id} network={network} request={request} />
      ))}
    </ul>
  );
}

function PluginRequestRow({
  network,
  request,
}: {
  network: string;
  request: PluginRequestProgress;
}) {
  const [error, setError] = useState<string | null>(null);
  const sent = Number(request.sent);
  const total = Number(request.total);
  const said =
    total > 0 ? `${formatBytes(sent)} of ${formatBytes(total)}` : "Waiting for an answer";

  const cancel = () => {
    setError(null);
    ipc
      .cancelPluginRequest(network, request.id)
      .catch((reason: unknown) => setError(reasonOr(reason, "It could not be cancelled.")));
  };

  return (
    <li data-ui="plugin-request" className="flex flex-col gap-1 text-[12px]">
      <div className="flex items-baseline gap-2">
        <span style={{ color: "var(--text-primary)" }}>{request.label}</span>
        <span style={{ color: "var(--text-faint)" }}>{said}</span>
        <button
          type="button"
          onClick={cancel}
          aria-label={`Cancel ${request.label}`}
          className="ml-auto rounded-[var(--radius-sm)] px-1 text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
        >
          Cancel
        </button>
      </div>
      {total > 0 && (
        <div
          role="progressbar"
          aria-valuenow={sent}
          aria-valuemin={0}
          aria-valuemax={total}
          aria-label={`${request.label}, ${said}`}
          className="h-1 w-full overflow-hidden rounded-full"
          style={{ background: "var(--surface-raised)" }}
        >
          <div
            className="h-full"
            style={{ width: `${Math.min(100, (sent / total) * 100)}%`, background: "var(--accent)" }}
          />
        </div>
      )}
      {error && (
        <span role="alert" style={{ color: "var(--danger)" }}>
          {error}
        </span>
      )}
    </li>
  );
}
