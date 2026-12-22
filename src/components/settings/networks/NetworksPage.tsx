import { useEffect, useRef, useState } from "react";
import { draftOf, emptyDraft, PUBLIC_NETWORKS } from "@/components/onboarding/config";
import { Onboarding, type OnboardingStart } from "@/components/onboarding/Onboarding";
import { useAnnounce } from "@/hooks/useAnnounce";
import { ipc } from "@/lib/ipc";
import { useAppStore } from "@/store";
import type { IrcLinkSetup } from "@/store/types";
import type { NetworkConfig } from "@/types";
import { NetworkList } from "./NetworkList";

/** The networks this client is configured for, and the form that configures one. */
export function NetworksPage({ onDone }: { onDone: () => void }) {
  const setup = useAppStore((s) => s.setup);
  const closeSetup = useAppStore((s) => s.closeSetup);
  const here = useRef<HTMLDivElement>(null);

  /* Focus follows the form out. */
  useEffect(() => {
    if (setup !== null || document.activeElement !== document.body) return;
    here.current?.closest<HTMLElement>('[role="dialog"]')?.focus();
  }, [setup]);

  return (
    /* `contents`, so this box is a place to hang a ref and a handler and not a layer of layout. */
    <div
      ref={here}
      className="contents"
      onKeyDown={(event) => {
        if (setup === null || event.key !== "Escape") return;
        event.stopPropagation();
        closeSetup();
      }}
    >
      {setup === null ? (
        <NetworkList onDone={onDone} />
      ) : (
        // Keyed so opening a second network starts its form from scratch rather
        // than inheriting the last one's draft.
        <Form
          key={setup.network ?? `${setup.link?.host ?? "new"}/${setup.link?.target ?? ""}`}
          network={setup.network}
          link={setup.link}
          onDone={closeSetup}
        />
      )}
    </div>
  );
}

function Form({
  network,
  link,
  onDone,
}: {
  network: string | null;
  link: IrcLinkSetup | undefined;
  onDone: () => void;
}) {
  const [start, setStart] = useState<OnboardingStart | null>(() =>
    link === undefined ? null : startFromLink(link),
  );
  const [error, setError] = useState<string | null>(null);
  const [identities, setIdentities] = useState<NetworkConfig[]>([]);
  useAnnounce(error);

  useEffect(() => {
    let live = true;
    void ipc.listNetworkConfigs().then(
      (configs) => {
        if (!live) return;
        setIdentities(configs.filter((config) => config.id !== network));
        if (network === null) return;
        const config = configs.find((c) => c.id === network);
        // `draftOf` leaves the password null because `save_network` writes it
        // to the keyring and never reads it back; the form says so rather than
        // standing empty.
        if (config) setStart({ step: "advanced", draft: draftOf(config) });
        else setError("That network is no longer configured.");
      },
      (reason: unknown) => {
        if (!live) return;
        setError(
          typeof reason === "string" && reason.length > 0
            ? reason
            : "The saved networks could not be read.",
        );
      },
    );

    return () => {
      live = false;
    };
  }, [network]);

  if (error !== null) {
    return (
      <p role="alert" className="px-8 py-6 text-[var(--danger)]">
        {error}
      </p>
    );
  }
  if (network === null && start === null) {
    return <Onboarding onDone={onDone} identities={identities} />;
  }
  if (start === null) {
    return <p className="px-8 py-6 text-[var(--text-muted)]">Reading the saved settings…</p>;
  }
  // `start` is what makes Back leave the flow rather than fall through to the
  // chooser, and leaving the flow here is returning to the list.
  return <Onboarding onDone={onDone} start={start} identities={identities} />;
}

function startFromLink(link: IrcLinkSetup): OnboardingStart {
  const named = PUBLIC_NETWORKS.find(
    (network) => network.host.toLowerCase() === link.host.toLowerCase(),
  );
  return {
    step: "advanced",
    draft: {
      ...emptyDraft(),
      name: named?.name ?? link.host,
      host: link.host,
      port: String(link.port),
      tls: link.tls,
      autojoin: link.target ?? "",
    },
  };
}
