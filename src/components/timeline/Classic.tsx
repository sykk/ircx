import {
  Fragment,
  useMemo,
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";
import type { ChatMessage } from "@/types";
import { stripIrcFormatting } from "@/lib/ircFormat";
import { nickColor } from "@/lib/nickColor";
import {
  modeColor,
  ROLE_COLOR,
  SERVER_SEGMENTS,
  splitRawLine,
  trimEmpty,
  type ClassicEvent,
  type ClassicField,
  type ClassicTheme,
  type Segment,
} from "@/lib/theme/classic";
import { withClassicEdits } from "@/lib/theme/classicEdits";
import { TransferControls } from "@/components/transfers/TransferControls";
import { useAppStore } from "@/store";
import { useMembers, useTransferFor } from "@/store/selectors";
import { MessageRow } from "./MessageRow";
import { describePresence, failureRuns, formatClock } from "./rows";
import type { RowContext } from "./Timeline";

/** The classic section of the theme in force with the reader's changes to it,
 * or null when the theme is modern
 * and the timeline is written as runs. */
export function useClassic(): ClassicTheme | null {
  return useAppStore((s) => {
    const base = s.themes.find((theme) => theme.id === s.themeId)?.manifest.classic ?? null;
    return base === null ? null : withClassicEdits(base, s.classicEdits[s.themeId]);
  });
}

/** More comings and goings than this in one run fold into a single digest
 * line, which opens on a click. Fewer are written out one line each, as an
 * irssi window writes them: a digest of two joins says less than the joins. */
const PRESENCE_LINES = 4;

/** Every row of a classic timeline is full width: a terminal log with a margin
 * is not what anybody choosing this look wants. */
const FULL_WIDTH = { "--timeline-reading-measure": "100%" } as CSSProperties;

const ROW_STYLE: CSSProperties = {
  paddingLeft: "var(--timeline-rail-pad)",
  paddingRight: "16px",
  paddingTop: "var(--timeline-block-gap)",
  ...FULL_WIDTH,
};

type Fields = Partial<Record<ClassicField, string>>;

/** The membership prefix a nick has in this channel now, which is what irssi
 * prints too: a line does not remember the mode its sender had when it was
 * said. */
function usePrefixes(
  network: string,
  channel: string,
): (nick: string) => string {
  const members = useMembers(network, channel);
  return useMemo(() => {
    const prefixes = new Map(
      members.map((member) => [
        member.nick.toLowerCase(),
        member.prefixes[0] ?? "",
      ]),
    );
    return (nick: string) => prefixes.get(nick.toLowerCase()) ?? "";
  }, [members]);
}

function userhostOf(message: ChatMessage): string {
  const { user, host } = message.sender;
  if (user !== null && host !== null) return `${user}@${host}`;
  return splitRawLine(message.raw)?.userhost ?? "";
}

/**
 * The fields of a system line, read from the IRC line it came from.
 *
 * The backend writes its own sentence into `text` for the modern timeline, and
 * a sentence is not something a format can take apart. `raw` is the line the
 * server sent, which says exactly who was kicked and what the modes were.
 */
function systemFields(message: ChatMessage): Fields {
  const line = splitRawLine(message.raw);
  const params = line?.params ?? [];
  const fields: Fields = {
    nick: message.sender.nick,
    userhost: userhostOf(message),
    channel: message.target,
  };
  switch (message.kind) {
    case "part":
      fields.reason = params[1] ?? "";
      break;
    case "quit":
      fields.reason = params[0] ?? "";
      break;
    case "kick":
      fields.target = params[1] ?? "";
      fields.reason = params[2] ?? "";
      break;
    case "nick":
      fields.newnick = params[0] ?? message.text.split(" ").at(-1) ?? "";
      break;
    case "topic":
      fields.text = stripIrcFormatting(params[1] ?? "");
      break;
    case "mode":
      // The backend sends one message per change, sent as the member it
      // changed. The line says who set it and every change at once.
      if (line !== null && params.length > 1) {
        fields.nick = line.nick;
        fields.modes = params.slice(1).join(" ");
      } else {
        fields.modes = stripIrcFormatting(message.text);
      }
      break;
  }
  return fields;
}

const SYSTEM_EVENT: Partial<Record<ChatMessage["kind"], ClassicEvent>> = {
  join: "join",
  part: "part",
  quit: "quit",
  nick: "nick",
  topic: "topic",
  mode: "mode",
  kick: "kick",
};

const MESSAGE_EVENT: Partial<Record<ChatMessage["kind"], ClassicEvent>> = {
  privmsg: "message",
  action: "action",
  notice: "notice",
};

const NICK_FIELDS = new Set<ClassicField>(["nick", "target", "newnick"]);
const BRACKET_CHARS = /([[\]()<>])/;

function Literal({ text }: { text: string }) {
  return (
    <>
      {text.split(BRACKET_CHARS).map((piece, index) =>
        piece === "" ? null : BRACKET_CHARS.test(piece) ? (
          <span key={index} style={{ color: ROLE_COLOR.bracket }}>
            {piece}
          </span>
        ) : (
          <Fragment key={index}>{piece}</Fragment>
        ),
      )}
    </>
  );
}

function fieldColor(
  field: ClassicField,
  value: string,
  nickColors: boolean,
): string | undefined {
  if (NICK_FIELDS.has(field))
    return nickColors ? nickColor(value) : "var(--text-primary)";
  switch (field) {
    case "time":
    case "date":
      return "var(--classic-dim)";
    case "mode":
      return modeColor(value);
    case "userhost":
      return "var(--classic-host)";
    case "channel":
      return "var(--classic-channel)";
    default:
      return undefined;
  }
}

/** Trims the space at the outside edges of a part, which the grid's own gap
 * stands in for once the line is split into columns. */
function trimEdges(parts: { segment: Segment; text: string }[]) {
  const out = parts.map((part) => ({ ...part }));
  const first = out[0];
  const last = out.at(-1);
  if (first?.segment.kind === "literal") first.text = first.text.trimStart();
  if (last?.segment.kind === "literal") last.text = last.text.trimEnd();
  return out.filter(
    (part) => !(part.segment.kind === "literal" && part.text === ""),
  );
}

/**
 * One classic line: the format's segments, each in its role, set in the
 * theme's layout.
 *
 * A line is three parts — the time, the head (`<@nick>`, `* nick`, `-!-`) and
 * the rest — and every layout is a choice of where they sit. `hang-text` keeps
 * a wrapped line under the start of the text, `hang-time` under the head, and
 * a nick column right-aligns the head in a fixed width, cut off rather than
 * widened so a long name never moves the text.
 */
export function ClassicLine({
  segments,
  fields,
  body,
  after,
  below,
  classic,
}: {
  segments: Segment[];
  fields: Fields;
  /** What `{text}` draws, where it is more than plain text: a message's body,
   * with its links, formatting and highlight. */
  body?: ReactNode;
  /** Drawn at the end of the text, on the line: a message's reactions. */
  after?: ReactNode;
  /** Drawn under the line in its text column: a preview the reader asked
   * for, which belongs to the text and not under the clock. */
  below?: ReactNode;
  classic: ClassicTheme;
}) {
  // The last column is the text's in every layout that has columns.
  const under =
    below === undefined ? null : <div style={{ gridColumn: "-2 / -1" }}>{below}</div>;
  const nickColors = useAppStore((s) => s.presentation.nickColors);
  const parts = trimEmpty(
    segments.map((segment) => ({
      segment,
      text:
        segment.kind === "field"
          ? segment.field === "text" && body !== undefined
            ? "\u0000"
            : (fields[segment.field] ?? "")
          : segment.text,
    })),
  );

  // Named by which piece of the line they are in: two pieces are drawn side by
  // side in one list, and counting from nought in each would repeat a key.
  const draw = (piece: string, list: { segment: Segment; text: string }[]) =>
    list.map(({ segment, text }, index) => {
      const key = `${piece}${index}`;
      if (segment.kind === "literal")
        return <Literal key={key} text={text} />;
      if (segment.kind === "role")
        return (
          <span key={key} style={{ color: ROLE_COLOR[segment.role] }}>
            {text}
          </span>
        );
      if (segment.field === "text" && body !== undefined)
        return (
          <Fragment key={key}>
            {body}
            {after}
          </Fragment>
        );
      if (text === "") return null;
      return (
        <span
          key={key}
          data-part={
            segment.field === "time" ? "time" : NICK_FIELDS.has(segment.field) ? "nick" : undefined
          }
          className={
            NICK_FIELDS.has(segment.field) || segment.field === "channel"
              ? "font-semibold"
              : undefined
          }
          style={{ color: fieldColor(segment.field, text, nickColors) }}
        >
          {text}
        </span>
      );
    });

  const timeAt = parts.findIndex(
    (part) => part.segment.kind === "field" && part.segment.field === "time",
  );
  // Only a message's body is "the text" a line hangs from. A topic line has a
  // `{text}` too, but its head is the `-!-` like any other system line's.
  const textAt =
    body === undefined
      ? -1
      : parts.findIndex(
          (part) =>
            part.segment.kind === "field" && part.segment.field === "text",
        );
  // The time leads the line only where nothing about the message comes before
  // it. After the name or the text it is drawn where the format put it.
  const leads =
    timeAt !== -1 && parts.slice(0, timeAt).every((part) => part.segment.kind !== "field");
  const afterTime = leads ? timeAt + 1 : 0;
  // The head runs to the text where there is one; elsewhere it is the first
  // thing after the time — `-!-` on a join, `---` on a day change.
  let headEnd = textAt;
  if (headEnd === -1) {
    headEnd = afterTime;
    while (
      headEnd < parts.length &&
      parts[headEnd]!.segment.kind === "literal" &&
      parts[headEnd]!.text.trim() === ""
    )
      headEnd += 1;
    headEnd = Math.min(headEnd + 1, parts.length);
  }

  const time = trimEdges(parts.slice(0, afterTime));
  const head = trimEdges(parts.slice(afterTime, headEnd));
  const rest = trimEdges(parts.slice(headEnd));
  const grid = {
    display: "grid",
    alignItems: "baseline",
    columnGap: "1ch",
  } as const;

  if (classic.nick !== "inline") {
    const { column, separator } = classic.nick;
    return (
      <div
        style={{
          ...grid,
          gridTemplateColumns: `${leads ? "max-content " : ""}${column}ch${separator === "" ? "" : " max-content"} minmax(0, 1fr)`,
        }}
      >
        {leads && <span className="whitespace-nowrap">{draw("time", time)}</span>}
        <span className="truncate text-right" title={fields.nick}>
          {draw("head", head)}
        </span>
        {separator !== "" && (
          <span style={{ color: ROLE_COLOR.bracket }}>{separator}</span>
        )}
        <span className="min-w-0 break-words">{draw("rest", rest)}</span>
        {under}
      </div>
    );
  }

  // With no time in front, under the name is the left edge.
  if (classic.wrap === "none" || (classic.wrap === "hang-time" && !leads)) {
    return (
      <>
        <div className="break-words">
          {draw("time", time)} {draw("head", head)} {draw("rest", rest)}
        </div>
        {below}
      </>
    );
  }

  const [lead, tail] =
    classic.wrap === "hang-time"
      ? [draw("time", time), [...draw("head", head), " ", ...draw("rest", rest)]]
      : [[...draw("time", time), " ", ...draw("head", head)], draw("rest", rest)];
  return (
    <div style={{ ...grid, gridTemplateColumns: "max-content minmax(0, 1fr)" }}>
      <span className="whitespace-nowrap">{lead}</span>
      <span className="min-w-0 break-words">{tail}</span>
      {under}
    </div>
  );
}

/** A run of speech, one line per message, through the same row the modern
 * timeline draws: replies, attachments, reactions, the row's controls and a
 * failed send keep working, and only the line itself is written from the
 * format. */
export function ClassicBlock({
  messages,
  classic,
  context,
}: {
  messages: ChatMessage[];
  classic: ClassicTheme;
  context: RowContext;
}) {
  const head = messages[0]!;
  const prefixOf = usePrefixes(head.network, head.target);
  const clock = useAppStore((s) => s.presentation.clock);
  const failures = failureRuns(messages);

  return (
    <div data-ui="classic-block" style={ROW_STYLE}>
      {messages.map((message, at) => {
        const event = MESSAGE_EVENT[message.kind] ?? "message";
        const prefix = prefixOf(message.sender.nick);
        return (
          <MessageRow
            key={message.id}
            failure={failures[at]!}
            message={message}
            quotedAbove={
              at > 0 &&
              message.replyTo !== null &&
              message.replyTo === messages[at - 1]!.replyTo
            }
            ownNick={context.ownNick}
            highlight={context.highlight}
            parentOf={context.parentOf}
            onJump={context.onJump}
            canTag={context.canTag}
            onReact={context.onReact}
            onReply={context.onReply}
            present={context.present}
            flashing={message.id === context.flashId}
            classicLine={(body, below, after) => (
              <ClassicLine
                classic={classic}
                segments={classic.formats[event]}
                body={body}
                after={after}
                below={below}
                fields={{
                  time: formatClock(message.timestamp, clock) ?? "",
                  nick: message.sender.nick,
                  // A space where there is no mode keeps `< ash>` lined up
                  // with `<@teodor>`, as irssi sets it.
                  mode: prefix === "" ? " " : prefix,
                }}
              />
            )}
          />
        );
      })}
    </div>
  );
}

function SystemLine({
  message,
  segments,
  fields,
  classic,
  laidOut = false,
}: {
  message: ChatMessage;
  segments: Segment[];
  fields: Fields;
  classic: ClassicTheme;
  laidOut?: boolean;
}) {
  const transfer = useTransferFor(message.id);
  return (
    <div
      data-msgid={message.id}
      className={laidOut ? "selectable whitespace-pre-wrap" : "selectable"}
      style={{
        color:
          message.kind === "server"
            ? "var(--text-faint)"
            : "var(--text-secondary)",
      }}
    >
      <ClassicLine classic={classic} segments={segments} fields={fields} />
      {transfer !== undefined && <TransferControls transfer={transfer} />}
    </div>
  );
}

/**
 * A run of system lines, each written from its own format. One MODE line that
 * changed several people arrives as one message per person, all carrying the
 * same IRC line, so only the first of them is written.
 */
export function ClassicSystem({
  messages,
  classic,
  ownNick,
}: {
  messages: ChatMessage[];
  classic: ClassicTheme;
  ownNick: string | null;
}) {
  const clock = useAppStore((s) => s.presentation.clock);
  const messageSize = useAppStore((s) => s.presentation.messageSize);
  const [expanded, setExpanded] = useState(false);
  const presence = messages.filter((message) =>
    ["join", "part", "quit", "nick"].includes(message.kind),
  );
  const folds = presence.length > PRESENCE_LINES;

  const lines: ReactNode[] = [];
  let digestDrawn = false;
  messages.forEach((message, index) => {
    const time = formatClock(message.timestamp, clock) ?? "";
    if (message.kind === "mode" && index > 0) {
      const above = messages[index - 1]!;
      if (
        above.kind === "mode" &&
        above.raw !== "" &&
        above.raw === message.raw
      )
        return;
    }
    const event = SYSTEM_EVENT[message.kind];
    if (folds && event !== undefined && presence.includes(message)) {
      if (digestDrawn) return;
      digestDrawn = true;
      lines.push(
        <button
          key="digest"
          type="button"
          aria-expanded={expanded}
          onClick={() => setExpanded((open) => !open)}
          className="block w-full cursor-pointer text-left"
          style={{ color: "var(--text-secondary)" }}
        >
          <ClassicLine
            classic={classic}
            segments={classic.formats.digest}
            fields={{ time, text: describePresence(presence, ownNick) }}
          />
        </button>,
      );
      if (expanded) {
        for (const each of presence) {
          lines.push(
            <SystemLine
              key={each.id}
              message={each}
              classic={classic}
              segments={classic.formats[SYSTEM_EVENT[each.kind]!]}
              fields={{
                ...systemFields(each),
                time: formatClock(each.timestamp, clock) ?? "",
              }}
            />,
          );
        }
      }
      return;
    }
    lines.push(
      event === undefined ? (
        <SystemLine
          key={message.id}
          message={message}
          classic={classic}
          segments={SERVER_SEGMENTS}
          fields={{ time, text: stripIrcFormatting(message.text) }}
          laidOut={message.kind === "server" || message.kind === "client"}
        />
      ) : (
        <SystemLine
          key={message.id}
          message={message}
          classic={classic}
          segments={classic.formats[event]}
          fields={{ ...systemFields(message), time }}
        />
      ),
    );
  });

  return (
    <div
      data-ui="classic-system"
      style={{
        ...ROW_STYLE,
        fontSize: messageSize,
        lineHeight: "var(--timeline-body-leading)",
      }}
    >
      {lines}
    </div>
  );
}

/** A day changing, as a line of its own. */
export function ClassicDay({
  at,
  classic,
}: {
  at: string;
  classic: ClassicTheme;
}) {
  const messageSize = useAppStore((s) => s.presentation.messageSize);
  return (
    <div
      role="separator"
      style={{
        ...ROW_STYLE,
        paddingBlock: "var(--timeline-rule-gap)",
        fontSize: messageSize,
        color: "var(--classic-dim)",
      }}
    >
      <ClassicLine
        classic={classic}
        segments={classic.formats.day}
        fields={{ date: new Date(at).toDateString() }}
      />
    </div>
  );
}

/** A format drawn inline, with no columns: the composer's prompt. `{target}`
 * there is the conversation, drawn as a channel is on a line. */
export function ClassicText({ segments, target }: { segments: Segment[]; target: string }) {
  return (
    <>
      {segments.map((segment, index) => {
        if (segment.kind === "literal") return <Literal key={index} text={segment.text} />;
        if (segment.kind === "role")
          return (
            <span key={index} style={{ color: ROLE_COLOR[segment.role] }}>
              {segment.text}
            </span>
          );
        return (
          <span key={index} style={{ color: "var(--classic-channel)" }}>
            {target}
          </span>
        );
      })}
    </>
  );
}
