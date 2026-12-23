import { useMemo, useState, type ReactNode } from "react";
import clsx from "clsx";
import { Icon } from "@/components/common/Icon";
import { UserInspector } from "@/components/drawer/UserInspector";
import { CallVideo } from "./CallVideo";
import { AnswerButtons } from "./IncomingCall";
import { RoundButton } from "./RoundButton";
import { Verification } from "./Verification";
import { useAnnounce } from "@/hooks/useAnnounce";
import {
  callAction,
  callCommands,
  isLive,
  liveCalls,
  stateWords,
  useCallClock,
  useCameraFound,
} from "@/lib/calls";
import { nickColor } from "@/lib/nickColor";
import { joinedRoom } from "@/lib/rooms";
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
  const inRoom = useAppStore((s) => joinedRoom(s.voiceRooms));
  const elapsed = useCallClock(call);
  const cameraFound = useCameraFound();
  const closeCallPanel = useAppStore((s) => s.closeCallPanel);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<"call" | "members">("call");
  // A call ringing here is answered from the Call tab, whichever was open.
  const shown = call.state === "incoming" ? "call" : tab;
  const person = usePerson(call.network, call.peer);
  useAnnounce(error);

  const run = async (action: () => Promise<unknown>) => {
    setError(await callAction(action));
  };

  const colourOf = (nick: string) => (nickColors ? nickColor(nick) : "var(--text-primary)");
  const colour = colourOf(call.peer);
  const me = network?.currentNick ?? network?.configuredNick ?? "you";
  const connected = call.state === "active" || call.state === "onHold";
  const video = call.media === "audioVideo";
  const theyTalk = call.state === "active" && call.peerSpeaking;
  const heading = connected && elapsed !== null ? `Call ${elapsed}` : stateWords(call.state, call.peer);

  return (
    <aside
      aria-label={`Call with ${call.peer}`}
      data-ui="call-panel"
      className="flex h-full w-[330px] flex-col border-l border-[var(--border-subtle)] bg-[var(--surface-sidebar)] text-[12px] text-[var(--text-secondary)]"
    >
      <div className="flex shrink-0 items-center gap-1 px-2.5 pt-2.5">
      <div
        role="tablist"
        aria-label={`Call with ${call.peer}`}
        className="flex min-w-0 items-center gap-1"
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
            className="size-[7px] shrink-0 rounded-full"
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
      {call.state !== "incoming" && (
        <button
          type="button"
          aria-label="Close the call panel"
          title="Close the panel; the call stays in the sidebar"
          onClick={() => closeCallPanel(call)}
          className="ml-auto flex size-6 shrink-0 items-center justify-center rounded-[var(--radius-sm)] text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
        >
          <Icon name="close" size={12} />
        </button>
      )}
      </div>

      {shown === "members" ? (
        <div role="tabpanel" aria-label="Members" className="flex min-h-0 flex-1 flex-col pt-2.5">
          <UserInspector network={call.network} member={person.member} status={person.status} />
        </div>
      ) : (
        <div role="tabpanel" aria-label="Call" className="flex min-h-0 flex-col overflow-y-auto">
          <div className="mx-2.5 mt-2.5 flex min-w-0 items-center gap-2">
            <span className="truncate font-semibold" style={{ color: colour }}>
              {call.peer}
            </span>
            <span className="truncate text-[11px] text-[var(--text-muted)]">
              {network?.name ?? call.network} · {video ? "voice and video" : "voice"}
            </span>
          </div>

          {/* Their picture in a video call, and their name in their colour
              whenever there is no picture to show. The ring is there while the
              call is connected, and bright while they are talking. */}
          <div
            role="group"
            aria-label={`${call.peer}, ${theyTalk ? "talking" : stateWords(call.state, call.peer).toLowerCase()}`}
            className={clsx(
              "relative m-2.5 flex h-[250px] shrink-0 items-center justify-center overflow-hidden rounded-[var(--radius-md)] bg-[var(--surface-overlay)]",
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
            {connected && (
              <SelfTile call={call} nick={me} colour={colourOf(me)} />
            )}
            {call.state === "onHold" && (
              <span className="absolute right-2 bottom-2 flex h-5 items-center rounded-full bg-[var(--surface-sidebar)] px-[7px] text-[11px] text-[var(--warning)]">
                On hold
              </span>
            )}
          </div>

          {call.state === "incoming" ? (
            <div className="flex flex-col gap-2 px-2.5 pb-3">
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
              <AnswerButtons call={call} run={(action) => void run(action)} />
            </div>
          ) : (
            <div className="flex shrink-0 justify-center gap-2 px-2.5 pt-0.5 pb-3">
              {connected && (
                <>
                  <RoundButton
                    icon={call.muted ? "micOff" : "mic"}
                    label={call.muted ? "Unmute" : "Mute"}
                    tone={call.muted ? "off" : "plain"}
                    onClick={() => void run(() => callCommands.mute(call, !call.muted))}
                  />
                  {video && (
                    <RoundButton
                      icon={call.camera ? "video" : "videoOff"}
                      label={
                        call.camera ? "Stop camera" : cameraFound ? "Start camera" : "No camera found"
                      }
                      tone={call.camera ? "on" : "off"}
                      disabled={!call.camera && !cameraFound}
                      onClick={() => void run(() => callCommands.camera(call, !call.camera))}
                    />
                  )}
                  <RoundButton
                    icon="pause"
                    label={call.state === "onHold" ? "Resume" : "Hold"}
                    tone={call.state === "onHold" ? "on" : "plain"}
                    onClick={() => void run(() => callCommands.hold(call, call.state === "active"))}
                  />
                </>
              )}
              {isLive(call) && (
                <RoundButton
                  icon="hangUp"
                  label={connected ? "Hang up" : "Cancel"}
                  tone="danger"
                  onClick={() => void run(() => callCommands.hangUp(call))}
                />
              )}
            </div>
          )}
          {call.trust !== null && call.code !== null && (
            <div className="px-2.5 pb-3">
              <Verification
                network={call.network}
                nick={call.peer}
                trust={call.trust}
                code={call.code}
              />
            </div>
          )}
        </div>
      )}

      {error !== null && (
        <p role="alert" className="px-2.5 pb-3 text-[11px] text-[var(--danger)]">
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
        "flex h-7 shrink-0 items-center gap-1.5 rounded-[var(--radius-sm)] px-3 text-[12px] disabled:opacity-[var(--disabled-opacity)]",
        selected
          ? "bg-[var(--surface-active)] text-[var(--text-primary)]"
          : "text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]",
      )}
    >
      {children}
    </button>
  );
}

/** This side of the call, small in the corner of the other: the camera's
 * picture when it is on, which `CallVideo` draws into the canvas, and the
 * reader's own name when it is not. */
function SelfTile({ call, nick, colour }: { call: Call; nick: string; colour: string }) {
  const video = call.media === "audioVideo";
  const words = [
    "you",
    video && !call.camera && "camera off",
    // Beside "camera off" there is no room for it, and its button shows it.
    call.muted && !(video && !call.camera) && "muted",
  ].filter(Boolean);
  if (video && call.camera) {
    // The picture itself is `CallVideo`'s; only what it cannot show is here.
    return call.muted ? (
      <span className="absolute top-[50px] right-3 z-10 flex h-4 items-center rounded-full bg-[var(--surface-sidebar)] px-1.5 text-[10px] text-[var(--text-muted)]">
        muted
      </span>
    ) : null;
  }
  const talking = call.state === "active" && call.speaking;
  return (
    <div
      data-ui="call-self-tile"
      className={clsx(
        "absolute top-2 right-2 flex h-16 max-w-[60%] min-w-24 flex-col items-center justify-end overflow-hidden px-2 pb-1.5 rounded-[var(--radius-sm)] border border-[var(--border-strong)] bg-[var(--surface-raised)]",
        talking && "outline-2 outline-[var(--accent)]",
      )}
    >
      <span className="max-w-full truncate text-[12px] font-semibold" style={{ color: colour }}>
        {nick}
      </span>
      <span className="max-w-full truncate text-[10.5px] text-[var(--text-muted)]">
        {words.join(" · ")}
      </span>
    </div>
  );
}
