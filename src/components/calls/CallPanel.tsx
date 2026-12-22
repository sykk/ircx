import { useMemo, useState, type ReactNode } from "react";
import clsx from "clsx";
import { Icon, type IconName } from "@/components/common/Icon";
import { CallVideo } from "./CallVideo";
import { useAnnounce } from "@/hooks/useAnnounce";
import {
  callAction,
  callCommands,
  isLive,
  liveCalls,
  stateWords,
  useCallClock,
} from "@/lib/calls";
import { nickColor } from "@/lib/nickColor";
import { useAppStore } from "@/store";
import { useNetwork } from "@/store/selectors";
import type { Call } from "@/types";

/** A query's call, in the column the member list takes in a channel: who it
 * is with, how long it has run, and what can be done with it. */
export function CallPanel({ call }: { call: Call }) {
  const network = useNetwork(call.network);
  const nickColors = useAppStore((s) => s.presentation.nickColors);
  const calls = useAppStore((s) => s.calls);
  const running = useMemo(
    () => liveCalls(calls).find((other) => other.id !== call.id && other.state === "active"),
    [calls, call.id],
  );
  const elapsed = useCallClock(call);
  const [error, setError] = useState<string | null>(null);
  useAnnounce(error);

  const run = async (action: () => Promise<unknown>) => {
    setError(await callAction(action));
  };

  const colour = nickColors ? nickColor(call.peer) : "var(--text-primary)";
  const connected = call.state === "active" || call.state === "onHold";
  const video = call.media === "audioVideo";
  const heading = connected && elapsed !== null ? `Call ${elapsed}` : stateWords(call.state, call.peer);

  return (
    <aside
      aria-label={`Call with ${call.peer}`}
      data-ui="call-panel"
      className="flex h-full w-[18rem] flex-col gap-3 border-l border-[var(--border-subtle)] bg-[var(--surface-sidebar)] p-3"
    >
      <div className="flex items-center gap-2 text-[var(--text-primary)]">
        <span
          className="size-2 shrink-0 rounded-full"
          style={{
            background:
              call.state === "active"
                ? "var(--danger)"
                : call.state === "onHold"
                  ? "var(--warning)"
                  : "var(--state-connecting)",
          }}
          aria-hidden="true"
        />
        <span className="font-medium tabular-nums">{heading}</span>
      </div>

      <div className="flex min-w-0 items-baseline gap-2">
        <span className="truncate font-semibold" style={{ color: colour }}>
          {call.peer}
        </span>
        <span className="truncate text-[11px] text-[var(--text-muted)]">
          {network?.name ?? call.network} · {video ? "voice and video" : "voice"}
        </span>
      </div>

      {/* The peer's tile: their picture in a video call, and their name in
          their colour whenever there is no picture to show. */}
      <div
        role="img"
        aria-label={`${call.peer}, ${stateWords(call.state, call.peer).toLowerCase()}`}
        className={clsx(
          "relative flex items-center justify-center overflow-hidden rounded-[var(--radius-md)] bg-[var(--surface-overlay)]",
          video ? "aspect-video" : "h-40",
          call.state === "active" && "outline outline-2 -outline-offset-2 outline-[var(--accent-muted)]",
        )}
      >
        {video ? (
          <CallVideo call={call} colour={colour} />
        ) : (
          <span className="text-[18px] font-semibold" style={{ color: colour }}>
            {call.peer}
          </span>
        )}
        {connected && !(video && call.camera) && (
          <span className="absolute top-2 right-2 rounded-[var(--radius-sm)] border border-[var(--border-strong)] bg-[var(--surface-raised)] px-2 py-1 text-[10.5px] text-[var(--text-muted)]">
            you{call.muted ? " · muted" : ""}
          </span>
        )}
        {call.state === "onHold" && (
          <span className="absolute bottom-2 left-2 text-[11px] text-[var(--warning)]">On hold</span>
        )}
      </div>

      {call.state === "incoming" ? (
        <div className="flex flex-col gap-2">
          {running && (
            <p className="text-[11px] text-[var(--text-muted)]">
              Answering puts your call with {running.peer} on hold.
            </p>
          )}
          <div className="flex gap-2">
            <TextButton tone="accent" onClick={() => void run(() => callCommands.accept(call))}>
              Answer
            </TextButton>
            {video && (
              <TextButton tone="accent" onClick={() => void run(() => callCommands.accept(call, true))}>
                With video
              </TextButton>
            )}
            <TextButton tone="danger" onClick={() => void run(() => callCommands.decline(call))}>
              Decline
            </TextButton>
          </div>
        </div>
      ) : (
        <div className="flex justify-center gap-2">
          {connected && (
            <>
              <RoundButton
                icon={call.muted ? "micOff" : "mic"}
                label={call.muted ? "Unmute" : "Mute"}
                pressed={call.muted}
                onClick={() => void run(() => callCommands.mute(call, !call.muted))}
              />
              {video && (
                <RoundButton
                  icon={call.camera ? "video" : "videoOff"}
                  label={call.camera ? "Turn camera off" : "Turn camera on"}
                  pressed={!call.camera}
                  onClick={() => void run(() => callCommands.camera(call, !call.camera))}
                />
              )}
              <RoundButton
                icon="pause"
                label={call.state === "onHold" ? "Resume" : "Hold"}
                pressed={call.state === "onHold"}
                onClick={() => void run(() => callCommands.hold(call, call.state === "active"))}
              />
            </>
          )}
          {isLive(call) && (
            <RoundButton
              icon="hangUp"
              label={connected ? "Hang up" : "Cancel"}
              danger
              onClick={() => void run(() => callCommands.hangUp(call))}
            />
          )}
        </div>
      )}

      {error !== null && (
        <p role="alert" className="text-[11px] text-[var(--danger)]">
          {error}
        </p>
      )}
    </aside>
  );
}

function RoundButton({
  icon,
  label,
  pressed,
  danger,
  onClick,
}: {
  icon: IconName;
  label: string;
  pressed?: boolean;
  danger?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      aria-pressed={pressed}
      title={label}
      onClick={onClick}
      className={clsx(
        "flex size-9 items-center justify-center rounded-full",
        danger
          ? "bg-[var(--danger)] text-[var(--text-inverse)] hover:opacity-90"
          : pressed
            ? "bg-[var(--accent-muted)] text-[var(--accent)]"
            : "bg-[var(--surface-active)] text-[var(--text-primary)] hover:bg-[var(--surface-hover)]",
      )}
    >
      <Icon name={icon} size={16} />
    </button>
  );
}

function TextButton({
  tone,
  onClick,
  children,
}: {
  tone: "accent" | "danger";
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={clsx(
        "flex-1 rounded-[var(--radius-md)] px-3 py-1.5 font-medium hover:opacity-90",
        tone === "accent"
          ? "bg-[var(--accent)] text-[var(--text-inverse)]"
          : "border border-[var(--border-default)] text-[var(--danger)]",
      )}
    >
      {children}
    </button>
  );
}
