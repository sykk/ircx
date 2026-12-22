import { useEffect, useState } from "react";

/** The time, moved on once a minute, so "4m ago" does not stay 4m all day.
 * Each user ticks on its own: a hidden sidebar costs one timer, not a re-render
 * of the window. */
export function useMinuteClock(): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 60_000);
    return () => clearInterval(timer);
  }, []);
  return now;
}
