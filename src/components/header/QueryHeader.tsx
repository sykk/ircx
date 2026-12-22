import { useState, type ReactNode } from "react";
import clsx from "clsx";
import { Icon } from "@/components/common/Icon";
import { callAction, callCommands, canCarryCalls, liveCallWith } from "@/lib/calls";
import { ipc } from "@/lib/ipc";
import { sendFileTo } from "@/lib/transfers";
import { useAppStore } from "@/store";
import { targetKey, sameTarget } from "@/store/keys";
import { useNetwork, useQueryForView } from "@/store/selectors";
import type { ViewId } from "@/store/types";
import { useAnnounce } from "@/hooks/useAnnounce";
import { ClosePaneButton } from "./ClosePaneButton";
import { HeaderButton } from "./HeaderButton";

/** What a private conversation is called, and what can be done with it. */
export function QueryHeader({ view }: { view: ViewId | null }) {
  const query = useQueryForView(view);
  const network = useNetwork(query?.network);
  // The nick carries the focus indicator, so an unfocused pane reads a step
  // quieter.
  const focused = useAppStore((s) => s.viewOrder.length < 2 || s.activeViewId === view);
  const dcc = useAppStore((s) => s.features.dcc);
  const calls = useAppStore((s) => s.features.calls);
  const inCall = useAppStore((s) =>
    query === undefined ? false : liveCallWith(s.calls, query.network, query.nick) !== undefined,
  );
  const ignored = useAppStore((s) => (query ? (s.ignored[query.network] ?? EMPTY) : EMPTY));
  const openSearch = useAppStore((s) => s.openSearch);
  const clearBuffer = useAppStore((s) => s.clearBuffer);
  const openSetup = useAppStore((s) => s.openSetup);

  const [menuOpen, setMenuOpen] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useAnnounce(error);

  if (query === undefined) return null;

  const isIgnored = ignored.some((nick) => sameTarget(nick, query.nick));

  const run = async (input: string) => {
    setMenuOpen(false);
    setError(null);
    try {
      const outcome = await ipc.submitInput(query.network, query.nick, input);
      if (outcome.kind === "rejected") setError(outcome.value);
    } catch (reason) {
      setError(typeof reason === "string" ? reason : "The command could not be sent.");
    }
  };

  const sendFile = async () => {
    setMenuOpen(false);
    setError(null);
    try {
      await sendFileTo(query.network, query.nick);
    } catch (reason) {
      setError(typeof reason === "string" ? reason : "The file could not be offered.");
    }
  };

  return (
    <header className="contents">
      <div
        data-ui="query-header-row"
        className="col-start-1 row-start-1 flex h-12 min-w-0 items-center gap-3 border-b border-[var(--border-subtle)] bg-[var(--surface-base)] pr-3 pl-6"
      >
        <h1
          className={clsx(
            "min-w-0 shrink truncate text-[15px] font-semibold",
            focused ? "text-[var(--text-primary)]" : "text-[var(--text-muted)]",
          )}
        >
          {query.nick}
        </h1>
        {/* Said in the sidebar's terms, and meaning what it means there: not
            heard from since a quit was seen, rather than known to be away. */}
        <span className="flex min-w-0 items-center gap-1.5 text-[12px] text-[var(--text-muted)]">
          <span
            className="size-1.5 shrink-0 rounded-full"
            style={{
              background: query.online
                ? "var(--state-connected)"
                : "var(--state-disconnected)",
            }}
          />
          <span className="truncate">
            {query.online ? "online" : "offline"}
            {network && ` · ${network.name}`}
          </span>
        </span>

        <div className="ml-auto flex shrink-0 items-center gap-3">
          {/* Only where the network carries what a call needs, and not while
              there is a call with this person already: the panel has it. */}
          {calls && !inCall && canCarryCalls(network) && (
            <HeaderButton
              label={`Call ${query.nick}`}
              onClick={() =>
                void callAction(() => callCommands.start(query.network, query.nick)).then(setError)
              }
            >
              <Icon name="phone" size={15} />
            </HeaderButton>
          )}
          {calls && !inCall && canCarryCalls(network) && (
            <HeaderButton
              label={`Video call ${query.nick}`}
              onClick={() =>
                void callAction(() => callCommands.start(query.network, query.nick, true)).then(
                  setError,
                )
              }
            >
              <Icon name="video" size={15} />
            </HeaderButton>
          )}
          <HeaderButton label={`Search ${query.nick}`} onClick={() => openSearch()}>
            <Icon name="search" size={15} />
          </HeaderButton>

          <div
            className="relative"
            onKeyDown={(event) => {
              if (event.key !== "Escape") return;
              event.stopPropagation();
              setMenuOpen(false);
            }}
          >
            <HeaderButton
              label="More actions"
              expanded={menuOpen}
              onClick={() => setMenuOpen((open) => !open)}
            >
              <Icon name="more" size={15} />
            </HeaderButton>

            {menuOpen && (
              <div
                role="menu"
                aria-label={`${query.nick} actions`}
                className="absolute top-full right-0 z-20 mt-1 w-56 rounded-[var(--radius-md)] border border-[var(--border-default)] bg-[var(--surface-overlay)] p-1 shadow-[var(--shadow-overlay)]"
              >
                {/* Whois and ignoring reach a person through the member list
                    everywhere else, and a query has no member list. Without
                    these there is no way to either from inside the
                    conversation they are about. */}
                <MenuItem onClick={() => void run(`/whois ${query.nick}`)}>Whois</MenuItem>
                {dcc && <MenuItem onClick={() => void sendFile()}>Send a file…</MenuItem>}
                <MenuItem
                  onClick={() =>
                    void run(`${isIgnored ? "/unignore" : "/ignore"} ${query.nick}`)
                  }
                >
                  {isIgnored ? "Stop ignoring" : "Ignore"}
                </MenuItem>
                <MenuItem
                  onClick={() => {
                    setMenuOpen(false);
                    openSetup(query.network);
                  }}
                >
                  {network ? `${network.name} settings` : "Network settings"}
                </MenuItem>
                <MenuItem
                  onClick={() => {
                    setMenuOpen(false);
                    clearBuffer(targetKey(query.network, query.nick));
                  }}
                >
                  Clear buffer
                </MenuItem>
              </div>
            )}
          </div>

          <ClosePaneButton view={view} />
        </div>
      </div>

      {error !== null && (
        <p
          role="alert"
          data-ui="query-header-error"
          className="col-start-1 row-start-2 border-b border-[var(--border-default)] bg-[var(--surface-raised)] px-3 py-1.5 text-[var(--danger)]"
        >
          {error}
        </p>
      )}
    </header>
  );
}

/** Shared so an absent lookup returns one stable reference, not a fresh array. */
const EMPTY: string[] = [];

function MenuItem({ onClick, children }: { onClick: () => void; children: ReactNode }) {
  return (
    <button
      type="button"
      role="menuitem"
      onClick={onClick}
      className="w-full rounded-[var(--radius-sm)] px-2 py-1 text-left text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
    >
      {children}
    </button>
  );
}
