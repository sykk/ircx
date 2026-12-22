import { useEffect, useRef, useState } from "react";
import { SecondaryButton } from "@/components/onboarding/fields";
import { ipc, reasonOr } from "@/lib/ipc";

/** Opens the chosen microphone on its own and shows how loud it hears, so a
 * wrong or silent device shows up before a call rather than in one. Nothing
 * is played back, so there is no echo to fear and no headphones needed. */
export function MicrophoneTest({ input }: { input: string | null }) {
  const [level, setLevel] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const stop = useRef<(() => void) | null>(null);

  // Stops a test still running when the page closes or the choice changes.
  useEffect(
    () => () => {
      stop.current?.();
    },
    [input],
  );

  const start = () => {
    setError(null);
    setLevel(0);
    stop.current = ipc.testMicrophone(
      input,
      (heard) => setLevel(heard < 0 ? null : heard),
      (reason) => {
        setLevel(null);
        setError(reasonOr(reason, "The microphone could not be opened"));
      },
    );
  };

  const testing = level !== null;
  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex items-center gap-3">
        <SecondaryButton
          onClick={() => {
            if (testing) {
              stop.current?.();
              setLevel(null);
            } else {
              start();
            }
          }}
        >
          {testing ? "Stop" : "Test microphone"}
        </SecondaryButton>
        <div
          role="meter"
          aria-label="Microphone level"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round((level ?? 0) * 100)}
          className="h-1.5 flex-1 overflow-hidden rounded-full bg-[var(--surface-active)]"
        >
          <div
            className="h-full rounded-full bg-[var(--accent)] transition-[width] duration-75"
            style={{ width: `${Math.round((level ?? 0) * 100)}%` }}
          />
        </div>
      </div>
      <p className="text-[11px] text-[var(--text-muted)]">
        {error ??
          (testing
            ? "Say something: the bar should move with your voice."
            : "Listens for fifteen seconds. Nothing is recorded or played back.")}
      </p>
    </div>
  );
}
