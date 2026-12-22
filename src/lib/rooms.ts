import type { VoiceRoom } from "@/types";

/** The room the reader is in, on whichever network. */
export function joinedRoom(rooms: Record<string, VoiceRoom>): VoiceRoom | undefined {
  return Object.values(rooms).find((room) => room.joined);
}

const NOTICE_KEY = "ircx.voiceRoomNotice";

/** Whether the reader has been told once that a room shares their address. */
export function addressNoticeSeen(): boolean {
  return localStorage.getItem(NOTICE_KEY) === "1";
}

export function markAddressNoticeSeen(): void {
  localStorage.setItem(NOTICE_KEY, "1");
}
