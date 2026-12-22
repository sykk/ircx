import clsx from "clsx";
import { Icon, type IconName } from "@/components/common/Icon";

/** How a call control reads: `on` for something the reader started, `off` for
 * a microphone or camera that is not being sent. */
export type Tone = "plain" | "on" | "off" | "danger";

const TONES: Record<Tone, string> = {
  plain: "bg-[var(--surface-active)] text-[var(--text-primary)] hover:bg-[var(--surface-hover)]",
  on: "bg-[var(--accent-muted)] text-[var(--accent)] hover:bg-[var(--surface-hover)]",
  off: "bg-[var(--surface-active)] text-[var(--danger)] hover:bg-[var(--surface-hover)]",
  danger: "bg-[var(--danger)] text-[var(--text-inverse)]",
};

/** One of a call's controls. The label says what pressing it does, so it
 * changes with the state rather than being announced as pressed. */
export function RoundButton({
  icon,
  label,
  tone = "plain",
  large = false,
  disabled = false,
  onClick,
}: {
  icon: IconName;
  label: string;
  tone?: Tone;
  large?: boolean;
  disabled?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      disabled={disabled}
      onClick={onClick}
      className={clsx(
        "flex shrink-0 items-center justify-center rounded-full disabled:cursor-not-allowed disabled:opacity-[var(--disabled-opacity)]",
        large ? "size-10" : "size-9",
        TONES[tone],
      )}
    >
      <Icon name={icon} size={16} />
    </button>
  );
}
