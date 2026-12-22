import { useEffect, useState } from "react";
import { ipc } from "@/lib/ipc";
import { sameTarget } from "@/store/keys";
import type { Call, CallState, Network } from "@/types";

/** A call that has not ended. */
export function isLive(call: Call): boolean {
  return call.state !== "ended";
}

/** The live call with one person on one network, if there is one. */
export function liveCallWith(
  calls: Record<string, Call>,
  network: string,
  nick: string,
): Call | undefined {
  return Object.values(calls).find(
    (call) => isLive(call) && call.network === network && sameTarget(call.peer, nick),
  );
}

/** A call that rang here and was never picked up: not answered, here or on
 * another client, and not turned down by the reader either, which they
 * already know about. */
export function isMissed(call: Call): boolean {
  return (
    call.state === "ended" &&
    call.direction === "incoming" &&
    !call.answered &&
    call.ended !== "declined" &&
    call.ended !== "elsewhere"
  );
}

/**
 * The call a conversation's row should talk about: the live one, or else the
 * newest call with this person when it was missed. A call that was answered
 * and has ended says nothing the timeline's own line does not.
 */
export function callToShow(
  calls: Record<string, Call>,
  network: string,
  nick: string,
): Call | undefined {
  let newest: Call | undefined;
  for (const call of Object.values(calls)) {
    if (call.network !== network || !sameTarget(call.peer, nick)) continue;
    if (isLive(call)) return call;
    if (newest === undefined || call.started > newest.started) newest = call;
  }
  return newest !== undefined && isMissed(newest) ? newest : undefined;
}

/** Every live call, the one ringing here first. */
export function liveCalls(calls: Record<string, Call>): Call[] {
  return Object.values(calls)
    .filter(isLive)
    .sort((a, b) => Number(b.state === "incoming") - Number(a.state === "incoming"));
}

/** Whether a network passes on what a call needs. A server can still refuse
 * the tag by name, which the attempt itself reports. */
export function canCarryCalls(network: Network | undefined): boolean {
  return (
    network !== undefined &&
    network.status.state === "connected" &&
    network.capsEnabled.includes("message-tags")
  );
}

/** `4:12`, or `1:04:12` past the hour. */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const hours = Math.floor(s / 3600);
  const minutes = Math.floor(s / 60) % 60;
  const rest = String(s % 60).padStart(2, "0");
  return hours > 0 ? `${hours}:${String(minutes).padStart(2, "0")}:${rest}` : `${minutes}:${rest}`;
}

/** How long a call has been connected, ticking each second; `null` before it
 * connects. */
export function useCallClock(call: Call | undefined): string | null {
  const connected = call?.connected ?? null;
  const running = connected !== null && call !== undefined && isLive(call);
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!running) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [running]);
  if (connected === null) return null;
  return clock((now - Date.parse(connected)) / 1000);
}

/** What a call is doing, in a few words, before it has a clock to show. */
export function stateWords(state: CallState, peer: string): string {
  switch (state) {
    case "calling":
      return "Calling…";
    case "ringing":
      return "Ringing…";
    case "incoming":
      return `${peer} is calling`;
    case "connecting":
      return "Connecting…";
    case "active":
      return "In a call";
    case "onHold":
      return "On hold";
    case "ended":
      return "Call ended";
  }
}

/** Runs a call command, handing back what went wrong in words. */
export async function callAction(run: () => Promise<unknown>): Promise<string | null> {
  try {
    await run();
    return null;
  } catch (reason) {
    return typeof reason === "string" ? reason : "The call could not be changed.";
  }
}

export const callCommands = {
  start: (network: string, nick: string, video = false) => ipc.startCall(network, nick, video),
  accept: (call: Call, video = false) => ipc.acceptCall(call.network, call.id, video),
  camera: (call: Call, on: boolean) => ipc.setCallCamera(call.network, call.id, on),
  decline: (call: Call) => ipc.declineCall(call.network, call.id),
  hangUp: (call: Call) => ipc.hangUp(call.network, call.id),
  hold: (call: Call, held: boolean) => ipc.holdCall(call.network, call.id, held),
  mute: (call: Call, muted: boolean) => ipc.setCallMuted(call.network, call.id, muted),
};
