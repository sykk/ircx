import { useCallback, useEffect, useRef, useState } from "react";
import { rendererFor, readPicture, type Renderer } from "@/lib/callVideo";
import { ipc } from "@/lib/ipc";
import { nickColor } from "@/lib/nickColor";
import { useAppStore } from "@/store";
import { targetKey } from "@/store/keys";
import { useNetwork } from "@/store/selectors";
import type { VoiceRoom } from "@/types";

/** How long without a picture before someone's camera counts as off. */
const STILL_FOR = 1500;
const OWN = "\0own";

/** The pictures of the voice room the reader is in, above the conversation:
 * one tile for each camera that is on, the reader's own first. Nothing at all
 * while no camera is. */
export function RoomStage({ network, channel }: { network: string; channel: string }) {
  const room = useAppStore((s) =>
    s.features.calls ? s.voiceRooms[targetKey(network, channel)] : undefined,
  );
  return room?.joined ? <Stage room={room} /> : null;
}

function Stage({ room }: { room: VoiceRoom }) {
  const own = useNetwork(room.network)?.currentNick ?? "you";
  const renderers = useRef(new Map<string, Renderer>());
  const lastSeen = useRef(new Map<string, number>());
  const [seeing, setSeeing] = useState<ReadonlySet<string>>(new Set());
  const attach = useCallback((tile: string, canvas: HTMLCanvasElement | null) => {
    renderers.current.get(tile)?.dispose();
    if (canvas === null) renderers.current.delete(tile);
    else renderers.current.set(tile, rendererFor(canvas));
  }, []);

  useEffect(() => {
    const drawn = renderers.current;
    const seen = lastSeen.current;
    const stop = ipc.watchCallVideo(room.network, room.channel, (buffer) => {
      const picture = readPicture(buffer);
      if (picture === null) return;
      const tile = picture.own ? OWN : picture.from;
      if (tile === null) return;
      drawn.get(tile)?.draw(picture);
      if (!seen.has(tile)) setSeeing((now) => new Set(now).add(tile));
      seen.set(tile, performance.now());
    });
    const still = window.setInterval(() => {
      const now = performance.now();
      let changed = false;
      for (const [tile, at] of seen) {
        if (now - at > STILL_FOR) {
          seen.delete(tile);
          changed = true;
        }
      }
      if (changed) setSeeing(new Set(seen.keys()));
    }, 500);
    return () => {
      window.clearInterval(still);
      stop();
      seen.clear();
    };
  }, [room.network, room.channel]);

  const tiles = [
    { tile: OWN, nick: own, speaking: false, shown: room.camera && seeing.has(OWN) },
    ...room.people.flatMap((person) =>
      person.video === null
        ? []
        : [
            {
              tile: person.video,
              nick: person.nick,
              speaking: person.speaking,
              shown: seeing.has(person.video),
            },
          ],
    ),
  ];
  const any = tiles.some((tile) => tile.shown);

  return (
    <div
      data-ui="room-stage"
      aria-label={`Cameras in ${room.channel}`}
      role="group"
      className={
        any
          ? "flex shrink-0 justify-center gap-2 border-b border-[var(--border-subtle)] bg-[var(--surface-base)] px-6 py-2"
          : "hidden"
      }
    >
      {tiles.map(({ tile, nick, speaking, shown }) => (
        <Tile
          key={tile}
          tile={tile}
          nick={tile === OWN ? `${nick} (you)` : nick}
          colour={nickColor(nick)}
          speaking={speaking}
          shown={shown}
          attach={attach}
        />
      ))}
    </div>
  );
}

function Tile({
  tile,
  nick,
  colour,
  speaking,
  shown,
  attach,
}: {
  tile: string;
  nick: string;
  colour: string;
  speaking: boolean;
  shown: boolean;
  attach: (tile: string, canvas: HTMLCanvasElement | null) => void;
}) {
  // Kept mounted while hidden, so a camera coming back draws at once.
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    attach(tile, ref.current);
    return () => attach(tile, null);
  }, [tile, attach]);
  return (
    <div
      data-ui="room-tile"
      className="relative aspect-video max-w-[214px] min-w-0 flex-1 basis-0 overflow-hidden rounded-[var(--radius-md)] bg-[var(--surface-raised)]"
      style={{
        display: shown ? "block" : "none",
        outline: speaking ? "2px solid var(--accent)" : "none",
      }}
    >
      <canvas
        ref={ref}
        role="img"
        aria-label={`${nick}'s camera`}
        className="size-full object-cover"
      />
      <span
        className="absolute bottom-1.5 left-1.5 flex h-5 max-w-[80%] items-center rounded-full bg-[var(--surface-sidebar)] px-[7px] text-[11px]"
        style={{ color: colour }}
      >
        <span className="truncate">{nick}</span>
      </span>
    </div>
  );
}
