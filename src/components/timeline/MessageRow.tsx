import { useState, type ReactNode } from "react";
import type { Annotation, ChatMessage } from "@/types";
import { ipc } from "@/lib/ipc";
import { nickColor } from "@/lib/nickColor";
import { serverMsgid, useAppStore } from "@/store";
import { isHighlight, type HighlightRule } from "@/store/selectors";
import { AttachmentLine } from "./AttachmentLine";
import { ClassicLinks, ClassicPreviews } from "./ClassicLinks";
import { Clock } from "./Clock";
import { bodyText } from "./groups";
import { IrcText, Markdown } from "./Markdown";
import { ClassicReactions, Reactions, RowControls } from "./Reactions";
import { ReplyQuote } from "./ReplyQuote";
import { writesOwnNick, type FailureRun } from "./rows";
import { targetKey } from "@/store/keys";

interface MessageRowProps {
  message: ChatMessage;
  /** True when the message above this one in the block already quoted the same parent. */
  quotedAbove: boolean;
  ownNick: string | null;
  /** What makes a line loud: the reader's nick and the words beside it. */
  highlight: HighlightRule;
  parentOf: (msgid: string) => ChatMessage | undefined;
  onJump: (msgid: string) => void;
  /** False on a server without `message-tags`. */
  canTag: boolean;
  onReact: (msgid: string, emoji: string, active: boolean) => void;
  onReply: (msgid: string) => void;
  present: ReadonlySet<string>;
  flashing: boolean;
  /** Null unless this message failed. */
  failure: FailureRun | null;
  /** Use the every-line sender prefix for this row even when the reader has
   * not asked for it globally. */
  prefixSender?: boolean;
  /** A classic theme's line, given the body to put where its format says `{text}`. */
  classicLine?: (body: ReactNode, below: ReactNode, after: ReactNode) => ReactNode;
}

export function MessageRow({
  message,
  quotedAbove,
  ownNick,
  highlight,
  parentOf,
  onJump,
  canTag,
  onReact,
  onReply,
  present,
  flashing,
  failure,
  prefixSender = false,
  classicLine,
}: MessageRowProps) {
  const loud = isHighlight(message, highlight, present);
  // A rule raised this line to the same loudness a mention has, so it is marked
  // the same way: the row tinted, and the reason said in the words for it.
  const raised = (message.raisedBy ?? []).length > 0;
  const messageSize = useAppStore((s) => s.presentation.messageSize);
  const nickColors = useAppStore((s) => s.presentation.nickColors);
  // A reaction and a reply both travel as a `+reply` naming a msgid.
  const msgid = canTag ? serverMsgid(message) : null;
  const bookmarked = useAppStore((s) => (s.bookmarks[targetKey(message.network, message.target)] ?? []).includes(message.id));
  const [bookmarkError, setBookmarkError] = useState<string | null>(null);
  const toggleBookmark = () => {
    const active = !bookmarked;
    void ipc.setBookmark(message.network, message.target, message.id, active).then(() => {
      useAppStore.getState().setBookmarked(message.network, message.target, message.id, active);
      setBookmarkError(null);
    }, (reason: unknown) => setBookmarkError(String(reason)));
  };

  return (
    <div
      data-msgid={message.id}
      data-highlight={loud || undefined}
      data-ui="message-row"
      className="group"
      style={{
        fontSize: messageSize,
        paddingBlock: "var(--timeline-row-pad-y)",
        background: flashing
          ? "var(--surface-active)"
          : loud || raised
            ? "var(--mention-bg)"
            : undefined,
        // The rule marking a mention is the block's spine, which the block
        // tints.
        opacity: message.delivery.state === "pending" ? "var(--pending-opacity)" : undefined,
      }}
    >
      {message.replyTo && !quotedAbove && (
        <div style={{ maxWidth: "var(--timeline-reading-measure, var(--timeline-measure))" }}>
          <ReplyQuote
            msgid={message.replyTo}
            parent={parentOf(message.replyTo)}
            onJump={onJump}
          />
        </div>
      )}

      <div
        className="grid items-baseline"
        style={{
          gridTemplateColumns:
            "minmax(0, var(--timeline-reading-measure, var(--timeline-measure))) var(--timeline-actions-col)",
          columnGap: "var(--timeline-actions-gap)",
        }}
      >
        <div>
          {raised && <RaisedLine by={message.raisedBy ?? []} />}

          {/* Read when the reader arrives at this row rather than announced.
              A paste queues a hundred of these at once, and the composer says
              a queue formed; a row saying so for itself would bury the
              conversation to repeat what was already said. The fade carries it
              for anyone who can see the fade, and carried it alone until #339.
              A span rather than an aria-label, which a generic element is not
              reliably given one from. */}
          {message.delivery.state === "pending" && (
            <span className="sr-only">Waiting to send</span>
          )}

          {/* Prose gets the text face; code and identifiers keep monospace. */}
          <div
            className="selectable font-[family-name:var(--font-ui)]"
            style={{ lineHeight: "var(--timeline-body-leading)" }}
          >
            {classicLine ? (
              <ClassicLinks attachments={message.attachments}>
                {classicLine(
                  <Body message={message} highlight={loud ? highlight : null} nickColors={nickColors} bare />,
                  message.attachments.length > 0 ? <ClassicPreviews /> : undefined,
                  <ClassicReactions
                    reactions={message.reactions ?? []}
                    ownNick={ownNick}
                    onToggle={msgid === null ? null : (emoji, active) => onReact(msgid, emoji, active)}
                  />,
                )}
              </ClassicLinks>
            ) : (
              <>
                <SenderPrefix message={message} forced={prefixSender} nickColors={nickColors} />
                <Body message={message} highlight={loud ? highlight : null} nickColors={nickColors} />
              </>
            )}
          </div>

          {/* A classic line carries its links in its text and its previews
              under it, so it has no cards. */}
          {!classicLine &&
            message.attachments.map((attachment) => (
              <AttachmentLine key={attachment.url} attachment={attachment} />
            ))}

          {/* A classic line writes its reactions at the end of its text. */}
          {!classicLine && (
            <Reactions
              reactions={message.reactions ?? []}
              ownNick={ownNick}
              onToggle={
                msgid === null
                  ? null
                  : (emoji, active) => onReact(msgid, emoji, active)
              }
            />
          )}

          {(message.annotations ?? []).map((note) => (
            <AnnotationLine key={note.plugin} note={note} />
          ))}
          {bookmarkError && <p role="alert" className="text-[11px] text-[var(--danger)]">{bookmarkError}</p>}

          {/* One notice for the run rather than one for each of its lines:
              the reason belongs to the connection, not to the message, and a
              cut mid-paste failed 78 of them at once. Every other row of the
              run says so in the column the reply controls would have used,
              which a failed message never has. #341. */}
          {failure?.last && <FailureNotice message={message} run={failure.run} />}
        </div>

        {/* Their own column rather than laid over the far end of the measure.
            Reserving the room costs it whether or not the pointer is here; a
            long line running underneath a control could not be clicked, which
            is worse than the space. */}
        <div className="flex justify-end">
          {failure && !failure.last && (
            <span
              className="font-[family-name:var(--font-ui)] text-[11px]"
              style={{ color: "var(--danger)" }}
            >
              Not sent
            </span>
          )}
          {(msgid !== null || message.delivery.state !== "pending") && (
            <RowControls
              alone
              onReply={msgid === null ? null : () => onReply(msgid)}
              onPick={msgid === null ? null : (emoji) => onReact(msgid, emoji, true)}
              bookmarked={bookmarked}
              onBookmark={message.delivery.state === "pending" ? null : toggleBookmark}
            />
          )}
        </div>
      </div>
    </div>
  );
}

/** Who said it and when, in front of the line, for a reader who asked for the
 * name on each of them rather than once above the run. */
function SenderPrefix({
  message,
  forced,
  nickColors,
}: {
  message: ChatMessage;
  forced: boolean;
  nickColors: boolean;
}) {
  const { clockSide, nickBrackets, nickEveryLine } = useAppStore((s) => s.presentation);
  if ((!nickEveryLine && !forced) || writesOwnNick(message.kind)) return null;

  const nick = message.sender.nick;
  return (
    /* Nowrap so the time and the name cannot be split from one another, and
       mono so the colon closing the prefix is set with the name it follows. */
    <span className="whitespace-nowrap font-[family-name:var(--font-mono)] text-[13px]">
      {clockSide === "left" && (
        <>
          <Clock at={message.timestamp} />{" "}
        </>
      )}
      <span
        data-part="nick"
        className="font-semibold"
        style={{ color: nickColors ? nickColor(nick) : "var(--text-primary)" }}
      >
        {nickBrackets ? `<${nick}>` : nick}
      </span>
      {clockSide === "right" && (
        <>
          {" "}
          <Clock at={message.timestamp} />
        </>
      )}
      {/* The brackets already close the name. Without them the colon is what
          separates it from what was said, in the form the reader wrote it in
          when they asked for this. A space rather than a margin, so a line
          copied out of the window reads as it does on the screen — the same
          reason an action writes one after its own nick. */}
      {nickBrackets ? " " : ": "}
    </span>
  );
}

/** The links the backend already found when it built the attachments, so the
 * line and the attachment under it agree about where a URL ends. */
function urlsOf(message: ChatMessage): string[] {
  return message.attachments.map((attachment) => attachment.url);
}

/** `highlight` is the rule only where this message matched it. */
function Body({
  message,
  highlight,
  nickColors,
  bare = false,
}: {
  message: ChatMessage;
  highlight: HighlightRule | null;
  nickColors: boolean;
  /** The words alone, without the `* nick` or `-nick-` an action or a notice
   * writes in front of them, for a classic line whose format writes its own. */
  bare?: boolean;
}) {
  // Before every other shape, because a withdrawn message has no shape left:
  // there is no text to draw as an action, a notice or prose.
  if (message.redactedBy != null) {
    const own = message.redactedBy === message.sender.nick;
    return (
      <span className="italic" style={{ color: "var(--text-faint)" }}>
        {own
          ? `${message.sender.nick} withdrew this message`
          : `${message.redactedBy} removed this message`}
      </span>
    );
  }

  if (bare && message.kind === "action") return <IrcText text={message.text} highlight={highlight} />;
  if (bare && message.kind === "notice") {
    return (
      <span style={{ color: "var(--text-secondary)" }}>
        <Markdown text={message.text} urls={urlsOf(message)} highlight={highlight} />
      </span>
    );
  }

  if (message.kind === "action") {
    return (
      <span>
        <span
          className="font-[family-name:var(--font-mono)]"
          style={{ color: nickColors ? nickColor(message.sender.nick) : "var(--text-primary)" }}
        >
          * {message.sender.nick}{" "}
        </span>
        <IrcText text={message.text} highlight={highlight} />
      </span>
    );
  }

  if (message.kind === "notice") {
    return (
      <span style={{ color: "var(--text-secondary)" }}>
        <span
          className="font-[family-name:var(--font-mono)]"
          style={{ color: nickColors ? nickColor(message.sender.nick) : "var(--text-primary)" }}
        >
          -{message.sender.nick}-{" "}
        </span>
        <Markdown text={message.text} urls={urlsOf(message)} highlight={highlight} />
      </span>
    );
  }

  // `bodyText` drops a bracket the sender typed to name a group, which the
  // block has already printed above the run.
  return <Markdown text={bodyText(message)} urls={urlsOf(message)} highlight={highlight} />;
}

/** Why this message made the conversation go loud, when it was not the reader's
 * own name that did it. */
function RaisedLine({ by }: { by: string[] }) {
  return (
    <div className="mb-0.5 font-[family-name:var(--font-ui)] text-[11px]">
      <span
        className="rounded-[var(--radius-sm)] px-1 font-semibold"
        style={{ background: "var(--accent-muted)", color: "var(--text-primary)" }}
      >
        raised by <span className="font-[family-name:var(--font-mono)]">{by.join(", ")}</span>
      </span>
    </div>
  );
}

/** A plugin's note about somebody else's message. */
function AnnotationLine({ note }: { note: Annotation }) {
  return (
    <div
      className="mt-0.5 flex items-baseline gap-1.5 font-[family-name:var(--font-ui)] text-[11px]"
      style={{ color: "var(--text-faint)" }}
    >
      <span className="shrink-0 font-[family-name:var(--font-mono)]">{note.plugin}</span>
      <span className="min-w-0">{note.text}</span>
    </div>
  );
}

function FailureNotice({ message, run }: { message: ChatMessage; run: ChatMessage[] }) {
  const [retrying, setRetrying] = useState(false);
  const detail = message.delivery.state === "failed" ? message.delivery.detail : "";

  // In the order they were said, and one at a time.
  const retry = async () => {
    setRetrying(true);
    try {
      for (const failed of run) {
        await ipc.submitInput(failed.network, failed.target, failed.text);
      }
    } finally {
      setRetrying(false);
    }
  };

  return (
    <div
      className="flex items-baseline gap-2 font-[family-name:var(--font-ui)] text-[11px]"
      style={{ color: "var(--danger)" }}
    >
      <span>
        {run.length === 1
          ? `Not sent — ${detail}`
          : `${run.length} messages were not sent — ${detail}`}
      </span>
      <button
        type="button"
        onClick={retry}
        disabled={retrying}
        className="underline"
        style={{ color: "var(--accent)" }}
      >
        {retrying ? "Retrying" : "Retry"}
      </button>
    </div>
  );
}
