import { useState, type FormEvent } from "react";
import { useAnnounce } from "@/hooks/useAnnounce";
import { ipc } from "@/lib/ipc";
import type { RoomServer } from "@/types";

const LAST_KEY = "ircx.roomServer";

/** The server this reader last put a room on, on this network. */
function lastServer(network: string): RoomServer | null {
  try {
    const all = JSON.parse(localStorage.getItem(LAST_KEY) ?? "{}") as Record<string, RoomServer>;
    return all[network] ?? null;
  } catch {
    return null;
  }
}

function rememberServer(network: string, server: RoomServer) {
  try {
    const all = JSON.parse(localStorage.getItem(LAST_KEY) ?? "{}") as Record<string, RoomServer>;
    localStorage.setItem(LAST_KEY, JSON.stringify({ ...all, [network]: server }));
  } catch {
    localStorage.setItem(LAST_KEY, JSON.stringify({ [network]: server }));
  }
}

/** How an op gives a channel its voice room: peer to peer for a few people,
 * or on a LiveKit server whose room bot hands out the way in. */
export function VoiceSetup({
  network,
  channel,
  onDone,
}: {
  network: string;
  channel: string;
  onDone: () => void;
}) {
  const last = lastServer(network);
  const [onServer, setOnServer] = useState(last !== null);
  const [url, setUrl] = useState(last?.url ?? "");
  const [bot, setBot] = useState(last?.bot ?? "");
  const [guests, setGuests] = useState(last?.guests ?? false);
  const [error, setError] = useState<string | null>(null);
  useAnnounce(error);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setError(null);
    const server: RoomServer | null = onServer
      ? { url: url.trim(), bot: bot.trim() || null, guests }
      : null;
    try {
      await ipc.setChannelVoice(network, channel, true, server);
      if (server !== null) rememberServer(network, server);
      onDone();
    } catch (reason) {
      setError(typeof reason === "string" ? reason : "The voice room could not be set up.");
    }
  };

  const field =
    "min-w-0 rounded-[var(--radius-sm)] border border-[var(--border-default)] bg-[var(--surface-raised)] px-2 py-1 text-[var(--text-primary)] placeholder:text-[var(--text-muted)]";

  return (
    <form
      onSubmit={(event) => void submit(event)}
      aria-label={`Voice room for ${channel}`}
      data-ui="voice-setup"
      className="flex flex-col gap-2 p-1 text-[var(--text-secondary)]"
    >
      <fieldset className="flex flex-col gap-1">
        <legend className="pb-1 text-[var(--text-primary)]">Voice room for {channel}</legend>
        <label className="flex items-start gap-2">
          <input
            type="radio"
            name="voice-kind"
            checked={!onServer}
            onChange={() => setOnServer(false)}
            className="mt-[3px]"
          />
          <span>
            Peer to peer
            <span className="block text-[11px] text-[var(--text-muted)]">
              Up to five people; everyone sees each other's address
            </span>
          </span>
        </label>
        <label className="flex items-start gap-2">
          <input
            type="radio"
            name="voice-kind"
            checked={onServer}
            onChange={() => setOnServer(true)}
            className="mt-[3px]"
          />
          <span>
            On a LiveKit server
            <span className="block text-[11px] text-[var(--text-muted)]">
              Any size, end-to-end encrypted; +m and +v decide who talks
            </span>
          </span>
        </label>
      </fieldset>

      {onServer && (
        <div className="flex flex-col gap-1.5">
          <input
            autoFocus
            required
            value={url}
            onChange={(event) => setUrl(event.target.value)}
            aria-label="LiveKit server address"
            placeholder="wss://livekit.example.org"
            className={field}
          />
          <input
            value={bot}
            onChange={(event) => setBot(event.target.value)}
            aria-label="Room bot's nick"
            placeholder="Room bot's nick (rooms)"
            className={field}
          />
          <label className="flex items-center gap-2">
            <input
              type="checkbox"
              checked={guests}
              onChange={(event) => setGuests(event.target.checked)}
            />
            Let people without an account join
          </label>
        </div>
      )}

      <button
        type="submit"
        className="rounded-[var(--radius-sm)] bg-[var(--accent)] px-2 py-1 text-[var(--text-inverse)] hover:bg-[var(--accent-hover)]"
      >
        Give {channel} a voice room
      </button>
      {error !== null && (
        <p role="alert" className="text-[var(--danger)]">
          {error}
        </p>
      )}
    </form>
  );
}
