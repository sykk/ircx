import { Icon } from "@/components/common/Icon";
import { liveCalls, stateWords, useCallClock } from "@/lib/calls";
import { useAppStore } from "@/store";
import type { Call } from "@/types";

/** The call in the status bar, so it stays in view whatever pane is showing.
 * Clicking it opens the conversation the call is in. */
export function CallStatus() {
  const call = useAppStore((s) => liveCalls(s.calls)[0]);
  if (call === undefined) return null;
  return <Segment call={call} />;
}

function Segment({ call }: { call: Call }) {
  const showCall = useAppStore((s) => s.showCall);
  const elapsed = useCallClock(call);
  const words =
    elapsed !== null && (call.state === "active" || call.state === "onHold")
      ? `Call with ${call.peer} · ${elapsed}${call.state === "onHold" ? " · on hold" : ""}`
      : call.state === "incoming"
        ? stateWords(call.state, call.peer)
        : `${stateWords(call.state, call.peer)} ${call.peer}`;
  return (
    <button
      type="button"
      data-ui="call-status"
      onClick={() => showCall(call)}
      className="flex items-center gap-[5px] text-[var(--accent)] hover:underline"
    >
      <Icon name="phone" size={12} />
      <span className="tabular-nums">{words}</span>
    </button>
  );
}
