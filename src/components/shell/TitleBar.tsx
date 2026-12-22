import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { IconButton } from "@/components/common/IconButton";
import { insideTauri } from "@/lib/ipc";
import { useAppStore } from "@/store";

/** `getCurrentWindow` reads globals the webview injects, so it throws under
 * vitest and in a plain browser. */
function appWindow() {
  return insideTauri() ? getCurrentWindow() : null;
}

export function TitleBar({ onToggleSidebar }: { onToggleSidebar?: (() => void) | undefined }) {
  const togglePalette = useAppStore((s) => s.togglePalette);
  const openSettings = useAppStore((s) => s.openSettings);
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const win = appWindow();
    if (!win) return;
    const sync = () => void win.isMaximized().then(setMaximized);
    sync();
    const stop = win.onResized(sync);
    return () => void stop.then((unlisten) => unlisten());
  }, []);

  return (
    <header
      data-tauri-drag-region
      data-ui="titlebar"
      className="flex h-[34px] shrink-0 items-center gap-2.5 border-b border-[var(--border-subtle)] bg-[var(--surface-sidebar)] pr-1.5 pl-3.5"
    >
      {onToggleSidebar && (
        <IconButton icon="sidebar" label="Toggle sidebar" onClick={onToggleSidebar} />
      )}

      <span
        data-tauri-drag-region
        className="text-[13px] font-semibold text-[var(--text-primary)]"
      >
        ircx
      </span>

      <button
        type="button"
        aria-label="Open command palette"
        onClick={() => togglePalette()}
        className="rounded-[4px] border border-[var(--border-default)] px-1.5 py-px font-mono text-[10px] leading-[1.3] text-[var(--text-muted)] hover:border-[var(--border-strong)] hover:text-[var(--text-secondary)]"
      >
        Ctrl K
      </button>

      <IconButton
        icon="settings"
        label="Settings"
        onClick={() => openSettings()}
      />

      <span data-tauri-drag-region className="h-full flex-1" />

      <div className="flex items-center gap-1">
        <IconButton
          icon="minimize"
          label="Minimise"
          onClick={() => void appWindow()?.minimize()}
        />
        <IconButton
          icon={maximized ? "restore" : "maximize"}
          label={maximized ? "Restore" : "Maximise"}
          onClick={() => void appWindow()?.toggleMaximize()}
        />
        <IconButton icon="close" label="Close" onClick={() => void appWindow()?.close()} />
      </div>
    </header>
  );
}
