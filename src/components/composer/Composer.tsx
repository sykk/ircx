import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { KeyboardEvent } from "react";
import type { ChatMessage, CommandOutcome } from "@/types";
import { Icon } from "@/components/common/Icon";
import { ipc } from "@/lib/ipc";
import { hasIrcFormatting, ircColour, ircCss, ircRuns } from "@/lib/ircFormat";
import { nickColor } from "@/lib/nickColor";
import { useAnnounce } from "@/hooks/useAnnounce";
import { useAppStore } from "@/store";
import { targetKey, useMembers, useQueued, useReplyTarget, useView } from "@/store/selectors";
import { plainText } from "@/components/timeline/Markdown";
import type { ViewId } from "@/store/types";
import { CommandHint } from "./CommandHint";
import {
  carriesACredential,
  channelJoinedBy,
  matchCommands,
  runConnectionCommand,
} from "./commands";
import { cycleCompletion, startCompletion, type Completion } from "./completion";
import { useRecall } from "./recall";
import { ClassicText, useClassic } from "@/components/timeline/Classic";

const MAX_HEIGHT_PX = 180;
const DRAFT_DEBOUNCE_MS = 400;
/** The server-side indicator lasts several seconds; resending sooner is noise. */
const TYPING_INTERVAL_MS = 3_000;
const CHANNEL_PREFIX = /^[#&!+]/;

/** Ctrl and a letter, as mIRC bound them. */
const FORMATTING_CHORDS: Record<string, string | undefined> = {
  b: "\x02",
  i: "\x1d",
  u: "\x1f",
  r: "\x16",
  o: "\x0f",
};

/** The sixteen a colour picker offers. */
const SWATCHES = Array.from({ length: 16 }, (_, code) => code);

const EmojiPicker = lazy(() =>
  import("@/components/common/EmojiPicker").then(({ EmojiPicker }) => ({ default: EmojiPicker })),
);

export function Composer({ view }: { view: ViewId | null }) {
  const pane = useView(view);
  if (!view || !pane || !pane.network) return null;
  const conversation = targetKey(pane.network, pane.target);
  return (
    <ComposerFor
      key={conversation}
      view={view}
      network={pane.network}
      target={pane.target}
    />
  );
}

function ComposerFor({
  view,
  network,
  target,
}: {
  view: ViewId;
  network: string;
  target: string;
}) {
  const members = useMembers(network, target);
  const replying = useReplyTarget(network, target);
  const recall = useRecall(network, target);
  const queued = useQueued(network, target);
  // What a reader needs from a draining queue is its two edges.
  const [saidBefore, setSaidBefore] = useState("");
  const queueSaid =
    queued > 1 ? "Messages waiting to send" : queued === 0 && saidBefore ? "All sent" : saidBefore;
  if (queueSaid !== saidBefore) setSaidBefore(queueSaid);
  useAnnounce(queueSaid);
  const [value, setValue] = useState("");
  const classic = useClassic();
  // In the store rather than here, keyed by the pane.
  const error = useAppStore((s) => s.composerError[view] ?? null);
  useAnnounce(error);
  const setError = useCallback(
    (reason: string | null) => useAppStore.getState().setComposerError(view, reason),
    [view],
  );
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const completionRef = useRef<Completion | null>(null);
  const caretRef = useRef<number | null>(null);
  const draftRef = useRef("");
  const typingSentAt = useRef(0);
  const [emojiOpen, setEmojiOpen] = useState(false);
  const [colourOpen, setColourOpen] = useState(false);
  const emojiAnchor = useRef<HTMLButtonElement>(null);
  /** Where the next picked emoji goes while the picker stays open. */
  const emojiCaretRef = useRef<number | null>(null);

  // A line being looked at is not a draft, and a password is not one to keep.
  const typed = recall.pending ?? value;
  const draft = carriesACredential(typed, target) ? "" : typed;

  useEffect(() => {
    draftRef.current = draft;
  }, [draft]);

  const candidates = useMemo(() => {
    const nicks = members.map((m) => m.nick);
    if (!CHANNEL_PREFIX.test(target) && !nicks.includes(target)) nicks.unshift(target);
    return nicks;
  }, [members, target]);

  // Saving before the stored draft has arrived would overwrite it with the
  // empty box, so every write waits on this.
  const [hydrated, setHydrated] = useState(false);
  const hydratedRef = useRef(false);

  useEffect(() => {
    let cancelled = false;
    void ipc
      .getDraft(network, target)
      .then((stored) => {
        if (cancelled || !stored) return;
        setValue((current) => (current === "" ? stored : current));
      })
      .catch((e: unknown) => {
        if (!cancelled) setError(String(e));
      })
      .finally(() => {
        if (cancelled) return;
        hydratedRef.current = true;
        setHydrated(true);
      });
    return () => {
      cancelled = true;
    };
    // `setError` writes to the store rather than to component state, so it is a
    // declared dependency where React's own setter needed none.
  }, [network, target, setError]);

  useEffect(() => {
    if (!hydrated) return;
    useAppStore.getState().setDraftPresence(network, target, draft !== "");
  }, [draft, hydrated, network, target]);

  useEffect(() => {
    if (!hydrated) return;
    const id = setTimeout(() => {
      void ipc.setDraft(network, target, draft);
      useAppStore.getState().setDraftText(network, target, draft);
    }, DRAFT_DEBOUNCE_MS);
    return () => clearTimeout(id);
  }, [hydrated, network, target, draft]);

  // The debounce above is cancelled by the unmount that a target switch causes,
  // so the last keystrokes only survive if they are flushed here.
  useEffect(() => {
    return () => {
      if (hydratedRef.current) {
        void ipc.setDraft(network, target, draftRef.current);
        useAppStore.getState().setDraftText(network, target, draftRef.current);
      }
      if (typingSentAt.current !== 0) void ipc.setTyping(network, target, false);
    };
  }, [network, target]);

  // A reply is armed from the timeline, where the control is a button.
  const armed = replying?.msgid ?? null;
  const armedBefore = useRef(armed);
  useEffect(() => {
    if (armed !== null && armed !== armedBefore.current) textareaRef.current?.focus();
    armedBefore.current = armed;
  }, [armed]);

  useLayoutEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = "0px";
    el.style.height = `${Math.min(el.scrollHeight, MAX_HEIGHT_PX)}px`;
    if (caretRef.current !== null) {
      el.setSelectionRange(caretRef.current, caretRef.current);
      caretRef.current = null;
    }
  }, [value]);

  const stopTyping = useCallback(() => {
    if (typingSentAt.current === 0) return;
    typingSentAt.current = 0;
    void ipc.setTyping(network, target, false);
  }, [network, target]);

  const onChange = (next: string) => {
    setValue(next);
    completionRef.current = null;
    // Once a recalled line is edited it is being typed, and is the draft.
    recall.reset();
    if (next === "") {
      stopTyping();
      return;
    }
    const now = Date.now();
    if (now - typingSentAt.current >= TYPING_INTERVAL_MS) {
      typingSentAt.current = now;
      void ipc.setTyping(network, target, true);
    }
  };

  const insertEmoji = (emoji: string) => {
    setValue((current) => {
      const start = emojiCaretRef.current ?? current.length;
      const next = current.slice(0, start) + emoji + current.slice(start);
      const caret = start + emoji.length;
      emojiCaretRef.current = caret;
      caretRef.current = caret;
      return next;
    });
    completionRef.current = null;
    recall.reset();
    const now = Date.now();
    if (now - typingSentAt.current >= TYPING_INTERVAL_MS) {
      typingSentAt.current = now;
      void ipc.setTyping(network, target, true);
    }
  };

  /** A formatting code around the selection, or at the caret when there is none. */
  const insertCode = (code: string, close = code) => {
    const el = textareaRef.current;
    if (!el) return;
    const from = el.selectionStart ?? value.length;
    const to = el.selectionEnd ?? from;
    const selected = value.slice(from, to);
    const closing = selected === "" ? "" : close;
    caretRef.current = from + code.length + selected.length + closing.length;
    onChange(value.slice(0, from) + code + selected + closing + value.slice(to));
  };

  const toggleEmojiPicker = () => {
    setEmojiOpen((open) => {
      if (open) return false;
      const el = textareaRef.current;
      emojiCaretRef.current = el?.selectionStart ?? value.length;
      return true;
    });
  };

  /** Draw the reason and give the line back, but only into an empty box: the
   * user may have started the next message while the round trip was in flight. */
  const refuse = (reason: string, text: string) => {
    setError(reason);
    setValue((current) => (current === "" ? text : current));
  };

  const send = async () => {
    const text = value.trim();
    if (text === "") return;
    setValue("");
    setError(null);
    completionRef.current = null;
    stopTyping();
    // Everything submitted is recallable, refusals included: a line the server
    // would not take is exactly one worth getting back to fix.
    if (carriesACredential(text, target)) recall.reset();
    else recall.remember(text);
    void ipc.setDraft(network, target, "");

    // A command about the connection is performed here rather than sent: there
    // may be no session to send it to, which is the whole of why /connect
    // exists.
    try {
      if (await runConnectionCommand(text, network)) return;
    } catch (reason) {
      setError(String(reason));
      return;
    }

    // A refusal reaches here two ways.
    let outcome: CommandOutcome;
    try {
      outcome = await ipc.submitInput(network, target, text, replying?.msgid);
    } catch (reason) {
      refuse(String(reason), text);
      return;
    }
    // Core hands the local copy of a sent line back to the caller instead of
    // emitting it, so nothing else will draw it.
    if (outcome.kind === "sent") {
      // Only a line that was said consumes the reply.
      useAppStore.getState().setReplyTo(network, target, null);
      const message = outcome.value;
      useAppStore.getState().applyEvent({
        type: "messagesAppended",
        network: message.network,
        target: message.target,
        messages: [message],
        answers: null,
      });
      // This pane and not the conversation: a split can hold one channel twice,
      // and the reader typed into one of them.
      useAppStore.getState().setLatestJump(view, true);
      return;
    }
    if (outcome.kind === "rejected") {
      refuse(outcome.value, text);
      return;
    }
    // A join is read where it lands.
    const joined = channelJoinedBy(text);
    if (joined) useAppStore.getState().showTarget({ network, target: joined });
  };

  const complete = (el: HTMLTextAreaElement) => {
    const commands = matchCommands(el.value);
    if (commands) {
      const completed = `/${commands[0]!.name} `;
      caretRef.current = completed.length;
      setValue(completed);
      return;
    }

    const previous = completionRef.current;
    const stale =
      !previous || previous.text !== el.value || previous.caret !== el.selectionStart;
    const next = stale
      ? startCompletion(el.value, el.selectionStart ?? 0, candidates)
      : cycleCompletion(previous);
    if (!next) return;

    completionRef.current = next;
    caretRef.current = next.caret;
    setValue(next.text);
  };

  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    // While an IME composition is open, every key belongs to it.
    if (e.nativeEvent.isComposing) {
      return;
    }
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      void send();
      return;
    }
    if (e.key === "Tab") {
      e.preventDefault();
      complete(e.currentTarget);
      return;
    }
    if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      const el = e.currentTarget;
      const up = e.key === "ArrowUp";
      // Starting a recall replaces the whole box, so it takes a caret already
      // at the very edge of the text.
      const caret = el.selectionStart ?? 0;
      const atEdge =
        caret === (el.selectionEnd ?? caret) &&
        (up ? caret === 0 : caret === el.value.length);
      if (recall.pending === null && !atEdge) return;

      const line = up ? recall.older(el.value) : recall.newer();
      if (line === null) return;
      e.preventDefault();
      completionRef.current = null;
      caretRef.current = line.length;
      setValue(line);
      return;
    }
    /* The chords mIRC bound and every client since has kept, handled here
     * rather than in src/lib/keybindings.ts. */
    if ((e.ctrlKey || e.metaKey) && !e.altKey) {
      const code = e.shiftKey ? undefined : FORMATTING_CHORDS[e.key.toLowerCase()];
      if (code !== undefined) {
        e.preventDefault();
        insertCode(code);
        return;
      }
      if (e.shiftKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setColourOpen((open) => !open);
        return;
      }
    }
    if (e.key === "Escape") {
      completionRef.current = null;
      setError(null);
      if (colourOpen) {
        setColourOpen(false);
        return;
      }
      useAppStore.getState().setReplyTo(network, target, null);
    }
  };

  const pickColour = (code: number) => {
    setColourOpen(false);
    insertCode(`\x03${String(code).padStart(2, "0")}`, "\x03");
    textareaRef.current?.focus();
  };

  const hints = matchCommands(value);

  return (
    <div className="relative px-6 pt-2.5 pb-3.5" data-ui="composer">
      {hints && <CommandHint commands={hints} />}

      {replying && (
        <ReplyBar
          parent={replying.parent}
          msgid={replying.msgid}
          onClear={() => useAppStore.getState().setReplyTo(network, target, null)}
        />
      )}

      {/* A live region, the way the console's identical control is one: the
          refusal is drawn in colour and position, and neither reaches a reader
          who cannot see it. Announced rather than merely labelled, because it
          answers a question the user has already asked by pressing Enter. */}
      {error && (
        <div
          role="alert"
          className="px-1 pb-1 text-[11px]"
          style={{ color: "var(--danger)" }}
        >
          {error}
        </div>
      )}

      <div role="status" className="sr-only">
        {queueSaid}
      </div>

      {hasIrcFormatting(value) && <FormattingPreview text={value} />}

      {colourOpen && <ColourPicker onPick={pickColour} onClose={() => setColourOpen(false)} />}

      <div
        className="composer-field flex min-h-[42px] items-end gap-1 rounded-[var(--radius-md)] border py-2 pr-2 pl-3.5 transition-[box-shadow]"
        style={{ background: "var(--surface-raised)", borderColor: "var(--border-default)" }}
      >
        {classic?.prompt != null && (
          /* Decoration: the textarea's own label already names the
             conversation, so the prompt is not read out a second time. */
          <span
            aria-hidden
            data-ui="composer-prompt"
            className="mr-1 shrink-0 py-0.5 font-[family-name:var(--font-mono)] text-[13px] leading-[1.5] whitespace-nowrap"
          >
            <ClassicText segments={classic.prompt} target={target} />
          </span>
        )}
        <textarea
          ref={textareaRef}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          onKeyDown={onKeyDown}
          rows={1}
          spellCheck
          placeholder={classic?.prompt != null ? undefined : `Message ${target}`}
          aria-label={`Message ${target}`}
          className="selectable flex-1 resize-none bg-transparent py-0.5 text-[13px] leading-[1.5] outline-none placeholder:text-[var(--text-muted)]"
          style={{ color: "var(--text-primary)" }}
        />
        <span
          className="relative flex shrink-0"
          onBlur={(event) => {
            if (!event.currentTarget.contains(event.relatedTarget)) setEmojiOpen(false);
          }}
        >
          <button
            ref={emojiAnchor}
            type="button"
            aria-expanded={emojiOpen}
            aria-label="Insert emoji"
            onClick={toggleEmojiPicker}
            className="flex size-6 items-center justify-center rounded-[var(--radius-sm)] text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
          >
            <Icon name="smile" size={14} />
          </button>
          {emojiOpen && (
            <span className="absolute bottom-full right-0 z-10 mb-1 rounded-[var(--radius-md)] border border-[var(--border-default)] bg-[var(--surface-overlay)] shadow-[var(--shadow-overlay)]">
              <Suspense fallback={null}>
                <EmojiPicker onPick={insertEmoji} />
              </Suspense>
            </span>
          )}
        </span>
        <button
          type="button"
          onClick={() => void send()}
          disabled={value.trim() === ""}
          aria-label="Send"
          className="flex size-6 shrink-0 items-center justify-center rounded-[var(--radius-sm)] text-[var(--accent)] hover:bg-[var(--surface-hover)] disabled:opacity-[var(--disabled-opacity)] disabled:hover:bg-transparent"
        >
          <Icon name="send" size={14} />
        </button>
      </div>

    </div>
  );
}

/** The line as the other end will draw it. */
function FormattingPreview({ text }: { text: string }) {
  return (
    <div
      aria-label="Formatting preview"
      className="px-1 pb-1 text-[13px] leading-[1.5]"
      style={{ color: "var(--text-secondary)" }}
    >
      {ircRuns(text).runs.map((run, i) => (
        <span key={i} style={ircCss(run.style)}>
          {run.text}
        </span>
      ))}
    </div>
  );
}

/** The sixteen colours, drawn in the values this theme resolves them to rather
 * than in mIRC's own. */
function ColourPicker({ onPick, onClose }: { onPick: (code: number) => void; onClose: () => void }) {
  return (
    <div
      role="group"
      aria-label="Text colour"
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) onClose();
      }}
      className="mb-1 flex w-fit flex-wrap gap-1 rounded-[var(--radius-md)] border p-1.5"
      style={{ background: "var(--surface-overlay)", borderColor: "var(--border-default)" }}
    >
      {SWATCHES.map((code) => (
        <button
          key={code}
          type="button"
          autoFocus={code === 0}
          aria-label={`Colour ${code}`}
          onClick={() => onPick(code)}
          className="h-5 w-5 rounded-[var(--radius-sm)] border focus-visible:outline focus-visible:outline-[var(--focus-ring-width)] focus-visible:outline-offset-1 focus-visible:outline-[var(--accent)]"
          style={{ background: ircColour(code) ?? undefined, borderColor: "var(--border-subtle)" }}
        />
      ))}
    </div>
  );
}

/** What the next line will answer, over the box that will say it. */
function ReplyBar({
  parent,
  msgid,
  onClear,
}: {
  parent: ChatMessage | undefined;
  msgid: string;
  onClear: () => void;
}) {
  const nickColors = useAppStore((s) => s.presentation.nickColors);

  return (
    <div
      className="mb-1 flex items-baseline gap-2 overflow-hidden pl-2 font-[family-name:var(--font-ui)] text-[12px]"
      style={{
        borderLeft: "var(--timeline-quote-width) solid var(--border-strong)",
        color: "var(--text-faint)",
      }}
    >
      <span className="shrink-0">Replying to</span>
      {parent ? (
        <>
          <span
            className="shrink-0 font-[family-name:var(--font-mono)] font-semibold"
            style={{ color: nickColors ? nickColor(parent.sender.nick) : "var(--text-primary)" }}
          >
            {parent.sender.nick}
          </span>
          <span className="truncate">{plainText(parent.text)}</span>
        </>
      ) : (
        // Scrolled out of the loaded window.
        <span className="truncate">{msgid}</span>
      )}
      <button
        type="button"
        onClick={onClear}
        aria-label="Cancel reply"
        className="ml-auto shrink-0 px-1"
        style={{ color: "var(--text-muted)" }}
      >
        ✕
      </button>
    </div>
  );
}
