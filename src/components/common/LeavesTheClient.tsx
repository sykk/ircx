import { Icon } from "./Icon";

/** The mark on a link that leaves ircx. */
export function LeavesTheClient() {
  return (
    <span
      className="ml-1 inline-flex translate-y-px align-baseline"
      style={{ color: "var(--accent)" }}
    >
      <Icon name="external" size={11} />
    </span>
  );
}

/** What a screen reader is told instead of the arrow. */
export function leavingLabel(destination: string): string {
  return `${destination}, opens in your browser`;
}
