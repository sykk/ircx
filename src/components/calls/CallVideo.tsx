import { useEffect, useRef, useState } from "react";
import { rendererFor, readPicture } from "@/lib/callVideo";
import { ipc } from "@/lib/ipc";
import type { Call } from "@/types";

/** How long without a picture before the other side's camera counts as off. */
const STILL_FOR = 1500;

/** A video call's pictures: the other side filling the tile, and this side's
 * camera small in its corner. Where no picture is coming, the tile shows the
 * person's name instead, as a voice call does. */
export function CallVideo({ call, colour }: { call: Call; colour: string }) {
  const remote = useRef<HTMLCanvasElement>(null);
  const own = useRef<HTMLCanvasElement>(null);
  const [seeing, setSeeing] = useState(false);

  useEffect(() => {
    if (remote.current === null || own.current === null) return;
    const theirs = rendererFor(remote.current);
    const mine = rendererFor(own.current);
    let lastSeen = 0;
    const stop = ipc.watchCallVideo(call.network, call.id, (buffer) => {
      const picture = readPicture(buffer);
      if (picture === null) return;
      if (picture.own) {
        mine.draw(picture);
      } else {
        theirs.draw(picture);
        lastSeen = performance.now();
        setSeeing(true);
      }
    });
    const still = window.setInterval(() => {
      if (performance.now() - lastSeen > STILL_FOR) setSeeing(false);
    }, 500);
    return () => {
      window.clearInterval(still);
      stop();
      theirs.dispose();
      mine.dispose();
    };
  }, [call.network, call.id]);

  return (
    <>
      <canvas
        ref={remote}
        data-ui="call-video"
        aria-hidden="true"
        className="absolute inset-0 size-full rounded-[var(--radius-md)] object-cover"
        style={{ visibility: seeing ? "visible" : "hidden" }}
      />
      {!seeing && (
        <span className="relative text-[18px] font-semibold" style={{ color: colour }}>
          {call.peer}
        </span>
      )}
      <canvas
        ref={own}
        data-ui="call-self-view"
        aria-label="Your camera"
        role="img"
        className="absolute right-2 bottom-2 w-24 rounded-[var(--radius-sm)] border bg-[var(--surface-raised)]"
        style={{
          aspectRatio: "16 / 9",
          display: call.camera ? "block" : "none",
          borderColor: "var(--border-strong)",
          outline: call.speaking && call.state === "active" ? "2px solid var(--accent)" : "none",
        }}
      />
    </>
  );
}
