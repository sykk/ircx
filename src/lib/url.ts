/** How much of the tail is worth reading. */
const TAIL_MAX = 28;

interface LinkLabel {
  /** Host and port, verbatim and never elided. */
  host: string;
  /** Path, query and fragment. */
  tail: string;
}

/** A URL split into the part that settles where it goes and the part that does
 * not, so the host can be printed first and at full weight. */
export function describeUrl(raw: string): LinkLabel | null {
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    return null;
  }
  if (url.hostname === "") return null;

  const host = url.port === "" ? url.hostname : `${url.hostname}:${url.port}`;
  const rest = `${url.pathname}${url.search}${url.hash}`;
  const tail = rest === "/" ? "" : rest;
  if (tail.length <= TAIL_MAX) return { host, tail };

  // The last segment is the one that usually names the thing.
  const last = url.pathname.split("/").filter(Boolean).at(-1) ?? "";
  const kept = last.length > TAIL_MAX - 3 ? `${last.slice(0, TAIL_MAX - 4)}…` : last;
  return { host, tail: `/…/${kept}` };
}
