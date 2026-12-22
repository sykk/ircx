import { useMemo, useState, type ReactNode } from "react";
import clsx from "clsx";
import { Icon, type IconName } from "@/components/common/Icon";
import { UserInspector } from "@/components/drawer/UserInspector";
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
import { useNetwork, usePerson } from "@/store/selectors";
import type { Call } from "@/types";

/** A query's call, in the column the member list takes in a channel: who it
 * is with, how long it has run, and what can be done with it. A Members tab
 * beside it has the other person's details, which is the whole of a query's
 * people list. */
export function CallPanel({ call }: { call: Call }) {
  const network = useNetwork(call.network);
  const nickColors = useAppStore((s) => s.presentation.nickColors);
  const calls = useAppStore((s) => s.calls);
  const running = useMemo(
    () => liveCalls(calls).find((other) => other !== call && other.state === "active"),
    [calls, call],
  );
  const elapsed = useCallClock(call);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<"call" | "members">("call");
  // A call ringing here is answered from the Call tab, whichever was open.
  const shown = call.state === "incoming" ? "call" : tab;
  const person = usePerson(call.network, call.peer);
  useAnnounce(error);

  const run = async (action: () => Promise<unknown>) => {
    setError(await callAction(action));
  };

  const colour = nickColors ? nickColor(call.peer) : "var(--text-primary)";
  const connected = call.state === "active" || call.state === "onHold";
  const video = call.media === "audioVideo";
  const iTalk = call.state === "active" && call.speaking;
  const theyTalk = call.state === "active" && call.peerSpeaking;
  const heading = connected && elapsed !== null ? `Call ${elapsed}` : stateWords(call.state, call.peer);

  return (
    <aside
      aria-label={`Call with ${call.peer}`}
      data-ui="call-panel"
      className="flex h-full w-[18rem] flex-col gap-3 border-l border-[var(--border-subtle)] bg-[var(--surface-sidebar)] p-3"
    >
      <div
        role="tablist"
        aria-label={`Call with ${call.peer}`}
        className="flex items-center gap-1"
        onKeyDown={(event) => {
          if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
          event.preventDefault();
          // Members is shut while it rings, and must not open on answering.
          if (call.state === "incoming") return;
          const next = shown === "call" ? "members" : "call";
          setTab(next);
          event.currentTarget.querySelector<HTMLElement>(`[data-tab="${next}"]`)?.focus();
        }}
      >
        <Tab name="call" selected={shown === "call"} onSelect={setTab}>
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
          <span className="tabular-nums">{heading}</span>
        </Tab>
        <Tab
          name="members"
          selected={shown === "members"}
          disabled={call.state === "incoming"}
          onSelect={setTab}
        >
          Members
        </Tab>
      </div>

      {shown === "members" ? (
        <div role="tabpanel" aria-label="Members" className="-mx-3 flex min-h-0 flex-1 flex-col">
          <UserInspector network={call.network} member={person.member} status={person.status} />
        </div>
      ) : (
        <div role="tabpanel" aria-label="Call" className="flex min-h-0 flex-col gap-3">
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
          aria-label={`${call.peer}, ${theyTalk ? "talking" : stateWords(call.state, call.peer).toLowerCase()}`}
          className={clsx(
            "relative flex items-center justify-center overflow-hidden rounded-[var(--radius-md)] bg-[var(--surface-overlay)]",
            video ? "aspect-video" : "h-40",
            // Over the picture, which would cover an outline.
            call.state === "active" &&
              "after:pointer-events-none after:absolute after:inset-0 after:rounded-[var(--radius-md)] after:border-2",
            theyTalk ? "after:border-[var(--accent)]" : "after:border-[var(--accent-muted)]",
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
            <span
              className={clsx(
                "absolute top-2 right-2 flex items-center gap-1 rounded-[var(--radius-sm)] border bg-[var(--surface-raised)] px-2 py-1 text-[10.5px]",
                iTalk
                  ? "border-[var(--accent)] text-[var(--accent)]"
                  : "border-[var(--border-strong)] text-[var(--text-muted)]",
              )}
            >
              <Icon name={call.muted ? "micOff" : "mic"} size={10} />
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

/** One of the column's two tabs. */
function Tab({
  name,
  selected,
  disabled,
  onSelect,
  children,
}: {
  name: "call" | "members";
  selected: boolean;
  disabled?: boolean;
  onSelect: (name: "call" | "members") => void;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      role="tab"
      data-tab={name}
      aria-selected={selected}
      tabIndex={selected ? 0 : -1}
      disabled={disabled}
      onClick={() => onSelect(name)}
      className={clsx(
        "flex h-7 items-center gap-1.5 rounded-[var(--radius-sm)] px-3 text-[12px] disabled:opacity-50",
        selected
          ? "bg-[var(--surface-active)] font-medium text-[var(--text-primary)]"
          : "text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]",
      )}
    >
      {children}
    </button>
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
