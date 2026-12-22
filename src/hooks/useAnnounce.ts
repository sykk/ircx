import { useEffect } from "react";
import { ipc } from "@/lib/ipc";

/** Says `message` to a screen reader whenever it becomes something new. */
export function useAnnounce(message: string | null | undefined): void {
  useEffect(() => {
    if (!message) return;
    // Nothing the announcement does may reach the render.
    void Promise.resolve()
      .then(() => ipc.announce(message))
      .catch(() => {});
  }, [message]);
}
