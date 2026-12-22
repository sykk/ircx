const PATHS = {
  lock: "M4.25 7.25h7.5v5.5h-7.5zM6 7.25V5.25a2 2 0 0 1 4 0v2",
  minimize: "M3.5 8h9",
  maximize: "M3.5 3.5h9v9h-9z",
  restore: "M5.5 5.5V3.5h7v7h-2M3.5 5.5h7v7h-7z",
  close: "m4 4 8 8M12 4l-8 8",
  sidebar: "M2.5 3h11v10h-11zM6.5 3v10",
  plus: "M8 3.75v8.5M3.75 8h8.5",
  check: "m3.5 8.4 3.1 3.1 5.9-6.9",
  external: "M12.5 9.5v3h-9v-9h3M9.5 3.5h3v3M12.5 3.5 7.5 8.5",
  // The mark the timeline already puts in front of an attachment, so the button
  // that makes one and the line it becomes carry the same glyph.
  paperclip: "M11.5 6.5 6.75 11.25a2 2 0 0 1-2.83-2.83l5.4-5.4a3 3 0 0 1 4.24 4.24l-5.4 5.4",
  draft: "M3 13l.7-3.1L10.9 2.7l2.4 2.4-7.2 7.2zM9.8 3.8l2.4 2.4",
  pin: "M6 2h4l-.5 4 2 2h-7l2-2zM8 8v6",
  // A hub and eight spokes.
  settings:
    "M8 5.6a2.4 2.4 0 1 0 0 4.8 2.4 2.4 0 0 0 0-4.8M8 2.4v1.3M8 12.3v1.3M13.6 8h-1.3M3.7 8H2.4M11.95 4.05l-.92.92M4.97 11.03l-.92.92M11.95 11.95l-.92-.92M4.97 4.97l-.92-.92",
  // Appearance, as a drop of colour.
  droplet: "M8 2.4c2.4 2.6 3.9 4.6 3.9 6.4a3.9 3.9 0 0 1-7.8 0c0-1.8 1.5-3.8 3.9-6.4",
  // Privacy: what is kept about you, and for how long.
  shield: "M8 2.2 3.5 3.9v3.7c0 2.7 1.8 4.7 4.5 6.2 2.7-1.5 4.5-3.5 4.5-6.2V3.9z",
  // Notifications, as the bell.
  bell: "M8 2.7a3.3 3.3 0 0 1 3.3 3.3v2.5l1 2.1H3.7l1-2.1V6A3.3 3.3 0 0 1 8 2.7M6.7 12.9a1.4 1.4 0 0 0 2.6 0",
  // A muted conversation, as the bell with the stroke every mute control has
  // drawn since the first one.
  bellOff:
    "M4 11V7a4 4 0 0 1 6.5-3M12 7v4l1 1H5M7 13.5a1.2 1.2 0 0 0 2 0M2 2l12 12",
  search: "M2.5 7a4.5 4.5 0 1 0 9 0a4.5 4.5 0 1 0-9 0M10.5 10.5 14 14",
  chevronRight: "m6 4 4 4-4 4",
  arrowRight: "M3 8h10M9 4l4 4-4 4",
  more: "M4 8h.01M8 8h.01M12 8h.01",
  send: "M2 8l12-5-5 12-2-5z",
  smile: "M2.5 8a5.5 5.5 0 1 0 11 0a5.5 5.5 0 1 0-11 0M5.8 9.6a2.7 2.7 0 0 0 4.4 0M6.2 6.4h.01M9.8 6.4h.01",
  // Transfers, as an arrow into a tray: a file arriving on this machine.
  tray: "M8 2.6v6.5M5.3 6.4 8 9.1l2.7-2.7M3.2 10.6v2.4h9.6v-2.4",
  // Networks, as the globe: the servers this client dials are somewhere else.
  globe:
    "M8 2.5a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11M2.5 8h11M8 2.5c1.5 1.7 2.3 3.5 2.3 5.5S9.5 11.8 8 13.5C6.5 11.8 5.7 10 5.7 8S6.5 4.2 8 2.5",
  // Somebody in a call, as the loudspeaker they are heard through.
  voice: "M3 6h2.5L9 3v10L5.5 10H3zM11.5 5.5a3.5 3.5 0 0 1 0 5",
  // Calls: the handset, the microphone with and without its stroke, hold as
  // pause, and the handset put down.
  phone:
    "M4 2.5h2l1 3-1.5 1a7 7 0 0 0 3.5 3.5l1-1.5 3 1v2a1.5 1.5 0 0 1-1.5 1.5A10.5 10.5 0 0 1 2.5 4 1.5 1.5 0 0 1 4 2.5",
  mic: "M6 4a2 2 0 0 1 4 0v4a2 2 0 0 1-4 0zM4 8a4 4 0 0 0 8 0M8 12v2",
  micOff: "M6 4a2 2 0 0 1 4 0v4a2 2 0 0 1-4 0zM4 8a4 4 0 0 0 8 0M8 12v2M2.5 2.5l11 11",
  pause: "M6 4v8M10 4v8",
  hangUp: "M2 9.5c3.5-3 8.5-3 12 0l-1.5 2-2.5-1V9c-1.3-.4-2.7-.4-4 0v1.5l-2.5 1z",
  // Hearing the room, as headphones, and struck through when deafened.
  headphones: "M3 10V8a5 5 0 0 1 10 0v2M3 10h2v3.5H3zM11 10h2v3.5h-2z",
  headphonesOff: "M3 10V8a5 5 0 0 1 10 0v2M3 10h2v3.5H3zM11 10h2v3.5h-2zM2 2.5l12 11",
  // The camera, as a box with its lens to one side, and struck through.
  video: "M2.5 4.5h8v7h-8zM10.5 7l3-2v6l-3-2",
  videoOff: "M2.5 4.5h8v7h-8zM10.5 7l3-2v6l-3-2M2 2.5l12 11",
} as const;

export type IconName = keyof typeof PATHS;

export function Icon({ name, size = 14 }: { name: IconName; size?: number }) {
  return (
    <svg
      viewBox="0 0 16 16"
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeWidth={1.5}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      <path d={PATHS[name]} />
    </svg>
  );
}
