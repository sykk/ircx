import { useClassic } from "@/components/timeline/Classic";
import { useEffect, useState, type ReactNode } from "react";
import { Tooltip } from "@/components/common/Tooltip";
import { CallStatus } from "@/components/calls/CallStatus";
import { TransfersStatus } from "@/components/transfers/TransfersPanel";
import { useAppStore } from "@/store";
import { useNetworks } from "@/store/selectors";
import type { ConnectionStatus, Network, SaslStatus } from "@/types";
import { connectionColor, problemNetworks, useDisplayedNetwork } from "./connection";

// Mirrors `ircx_core::caps::SUPPORTED`, the set this count is measured against.
const SUPPORTED_CAPABILITY_COUNT = 20;

/** The backend reports the delay once per attempt, so the seconds are counted
 * down here and restarted whenever a new figure arrives. */
function useReconnectSeconds(status: ConnectionStatus): number | null {
  const reported = status.state === "reconnecting" ? status.detail.inSeconds : null;
  const [elapsed, setElapsed] = useState(0);
  const [counting, setCounting] = useState(reported);

  if (counting !== reported) {
    setCounting(reported);
    setElapsed(0);
  }

  useEffect(() => {
    if (reported === null) return;
    const timer = setInterval(() => setElapsed((n) => n + 1), 1000);
    return () => clearInterval(timer);
  }, [reported]);

  return reported === null ? null : Math.max(0, reported - elapsed);
}

export function StatusBar() {
  const network = useDisplayedNetwork();
  const networks = useNetworks();
  const otherProblems = problemNetworks(networks).filter(({ id }) => id !== network?.id);
  const seconds = useReconnectSeconds(network?.status ?? { state: "disconnected" });
  const dcc = useAppStore((s) => s.features.dcc);
  const calls = useAppStore((s) => s.features.calls);

  return (
    <footer
      aria-label="Connection status"
      data-ui="statusbar"
      className="flex h-[26px] shrink-0 items-center justify-between gap-3.5 border-t border-[var(--border-subtle)] bg-[var(--surface-sidebar)] px-3.5 text-[11px] text-[var(--text-muted)]"
    >
      {network ? (
        <span className="flex min-w-0 items-center gap-2">
          <Bracketed>
            <span className="flex min-w-0 items-center gap-3.5">
              <span
                className="size-[7px] shrink-0 rounded-full"
                style={{ background: connectionColor(network.status) }}
              />
              <ConnectionSummary network={network} seconds={seconds} />
            </span>
          </Bracketed>
          <NetworkProblems networks={otherProblems} />
        </span>
      ) : (
        <span className="text-[var(--text-muted)]">No network</span>
      )}

      <span className="flex shrink-0 items-center gap-3.5">
        {network && (
          <>
            <Bracketed>
              <span className="tabular-nums">
                Lag {network.lagMs === null ? "—" : `${network.lagMs}ms`}
              </span>
            </Bracketed>
            {/* Said only when it went wrong; the rest is in the connection's
                own tooltip. */}
            {network.sasl.state === "failed" && (
              <Bracketed>
                <SignInFailed message={network.sasl.detail.message} />
              </Bracketed>
            )}
          </>
        )}
        {dcc && (
          <Bracketed>
            <TransfersStatus />
          </Bracketed>
        )}
        {calls && <CallStatus />}
      </span>
    </footer>
  );
}

/** One status-bar item, in `[ ]` when a classic theme asks for it. */
function Bracketed({ children }: { children: ReactNode }) {
  const brackets = useClassic()?.brackets ?? false;
  if (!brackets) return <>{children}</>;
  // The brackets are drawn by global.css on this element, not as children of
  // it, so an item that renders nothing leaves the wrapper :empty and it goes
  // rather than drawing `[]`.
  return (
    <span data-ui="status-item" className="flex min-w-0 items-center">
      {children}
    </span>
  );
}

function NetworkProblems({ networks }: { networks: Network[] }) {
  if (networks.length === 0) return null;
  const first = networks[0]!;
  const visible =
    first.status.state === "failed"
      ? `${first.host} failed`
      : `${first.host} reconnecting`;
  const detail = networks
    .map((network) => {
      if (network.status.state === "failed") {
        return `${network.name}: ${network.status.detail.message}`;
      }
      if (network.status.state === "reconnecting") {
        return `${network.name}: retrying in ${network.status.detail.inSeconds}s`;
      }
      return network.name;
    })
    .join("; ");

  return (
    <Tooltip label={detail} placement="top">
      <span
        tabIndex={0}
        className="shrink-0"
        style={{ color: connectionColor(first.status) }}
        aria-label={`Other network problems: ${detail}`}
      >
        · {visible}
        {networks.length > 1 ? ` +${networks.length - 1}` : ""}
      </span>
    </Tooltip>
  );
}

function ConnectionSummary({
  network,
  seconds,
}: {
  network: Network;
  seconds: number | null;
}): ReactNode {
  const where = `${network.host}:${network.port}`;

  switch (network.status.state) {
    case "connected":
      return (
        <Tooltip label={sessionDetail(network)} placement="top">
          <span
            tabIndex={0}
            aria-label={`Connected to ${where}, ${network.tls ? "TLS" : "no TLS"}. ${sessionDetail(network)}`}
            className="truncate"
          >
            Connected to {where}{" "}
            {network.tls ? "(TLS)" : <span className="text-[var(--warning)]">(no TLS)</span>}
          </span>
        </Tooltip>
      );
    case "connecting":
      return <span className="truncate">Connecting to {where}</span>;
    case "registering":
      return <span className="truncate">Registering with {where}</span>;
    case "reconnecting":
      return <span className="truncate">Reconnecting to {where} in {seconds ?? 0}s</span>;
    // The sentences core writes are longer than this line, so the summary says
    // which network failed and the tooltip holds why.
    case "failed":
      return (
        <Tooltip label={network.status.detail.message} placement="top">
          <span
            tabIndex={0}
            aria-label={`${where} failed: ${network.status.detail.message}`}
            className="text-[var(--danger)]"
          >
            {where} failed
          </span>
        </Tooltip>
      );
    case "disconnected":
      return (
        <span className="truncate text-[var(--text-muted)]">Not connected to {where}</span>
      );
  }
}

function SignInFailed({ message }: { message: string }) {
  return (
    <Tooltip label={`SASL failed: ${message}`} placement="top">
      <span tabIndex={0} aria-label={`SASL failed: ${message}`} className="text-[var(--danger)]">
        not signed in
      </span>
    </Tooltip>
  );
}

/** Who the server has the reader signed in as, and what it can do. */
function sessionDetail(network: Network): string {
  const { sasl, capsEnabled: caps } = network;
  const offered = `${caps.length} of ${SUPPORTED_CAPABILITY_COUNT} capabilities${
    caps.length === 0 ? "" : `: ${[...caps].sort().join(", ")}`
  }`;
  return `${saslWords(sasl)}. ${offered}`;
}

function saslWords(status: SaslStatus): string {
  switch (status.state) {
    case "authenticated": {
      const { account, refused } = status.detail;
      return refused === null
        ? `Signed in as ${account}`
        : `Signed in as ${account}. ${refused}`;
    }
    case "inProgress":
      return "Signing in";
    case "failed":
      return "Not signed in";
    // Nothing failed and nothing is signed in: the user did not ask to be.
    case "notConfigured":
      return "No account";
  }
}
