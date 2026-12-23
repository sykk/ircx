import { useState } from "react";
import { useAnnounce } from "@/hooks/useAnnounce";
import {
  callAction,
  callCommands,
  isPanelShown,
  liveCalls,
  stateWords,
  useCallClock,
  useCameraFound,
} from "@/lib/calls";
import { ipc } from "@/lib/ipc";
import { joinedRoom, mayTalk, roomStatus } from "@/lib/rooms";
import { useAppStore } from "@/store";
import { useNetwork } from "@/store/selectors";
import type { Call, VoiceRoom } from "@/types";
import { RoundButton } from "./RoundButton";

/** The call the reader has walked away from, at the foot of the sidebar: whose
 * it is, and what can be done with it from here. Its own panel says all of
 * that while it is on screen, so the bar is there only when no pane has it. */
export function CallBar() {
  const call = useAppStore((s) => {
    if (!s.features.calls) return undefined;
    const mine = liveCalls(s.calls).filter((one) => one.state !== "incoming");
    const running = mine.find((one) => one.state !== "onHold") ?? mine[0];
    return running !== undefined && !isPanelShown(s, running) ? running : undefined;
  });
  const room = useAppStore((s) => (s.features.calls ? joinedRoom(s.voiceRooms) : undefined));
  return (
    <>
      {call !== undefined && <Bar key={call.id} call={call} />}
      {room !== undefined && <RoomBar room={room} />}
    </>
  );
}

/** The voice room the reader is in, wherever they are reading. */
function RoomBar({ room }: { room: VoiceRoom }) {
  const network = useNetwork(room.network);
  const showTarget = useAppStore((s) => s.showTarget);
  const [error, setError] = useState<string | null>(null);
  useAnnounce(error);
  const cameraFound = useCameraFound();

  const run = async (action: () => Promise<unknown>) => setError(await callAction(action));
  const count = room.people.length + 1;
  const talking = room.people.filter((person) => person.speaking).map((person) => person.nick);
  const goThere = () => showTarget({ network: room.network, target: room.channel });
  const status = roomStatus(room);
  const talks = mayTalk(room);
  const colour = status.ready ? "var(--state-connected)" : "var(--state-connecting)";

  return (
    <section
      aria-label={`Voice in ${room.channel}`}
      data-ui="room-bar"
      className="mx-2 mb-2 flex flex-col gap-2 rounded-[var(--radius-md)] border border-[var(--border-default)] bg-[var(--surface-raised)] p-2.5"
    >
      <button
        type="button"
        aria-label={`Go to ${room.channel}`}
        onClick={goThere}
        className="flex min-w-0 items-center gap-2 rounded-[var(--radius-sm)] text-left hover:bg-[var(--surface-hover)]"
      >
        <span className="size-2 shrink-0 rounded-full" style={{ background: colour }} />
        <span className="flex min-w-0 flex-col leading-[1.35]">
          <span className="truncate text-[12px] font-semibold" style={{ color: colour }}>
            Voice · {room.channel}
          </span>
          <span className="truncate text-[10.5px] text-[var(--text-secondary)]">
            {[
              network?.name ?? room.network,
              !status.ready
                ? status.words
                : talking.length > 0
                  ? `${talking.join(", ")} talking`
                  : `${count} in voice`,
            ].join(" · ")}
          </span>
          {status.ready && status.words !== null && (
            <span data-ui="room-status" className="truncate text-[10.5px] text-[var(--text-muted)]">
              {status.words}
            </span>
          )}
        </span>
      </button>

      <div className="flex flex-wrap justify-between gap-2">
        <RoundButton
          large
          icon={room.muted || !talks ? "micOff" : "mic"}
          label={!talks ? "Only voiced people can talk here" : room.muted ? "Unmute" : "Mute"}
          tone={room.muted || !talks ? "off" : "plain"}
          disabled={!talks}
          onClick={() => void run(() => ipc.setRoomMuted(room.network, !room.muted))}
        />
        <RoundButton
          large
          icon={room.camera ? "video" : "videoOff"}
          label={
            !talks
              ? "Only voiced people can show video here"
              : room.camera
                ? "Stop camera"
                : cameraFound
                  ? "Start camera"
                  : "No camera found"
          }
          tone={room.camera ? "on" : "off"}
          disabled={!talks || (!room.camera && !cameraFound)}
          onClick={() => void run(() => ipc.setRoomCamera(room.network, !room.camera))}
        />
        <RoundButton
          large
          icon={room.deafened ? "headphonesOff" : "headphones"}
          label={room.deafened ? "Undeafen" : "Deafen"}
          tone={room.deafened ? "off" : "plain"}
          onClick={() => void run(() => ipc.setRoomDeafened(room.network, !room.deafened))}
        />
        <RoundButton large icon="arrowRight" label={`Go to ${room.channel}`} onClick={goThere} />
        <RoundButton
          large
          icon="hangUp"
          label="Leave voice"
          tone="danger"
          onClick={() => void run(() => ipc.leaveVoiceRoom(room.network))}
        />
      </div>

      {error !== null && (
        <p role="alert" className="text-[11px] text-[var(--danger)]">
          {error}
        </p>
      )}
    </section>
  );
}

function Bar({ call }: { call: Call }) {
  const network = useNetwork(call.network);
  const showCall = useAppStore((s) => s.showCall);
  const elapsed = useCallClock(call);
  const [error, setError] = useState<string | null>(null);
  useAnnounce(error);

  const run = async (action: () => Promise<unknown>) => setError(await callAction(action));
  const held = call.state === "onHold";
  const connected = held || call.state === "active";
  const colour = held
    ? "var(--warning)"
    : connected
      ? "var(--state-connected)"
      : "var(--state-connecting)";
  const state = held
    ? `On hold · ${elapsed ?? ""}`
    : connected && elapsed !== null
      ? elapsed
      : stateWords(call.state, call.peer);

  return (
    <section
      aria-label={`Call with ${call.peer}`}
      data-ui="call-bar"
      className="mx-2 mb-2 flex flex-col gap-2 rounded-[var(--radius-md)] border border-[var(--border-default)] bg-[var(--surface-raised)] p-2.5"
    >
      <button
        type="button"
        aria-label={`Go to the call with ${call.peer}`}
        onClick={() => showCall(call)}
        className="flex min-w-0 items-center gap-2 rounded-[var(--radius-sm)] text-left hover:bg-[var(--surface-hover)]"
      >
        <span className="size-2 shrink-0 rounded-full" style={{ background: colour }} />
        <span className="flex min-w-0 flex-col leading-[1.35]">
          <span className="truncate text-[12px] font-semibold" style={{ color: colour }}>
            Call · {call.peer}
          </span>
          <span className="truncate text-[10.5px] text-[var(--text-secondary)]">
            {network?.name ?? call.network} · {state}
          </span>
        </span>
      </button>

      <div className="flex flex-wrap justify-between gap-2">
        {connected && (
          <>
            <RoundButton
              large
              icon={call.muted ? "micOff" : "mic"}
              label={call.muted ? "Unmute" : "Mute"}
              tone={call.muted ? "off" : "plain"}
              onClick={() => void run(() => callCommands.mute(call, !call.muted))}
            />
            {/* Reachable from here so nobody has to go back to the call to
                stop being seen. */}
            {call.media === "audioVideo" && (
              <RoundButton
                large
                icon={call.camera ? "video" : "videoOff"}
                label={call.camera ? "Stop camera" : "Start camera"}
                tone={call.camera ? "on" : "off"}
                onClick={() => void run(() => callCommands.camera(call, !call.camera))}
              />
            )}
            <RoundButton
              large
              icon="pause"
              label={held ? "Resume" : "Hold"}
              tone={held ? "on" : "plain"}
              onClick={() => void run(() => callCommands.hold(call, !held))}
            />
          </>
        )}
        <RoundButton
          large
          icon="arrowRight"
          label={`Go to ${call.peer}`}
          onClick={() => showCall(call)}
        />
        <RoundButton
          large
          icon="hangUp"
          label={connected ? "Hang up" : "Cancel"}
          tone="danger"
          onClick={() => void run(() => callCommands.hangUp(call))}
        />
      </div>

      {error !== null && (
        <p role="alert" className="text-[11px] text-[var(--danger)]">
          {error}
        </p>
      )}
    </section>
  );
}
