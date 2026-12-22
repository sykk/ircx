import { createContext, use, useState, type ReactNode } from "react";
import { SecondaryButton } from "@/components/onboarding/fields";

/** Whether a page has a request in flight, told to the window around it. */
const Busy = createContext<{ busy: boolean; setBusy: (busy: boolean) => void }>({
  busy: false,
  setBusy: () => {},
});

export function SettingsBusy({ children }: { children: ReactNode }) {
  const [busy, setBusy] = useState(false);
  return <Busy value={{ busy, setBusy }}>{children}</Busy>;
}

/** Reads the flag, for the window deciding whether Escape closes it. */
export function useSettingsBusy(): boolean {
  return use(Busy).busy;
}

/** Reports it, for a page that has just started or finished a request. */
export function useReportBusy(): (busy: boolean) => void {
  return use(Busy).setBusy;
}

/** The heading every section is set under, and the way out. */
export function SettingsPage({
  title,
  blurb,
  onDone,
  children,
}: {
  title: string;
  /** Under the heading. */
  blurb: ReactNode;
  onDone: () => void;
  children: ReactNode;
}) {
  const busy = useSettingsBusy();
  return (
    <div className="flex flex-col gap-6 px-8 py-6">
      <header className="flex items-start justify-between gap-6">
        <div className="flex flex-col gap-1">
          <h2 className="text-[22px] font-semibold text-[var(--text-primary)]">{title}</h2>
          <div className="text-[12px] text-[var(--text-muted)]">{blurb}</div>
        </div>
        {/* Unlabelled: "Done" is its own accessible name, and the title bar's
            X already answers to "Close settings". Two controls under one name
            is one control as far as a screen reader is concerned. */}
        <SecondaryButton disabled={busy} onClick={onDone}>
          Done
        </SecondaryButton>
      </header>

      {children}
    </div>
  );
}
