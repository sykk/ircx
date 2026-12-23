import { useState } from "react";
import { Icon } from "@/components/common/Icon";
import { useAnnounce } from "@/hooks/useAnnounce";
import { ipc, reasonOr } from "@/lib/ipc";
import type { CallTrust } from "@/types";

/** Whether `nick`'s key is the one the reader compared a code for, and the
 * code to read to them when it is not. Shown once their key has arrived. */
export function Verification({
  network,
  nick,
  trust,
  code,
}: {
  network: string;
  nick: string;
  trust: CallTrust;
  code: string;
}) {
  const [open, setOpen] = useState(trust === "keyChanged");
  const [error, setError] = useState<string | null>(null);
  useAnnounce(error);

  if (trust === "verified") {
    return (
      <p
        data-ui="call-verified"
        className="flex items-center gap-1.5 text-[11px] text-[var(--state-connected)]"
      >
        <Icon name="shield" size={12} />
        Verified
      </p>
    );
  }

  const changed = trust === "keyChanged";
  const matches = async () => {
    try {
      await ipc.verifyCallPeer(network, nick);
      setError(null);
    } catch (reason) {
      setError(reasonOr(reason, "That could not be saved."));
    }
  };

  return (
    <div data-ui="call-verification" className="flex flex-col gap-2 text-[11px]">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className={`flex items-center gap-1.5 self-start rounded-[var(--radius-sm)] hover:underline ${
          changed ? "text-[var(--danger)]" : "text-[var(--text-muted)]"
        }`}
      >
        <Icon name="shield" size={12} />
        {changed ? "Key changed" : "Not verified · Compare code"}
      </button>
      {open && (
        <div className="flex flex-col gap-2 rounded-[var(--radius-md)] border border-[var(--border-default)] bg-[var(--surface-raised)] p-2 text-[var(--text-secondary)]">
          <p
            aria-label={`Code ${code}`}
            className="text-center font-[family-name:var(--font-mono)] text-[15px] tracking-wide text-[var(--text-primary)] tabular-nums"
          >
            {code}
          </p>
          <p>
            {changed
              ? `${nick}'s key is not the one you verified. Compare this code with ${nick} some other way before trusting it: they may be on a new computer, or somebody may be in the middle.`
              : `Read it to ${nick}. If theirs is the same, nobody is in the middle of this call.`}
          </p>
          <div className="flex gap-1.5">
            <button
              type="button"
              onClick={() => void matches()}
              className="h-6 flex-1 rounded-[var(--radius-sm)] bg-[var(--accent)] font-medium text-[var(--text-inverse)] hover:bg-[var(--accent-hover)]"
            >
              It matches
            </button>
            <button
              type="button"
              onClick={() => setOpen(false)}
              className="h-6 flex-1 rounded-[var(--radius-sm)] border border-[var(--border-default)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
            >
              Not now
            </button>
          </div>
        </div>
      )}
      {error !== null && (
        <p role="alert" className="text-[var(--danger)]">
          {error}
        </p>
      )}
    </div>
  );
}
