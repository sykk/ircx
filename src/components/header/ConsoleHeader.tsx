import clsx from "clsx";
import { useAppStore } from "@/store";
import type { ViewId } from "@/store/types";
import type { Network } from "@/types";
import { ClosePaneButton } from "./ClosePaneButton";
import { HeaderButton } from "./HeaderButton";
import { WireIcon } from "./icons";

interface Props {
  view: ViewId | null;
  network: Network;
  /** Whether the pane is showing the raw protocol log rather than the console. */
  raw: boolean;
  onToggleRaw: () => void;
}

export function ConsoleHeader({ view, network, raw, onToggleRaw }: Props) {
  const focused = useAppStore((s) => s.viewOrder.length < 2 || s.activeViewId === view);

  return (
    <header className="flex h-12 shrink-0 items-center gap-3 border-b border-[var(--border-subtle)] bg-[var(--surface-base)] pr-3 pl-6">
      <h1
        className={clsx(
          "shrink-0 text-[15px] font-semibold",
          focused ? "text-[var(--text-primary)]" : "text-[var(--text-muted)]",
        )}
      >
        {network.name}
      </h1>
      <span className="min-w-0 truncate text-[12px] text-[var(--text-muted)]">
        {raw ? "raw protocol" : `${network.host}:${network.port}`}
      </span>

      <div className="ml-auto flex shrink-0 items-center gap-1">
        <HeaderButton
          label="Raw protocol log"
          title={`Raw protocol log for ${network.name}`}
          pressed={raw}
          onClick={onToggleRaw}
        >
          <WireIcon size={15} />
        </HeaderButton>

        <ClosePaneButton view={view} />
      </div>
    </header>
  );
}
