const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** How long ago `timestamp` was, as short as a sidebar or roster has room for:
 * `now`, `4m`, `2h`, `yday`, then the date. Calendar days decide `yday`, so a
 * line from 23:50 read at 00:10 is yesterday's, not twenty minutes old. */
export function shortAgo(timestamp: string, now: number): string {
  const at = Date.parse(timestamp);
  if (!Number.isFinite(at)) return "";
  const gap = Math.max(0, now - at);
  if (gap < MINUTE) return "now";
  if (gap < HOUR) return `${Math.floor(gap / MINUTE)}m`;

  const then = new Date(at);
  const today = new Date(now);
  const sameDay = then.toDateString() === today.toDateString();
  if (sameDay) return `${Math.floor(gap / HOUR)}h`;
  const yesterday = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1);
  if (then.toDateString() === yesterday.toDateString()) return "yday";
  if (gap < 7 * DAY) return then.toLocaleDateString(undefined, { weekday: "short" });
  return then.toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

/** The same, written out for a screen reader or a tooltip. */
export function longAgo(timestamp: string, now: number): string {
  const short = shortAgo(timestamp, now);
  if (short === "now") return "just now";
  if (short === "yday") return "yesterday";
  const minutes = /^(\d+)m$/.exec(short);
  if (minutes) return `${minutes[1]} minute${minutes[1] === "1" ? "" : "s"} ago`;
  const hours = /^(\d+)h$/.exec(short);
  if (hours) return `${hours[1]} hour${hours[1] === "1" ? "" : "s"} ago`;
  return short;
}
