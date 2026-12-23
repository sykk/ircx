import type { VoiceRoom } from "@/types";

/** How the reader's place in a room stands, in a few words, and whether
 * sound is flowing yet. A room carried by a LiveKit server goes through a few
 * steps before it is; a mesh room is ready at once. */
export function roomStatus(room: VoiceRoom): {
  words: string | null;
  ready: boolean;
} {
  const server = room.server;
  if (server === null) return { words: null, ready: true };
  switch (server.stage) {
    case "askingBot":
      return { words: "Asking the room bot", ready: false };
    case "connecting":
      return { words: "Connecting", ready: false };
    case "waitingForKey":
      return { words: "Getting the room key", ready: false };
    case "encrypted":
      return {
        words: [
          "Encrypted",
          server.mayTalk ? null : "listening only",
          server.guest ? "as a guest" : null,
        ]
          .filter((word) => word !== null)
          .join(" · "),
        ready: true,
      };
  }
}

/** Whether the reader may talk in the room: not in a moderated channel
 * without voice. */
export function mayTalk(room: VoiceRoom): boolean {
  return room.server?.mayTalk ?? true;
}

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
