import { createContext, useContext, useState, type ReactNode } from "react";
import type { Attachment, AttachmentPreview } from "@/types";
import { ipc, openExternal } from "@/lib/ipc";
import { useAppStore } from "@/store";
import { PreviewFigure, filenameOf, formatSize } from "./AttachmentLine";
import { formatClock } from "./rows";

/**
 * Links on a classic line, the way irssi set them: the URL written out whole
 * in the text, and ` [preview]` after one the previewer can show. A card under
 * the line would repeat a URL the line already carries, so a classic theme has
 * none; the image appears under the line only once the reader asks for it,
 * which is the same rule the card keeps (AGENTS.md: previews load on explicit
 * user action).
 *
 * The state is the message's rather than the link's because the offer is
 * inline in the text and the image is below it: two places, one fetch.
 */

interface Entry {
  preview: AttachmentPreview | null;
  fetchedAt: string | null;
  loading: boolean;
  error: string | null;
  /** Fetched and folded away again; showing it does not fetch twice. */
  hidden: boolean;
}

interface Links {
  attachments: ReadonlyMap<string, Attachment>;
  entries: Readonly<Record<string, Entry>>;
  toggle: (attachment: Attachment) => void;
  open: (url: string) => void;
}

const LinksContext = createContext<Links | null>(null);

/** Inside a classic line, the links in its text are drawn inline. */
export function useClassicLinks(): Links | null {
  return useContext(LinksContext);
}

const NOTHING_YET: Entry = {
  preview: null,
  fetchedAt: null,
  loading: false,
  error: null,
  hidden: false,
};

export function ClassicLinks({
  attachments,
  children,
}: {
  attachments: readonly Attachment[];
  children: ReactNode;
}) {
  const [entries, setEntries] = useState<Record<string, Entry>>(() =>
    Object.fromEntries(
      attachments
        .filter((attachment) => attachment.preview !== null)
        .map((attachment) => [attachment.url, { ...NOTHING_YET, preview: attachment.preview }]),
    ),
  );

  const update = (url: string, change: Partial<Entry>) =>
    setEntries((current) => ({
      ...current,
      [url]: { ...(current[url] ?? NOTHING_YET), ...change },
    }));

  const toggle = (attachment: Attachment) => {
    const entry = entries[attachment.url] ?? NOTHING_YET;
    if (entry.loading) return;
    if (entry.preview !== null) {
      update(attachment.url, { hidden: !entry.hidden });
      return;
    }
    update(attachment.url, { loading: true, error: null });
    ipc
      .loadPreview(attachment.url)
      .then((loaded) =>
        update(attachment.url, {
          preview: loaded.preview,
          fetchedAt: new Date().toISOString(),
          loading: false,
          hidden: false,
        }),
      )
      .catch((reason: unknown) =>
        update(attachment.url, { loading: false, error: String(reason) }),
      );
  };

  const open = (url: string) => {
    update(url, { error: null });
    void openExternal(url).catch((reason: unknown) => {
      update(url, { error: `could not open — ${String(reason)}` });
    });
  };

  const value: Links = {
    attachments: new Map(attachments.map((attachment) => [attachment.url, attachment])),
    entries,
    toggle,
    open,
  };
  return <LinksContext.Provider value={value}>{children}</LinksContext.Provider>;
}

/**
 * ` [preview]` after a link the previewer can show, and nothing after one it
 * cannot. The words say what a click will do next.
 */
export function PreviewOffer({ url }: { url: string }) {
  const links = useClassicLinks();
  const attachment = links?.attachments.get(url);
  if (!links || !attachment || attachment.mime === null) return null;

  const entry = links.entries[url] ?? NOTHING_YET;
  const shown = entry.preview !== null && !entry.hidden;
  const filename = filenameOf(attachment);
  const word = entry.loading ? "loading…" : shown ? "hide" : "preview";
  return (
    <>
      {" "}
      <button
        type="button"
        data-ui="link-preview-offer"
        onClick={() => links.toggle(attachment)}
        disabled={entry.loading}
        aria-expanded={shown}
        aria-label={`${shown ? "Hide" : "Preview"} ${filename}`}
        className="cursor-pointer hover:underline disabled:cursor-default"
        style={{ color: "var(--classic-dim)" }}
      >
        [{word}]
      </button>
    </>
  );
}

/** What the reader asked to see, under the line, and anything that failed. */
export function ClassicPreviews() {
  const links = useClassicLinks();
  const clockFormat = useAppStore((s) => s.presentation.clock);
  if (!links) return null;

  return (
    <>
      {[...links.attachments.values()].map((attachment) => {
        const entry = links.entries[attachment.url];
        if (!entry) return null;
        const details = [
          entry.preview ? `${entry.preview.width} × ${entry.preview.height}` : null,
          formatSize(attachment.sizeBytes),
          entry.fetchedAt ? `fetched ${formatClock(entry.fetchedAt, clockFormat)}` : null,
        ]
          .filter((detail): detail is string => detail !== null)
          .join(" · ");
        return (
          <div
            key={attachment.url}
            className="selectable font-[family-name:var(--font-ui)] text-[12px]"
            style={{ color: "var(--text-muted)" }}
          >
            {entry.preview !== null && !entry.hidden && (
              <PreviewFigure
                attachment={attachment}
                preview={entry.preview}
                details={details}
                open={() => links.open(attachment.url)}
              />
            )}
            {entry.error && (
              <p role="alert" className="mt-1 text-[11px]" style={{ color: "var(--danger)" }}>
                {entry.error}
              </p>
            )}
          </div>
        );
      })}
    </>
  );
}
