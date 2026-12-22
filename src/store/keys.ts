/** Composite map keys, joined on NUL: it cannot occur in a network id or an IRC target. */
const SEP = "\0";

export type TargetKey = string & { readonly __brand: "TargetKey" };

/** Folded, because this is an identity map and IRC target identity ignores case. */
export function targetKey(network: string, target: string): TargetKey {
  return `${network}${SEP}${target.toLowerCase()}` as TargetKey;
}

/** A call's place in the store. */
export function callKey(network: string, id: string): string {
  return `${network}${SEP}${id}`;
}

/** What every key belonging to `network` begins with. */
export function networkPrefix(network: string): string {
  return `${network}${SEP}`;
}

export function splitTargetKey(key: TargetKey): { network: string; target: string } {
  const at = key.indexOf(SEP);
  return { network: key.slice(0, at), target: key.slice(at + 1) };
}

/** IRC target comparison is case-insensitive; the server's casing is display-only. */
export function sameTarget(a: string, b: string): boolean {
  return a.toLowerCase() === b.toLowerCase();
}
