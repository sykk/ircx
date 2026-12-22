import { useState } from "react";
import { Icon } from "@/components/common/Icon";
import { useAnnounce } from "@/hooks/useAnnounce";
import { callAction, callCommands, isPanelShown, liveCalls } from "@/lib/calls";
import { nickColor } from "@/lib/nickColor";
import { joinedRoom } from "@/lib/rooms";
import { useAppStore } from "@/store";
import { useNetwork } from "@/store/selectors";
import type { Call } from "@/types";

/** A call ringing in a conversation that is not on screen, in the pane that
 * has the focus. Where it is on screen its own panel has the same answers. */
export function IncomingCall() {
  const call = useAppStore((s) =>
    s.features.calls
      ? liveCalls(s.calls).find((one) => one.state === "incoming" && !isPanelShown(s, one))
      : undefined,
  );
  return call === undefined ? null : <Prompt key={call.id} call={call} />;
}

function Prompt({ call }: { call: Call }) {
  const network = useNetwork(call.network);
  const nickColors = useAppStore((s) => s.presentation.nickColors);
  const running = useAppStore((s) => liveCalls(s.calls).find((one) => one.state === "active"));
  const inRoom = useAppStore((s) => joinedRoom(s.voiceRooms));
  const [error, setError] = useState<string | null>(null);
  useAnnounce(error);

  return (
    <div
      role="alertdialog"
      aria-label={`Incoming call from ${call.peer}`}
      data-ui="incoming-call"
      className="absolute top-3.5 right-6 z-10 flex w-[306px] max-w-[calc(100%-3rem)] flex-col gap-2.5 rounded-[var(--radius-lg)] border border-[var(--border-strong)] bg-[var(--surface-overlay)] p-3 text-[12px] shadow-[var(--shadow-overlay)]"
    >
      <p className="flex items-center gap-2">
        <span className="shrink-0 text-[var(--accent)]">
          <Icon name="phone" size={12} />
        </span>
        <span
          className="min-w-0 truncate font-semibold"
          style={{ color: nickColors ? nickColor(call.peer) : "var(--text-primary)" }}
        >
          {call.peer}
        </span>
        <span className="shrink-0 text-[var(--text-secondary)]">is calling</span>
        <span className="ml-auto max-w-24 min-w-0 truncate text-[10.5px] text-[var(--text-muted)]">
          {network?.name ?? call.network}
        </span>
      </p>
      {running && (
        <p className="text-[11px] text-[var(--text-muted)]">
          Accepting puts your call with {running.peer} on hold.
        </p>
      )}
      {inRoom && (
        <p className="text-[11px] text-[var(--text-muted)]">
          Accepting leaves voice in {inRoom.channel}.
        </p>
      )}
      <AnswerButtons
        call={call}
        run={(action) => void callAction(action).then(setError)}
      />
      {error !== null && (
        <p role="alert" className="text-[11px] text-[var(--danger)]">
          {error}
        </p>
      )}
    </div>
  );
}

const QUIET =
  "border border-[var(--border-default)] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]";

/** What can be said to a ringing call. With video only when the caller asked
 * for it, since a voice call has no picture to join. */
export function AnswerButtons({
  call,
  run,
}: {
  call: Call;
  run: (action: () => Promise<unknown>) => void;
}) {
  const base =
    "flex h-[30px] items-center justify-center gap-[5px] rounded-[var(--radius-sm)] text-[12px]";
  return (
    <div className="flex gap-1.5">
      <button
        type="button"
        onClick={() => run(() => callCommands.accept(call))}
        className={`${base} flex-1 bg-[var(--accent)] font-medium text-[var(--text-inverse)] hover:bg-[var(--accent-hover)]`}
      >
        Accept
      </button>
      {call.media === "audioVideo" && (
        <button
          type="button"
          onClick={() => run(() => callCommands.accept(call, true))}
          className={`${base} ${QUIET} flex-[1.4]`}
        >
          <Icon name="video" size={12} />
          With video
        </button>
      )}
      <button
        type="button"
        onClick={() => run(() => callCommands.decline(call))}
        className={`${base} ${QUIET} flex-1`}
      >
        Decline
      </button>
    </div>
  );
}
