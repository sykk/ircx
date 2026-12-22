import { useEffect, useRef, useState } from "react";
import clsx from "clsx";
import { CallPanel } from "@/components/calls/CallPanel";
import { IncomingCall } from "@/components/calls/IncomingCall";
import { RoomStage } from "@/components/calls/RoomStage";
import { Composer } from "@/components/composer/Composer";
import { ContextPanel } from "@/components/drawer/ContextPanel";
import { ChannelHeader } from "@/components/header/ChannelHeader";
import { QueryHeader } from "@/components/header/QueryHeader";
import { Timeline } from "@/components/timeline/Timeline";
import { useAppStore } from "@/store";
import { isPanelShown, liveCallWith } from "@/lib/calls";
import { useChannelForView, useQueryForView, useView } from "@/store/selectors";
import type { ViewId } from "@/store/types";
import { SERVER_TARGET } from "@/types";
import { ServerConsole } from "./ServerConsole";

/** One split: its own target, scroll position, and draft. */
export function ChatPane({ view }: { view: ViewId | null }) {
  const pane = useView(view);
  const channel = useChannelForView(view);
  const query = useQueryForView(view);
  // A query has no member list, so its column is the call's while there is one.
  const call = useAppStore((s) =>
    query === undefined ? undefined : liveCallWith(s.calls, query.network, query.nick),
  );
  const callShown = useAppStore((s) => call !== undefined && isPanelShown(s, call));
  const focusView = useAppStore((s) => s.focusView);
  const split = useAppStore((s) => s.viewOrder.length > 1);
  const active = useAppStore((s) => s.activeViewId === view);
  // The roster belongs to this conversation, so it is drawn here rather than in
  // a shared sidebar deciding which pane to point at.
  const hidden = useAppStore((s) => (view ? s.rosterHidden[view] === true : true));
  const ref = useRef<HTMLElement>(null);
  const conversation = pane?.network ? `${pane.network}\0${pane.target}` : null;
  const [catchUpFor, setCatchUpFor] = useState<string | null>(null);
  const catchUp = conversation !== null && catchUpFor === conversation;

  // A pane opened by a split arrives focused, so the caret follows into it.
  const opened = useRef(true);
  useEffect(() => {
    if (!opened.current) return;
    opened.current = false;
    if (active && split) ref.current?.querySelector("textarea")?.focus();
  }, [active, split]);

  const focus = () => {
    if (view) focusView(view);
  };

  // The console is a pane on the network rather than on a conversation: no
  // members, no drafts, nobody to report typing to.
  const consoleFor = pane?.network && pane.target === SERVER_TARGET ? pane.network : null;
  const name = consoleFor ? `${consoleFor} console` : pane?.target || pane?.network || "Empty";

  return (
    <section
      ref={ref}
      data-view={view ?? undefined}
      data-ui="pane"
      aria-label={`${name} pane`}
      onPointerDownCapture={focus}
      onFocusCapture={focus}
      className={clsx(
        // A container so the roster can answer to this pane's width rather than
        // the window's.
        "@container flex h-full min-h-0 min-w-0",
        // The rule is the focus indicator and only earns its pixel once there
        // is more than one pane to tell apart.
        split &&
          (active
            ? "border-t border-[var(--border-strong)]"
            : "border-t border-transparent"),
      )}
    >
      {consoleFor ? (
        <div className="relative flex min-h-0 min-w-0 flex-1 flex-col">
          <ServerConsole view={view} network={consoleFor} />
          {active && <IncomingCall />}
        </div>
      ) : (
        <div className="grid min-h-0 min-w-0 flex-1 grid-cols-[minmax(0,1fr)_auto] grid-rows-[auto_auto_minmax(0,1fr)_auto]">
          {/* Each draws nothing for the other's kind of conversation, so the
              two are mutually exclusive without the pane having to know which
              it is holding. */}
          <ChannelHeader
            view={view}
            catchUp={catchUp}
            onCatchUp={() => setCatchUpFor(catchUp ? null : conversation)}
          />
          <QueryHeader view={view} />
          <div className="relative col-start-1 row-start-3 flex min-h-0 min-w-0 flex-col">
            {channel !== undefined && (
              <RoomStage network={channel.network} channel={channel.name} />
            )}
            <div className="relative min-h-0 flex-1">
              <Timeline view={view} catchUp={catchUp} />
            </div>
            {active && <IncomingCall />}
          </div>
          {!hidden && channel !== undefined && (
            <div data-ui="roster-column" className="col-start-2 row-start-1 row-end-5 min-h-0">
              <ContextPanel view={view} />
            </div>
          )}
          {call !== undefined && callShown && (
            <div data-ui="call-column" className="col-start-2 row-start-1 row-end-5 min-h-0">
              <CallPanel call={call} />
            </div>
          )}
          <div className="col-start-1 row-start-4 min-w-0">
            <Composer view={view} />
          </div>
        </div>
      )}
    </section>
  );
}
