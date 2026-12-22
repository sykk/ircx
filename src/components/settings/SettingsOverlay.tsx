import { useRef } from "react";
import { useDialogFocus } from "@/hooks/useDialogFocus";
import { isTextEntry } from "@/lib/keybindings";
import { useAppStore } from "@/store";
import { AppearancePage } from "./appearance/AppearancePage";
import { CallsPage } from "./calls/CallsPage";
import { DiagnosticsPage } from "./diagnostics/DiagnosticsPage";
import { PluginsPage } from "./plugins/PluginsPage";
import { NetworksPage } from "./networks/NetworksPage";
import { NotificationsPage } from "./notifications/NotificationsPage";
import { PrivacyPage } from "./privacy/PrivacyPage";
import { TransfersPage } from "./transfers/TransfersPage";
import { useSettingsScope } from "./scope";
import type { SectionId } from "./sections";
import { SettingsBusy, useSettingsBusy } from "./SettingsPage";
import { SettingsSidebar } from "./SettingsSidebar";

/** Everything in `sections.ts`, in a dialog over the conversation. */
export function SettingsOverlay() {
  const section = useAppStore((s) => s.settings);
  if (section === null) return null;
  return (
    <SettingsBusy>
      <Dialog section={section} />
    </SettingsBusy>
  );
}

function Dialog({ section }: { section: SectionId }) {
  const features = useAppStore((s) => s.features);
  const setSettingsSection = useAppStore((s) => s.setSettingsSection);
  const closeSettings = useAppStore((s) => s.closeSettings);
  const scope = useSettingsScope();
  const busy = useSettingsBusy();
  const dialog = useRef<HTMLDivElement>(null);
  useDialogFocus(dialog);

  /* Every way out, declined while a page has a request in flight. */
  const close = () => {
    if (!busy) closeSettings();
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center" onMouseDown={close}>
      <div
        ref={dialog}
        role="dialog"
        aria-modal="true"
        aria-label="Settings"
        data-ui="settings"
        tabIndex={-1}
        onMouseDown={(event) => event.stopPropagation()}
        onKeyDown={(event) => {
          /* Not from inside a field. */
          if (event.key !== "Escape" || isTextEntry(event.target)) return;
          event.stopPropagation();
          close();
        }}
        /* Wide enough that the Appearance controls sit beside its preview on
         * the window this app opens at, rather than stacking under it. */
        className="relative grid h-[min(760px,88vh)] w-[min(1240px,94vw)] overflow-hidden rounded-[var(--radius-lg)] border border-[var(--border-strong)] bg-[var(--surface-overlay)] shadow-[var(--shadow-overlay)]"
        style={{ gridTemplateColumns: "196px minmax(0, 1fr)" }}
      >
        <SettingsSidebar section={section} onChoose={setSettingsSection} />

        <main
          role="tabpanel"
          id={`settings-panel-${section}`}
          aria-labelledby={`settings-tab-${section}`}
          tabIndex={-1}
          className="@container min-w-0 overflow-y-auto"
        >
          {section === "appearance" && <AppearancePage onDone={close} />}
          {section === "notifications" && <NotificationsPage here={scope} onDone={close} />}
          {section === "transfers" && features.dcc && <TransfersPage onDone={close} />}
          {section === "calls" && features.calls && <CallsPage onDone={close} />}
          {section === "privacy" && <PrivacyPage here={scope} onDone={close} />}
          {section === "plugins" && <PluginsPage onDone={close} />}
          {section === "diagnostics" && <DiagnosticsPage onDone={close} />}
          {section === "networks" && <NetworksPage onDone={close} />}
        </main>
      </div>
    </div>
  );
}
