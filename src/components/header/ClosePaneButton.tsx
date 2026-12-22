import { Icon } from "@/components/common/Icon";
import { useAppStore } from "@/store";
import type { ViewId } from "@/store/types";
import { HeaderButton } from "./HeaderButton";

/** Drawn only once the window is split, for the reason the focus indicator is. */
export function ClosePaneButton({ view }: { view: ViewId | null }) {
  const split = useAppStore((s) => s.viewOrder.length > 1);
  const closeView = useAppStore((s) => s.closeView);

  if (!split || view === null) return null;

  return (
    <HeaderButton label="Close pane" title="Close pane (Ctrl+W)" onClick={() => closeView(view)}>
      <Icon name="close" size={16} />
    </HeaderButton>
  );
}
