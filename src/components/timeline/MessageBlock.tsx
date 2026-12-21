import type { ReactNode } from "react";
import type { ChatMessage } from "@/types";
import { nickColor } from "@/lib/nickColor";
import { CLOCK_FORMATS, type ClockFormat, type ClockSide } from "@/lib/theme";
import { useAppStore } from "@/store";
import { isHighlight, type HighlightRule } from "@/store/selectors";
import { Clock } from "./Clock";
import type { Group } from "./groups";
import { MessageRow } from "./MessageRow";
import { failureRuns, writesOwnNick } from "./rows";

const TIMELINE_BLOCK_WIDTH =
  "var(--timeline-rail-pad) + var(--timeline-spine-width) + var(--timeline-spine-gap) + var(--timeline-reading-measure, var(--timeline-measure)) + var(--timeline-actions-col) + var(--timeline-actions-gap) + 16px";
export const TIMELINE_BLOCK_MAX = `calc(${TIMELINE_BLOCK_WIDTH})`;

/** How wide the rail carries a name, in characters of the mono face. Fixed
 * rather than sized to what is on screen, for the reason the every-line
 * prefix is a prefix and not a column: a width that changed with the longest
 * name visible would move the spine with it. A name longer than this is
 * elided rather than given the room, which is `truncate`'s doing in the
 * component below — some fixed width always accepts that bargain for some
 * nick, and twenty was chosen over the sixteen `groups.ts` uses for
 * `ADDRESSED` once a service's own naming scheme (`growthetarget1987`,
 * `reactprobe70991234`) ran past it in practice. */
export const NICK_RAIL_CHARS = 20;

/**
 * The rail column's total width: `NICK_RAIL_CHARS` for the name itself, plus
 * two more when it wears brackets.
 *
 * The brackets sit outside the span that shrinks, so a name cut off still
 * closes with `>` rather than losing it to the ellipsis — but that only holds
 * the bracket itself onto the row; it does nothing about the room the name
 * gets. Left at a flat `NICK_RAIL_CHARS`, the brackets ate two characters out
 * of the column the name was promised, and a sixteen-character nick that fit
 * bare truncated the moment brackets were turned on. The column grows to keep
 * the promise instead.
 */
export function nickRailWidth(brackets: boolean): number {
  return NICK_RAIL_CHARS + (brackets ? 2 : 0);
}

/**
 * The ladder every block hangs from, in the columns a reader's choices open:
 * the clock at the rail, the nickname at the rail, the spine, and the
 * content. Either of the first two can be absent, both can, or both can
 * stand together — the clock naming where it sits relative to the nickname
 * once the nickname has nowhere else to go.
 */
export function timelineBlockLayout(
  spine: boolean,
  side: ClockSide,
  clock: ClockFormat,
  nickAtRail: boolean,
) {
  // "before-spine" always sends the clock to the rail. Otherwise the clock
  // was keeping `side` relative to the nickname in the content column — and
  // once the nickname leaves for the rail, that is where the clock has to
  // follow it to stay beside it at all.
  const clockAtRail = clock !== "off" && (side === "before-spine" || nickAtRail);
  const clockBeforeNick = side !== "right";
  const clockColumns = CLOCK_FORMATS.find((format) => format.id === clock)?.columns ?? 0;

  // "max-content", not a `ch` width here: this element is not set in the mono
  // face, so `ch` on it would measure the UI face's zero rather than the
  // clock's or the nickname's. Each rail item declares its own fixed width in
  // its own face instead — `Clock`'s `minWidth` and the truncated span below —
  // and a max-content track holds a column to exactly that.
  const tracks: string[] = [];
  let clockColumn: number | null = null;
  let nickColumn: number | null = null;
  const openColumn = () => {
    tracks.push("max-content", "8px");
    return tracks.length - 1;
  };

  if (clockAtRail && clockBeforeNick) clockColumn = openColumn();
  if (nickAtRail) nickColumn = openColumn();
  if (clockAtRail && !clockBeforeNick) clockColumn = openColumn();

  const spineColumn = tracks.length + 1;
  tracks.push(
    spine ? "var(--timeline-spine-width)" : "0",
    spine ? "var(--timeline-spine-gap)" : "0",
  );
  const contentColumn = tracks.length + 1;
  tracks.push("minmax(0, 1fr)");

  const extraWidth: string[] = [];
  if (clockAtRail) extraWidth.push(`${clockColumns}ch + 8px`);
  if (nickAtRail) extraWidth.push(`${NICK_RAIL_CHARS}ch + 8px`);

  return {
    clockAtRail,
    clockColumn,
    nickAtRail,
    nickColumn,
    columns: tracks.join(" "),
    contentColumn,
    maxWidth: extraWidth.length
      ? `calc(${TIMELINE_BLOCK_WIDTH} + ${extraWidth.join(" + ")})`
      : TIMELINE_BLOCK_MAX,
    spineColumn,
  };
}

/** How far a continuing block's spine reaches up into the one above: 2px where
 * the two meet, nothing once the theme's group gap is wider than that. */
const SPINE_OVERLAP = "min(0px, calc(var(--timeline-group-gap) - 2px))";

/** The part of the block gap a continuing block keeps outside its spine. Capped
 * at the block gap, so a compact density never sets a group's blocks further
 * apart than two blocks of different groups. */
const GROUP_GAP = "min(var(--timeline-group-gap), var(--timeline-block-gap))";

interface BlockProps {
  spine: boolean;
  /** What the spine is drawn in. The default marks a run of speech and no more. */
  spineTint?: string | undefined;
  /** This block continues a group the block above opened, so its spine has to
   * climb through the gap between them. Without it a group's rule breaks once
   * per author and a solid group reads as a dashed one. */
  spineContinues?: boolean;
  dimmed?: boolean;
  onSpineClick?: (() => void) | undefined;
  spinePressed?: boolean;
  railClock?: ReactNode;
  /** The head of a run's name, for a reader who put it at the rail. Undefined
   * where this block has none to show — a continuing run, an action, a
   * reader who wants it every line instead — and the column still opens
   * empty rather than closing, so the rail stays one width down the pane. */
  railNick?: ReactNode;
  children: ReactNode;
}

/**
 * The ladder every row hangs from: a spine, then the content column. Speech and
 * presence share it, so one left edge runs the length of the pane whatever any
 * given block turns out to contain.
 *
 * The clock used to open the ladder in a column of its own. It cost 120px
 * before the first word and printed only when the minute changed, so most rows
 * paid for it and left it empty. It is in the block header now.
 */
export function Block({
  spine,
  spineTint = "var(--border-strong)",
  spineContinues = false,
  dimmed = false,
  onSpineClick,
  spinePressed = false,
  railClock,
  railNick,
  children,
}: BlockProps) {
  const drawn = useAppStore((s) => s.presentation.spine);
  const align = useAppStore((s) => s.presentation.align);
  const clockSide = useAppStore((s) => s.presentation.clockSide);
  const clock = useAppStore((s) => s.presentation.clock);
  const nickAtRail = useAppStore((s) => s.presentation.nickAtRail);
  const layout = timelineBlockLayout(drawn, clockSide, clock, nickAtRail);
  // Closing the gap between two blocks of one group is the spine's doing: it is
  // what spans the gap and says they are one thing. With no spine to span it
  // the blocks would run together with nothing accounting for it, so the gap
  // comes back and the group is left to its name and its nick colours.
  const continues = drawn && spineContinues;

  return (
    <div
      className="grid"
      style={{
        width: "100%",
        maxWidth: layout.maxWidth,
        marginInline: align === "center" ? "auto" : undefined,
        opacity: dimmed ? "var(--disabled-opacity)" : undefined,
        gridTemplateColumns: layout.columns,
        paddingLeft: "var(--timeline-rail-pad)",
        paddingRight: "16px",
        // When a group continues, the gap between blocks splits: the theme's
        // `--timeline-group-gap` stays outside the spine and the rest moves onto
        // the content column, where the spine spans it. At 0 the two blocks
        // meet with nothing between them. Cancelling the padding with a
        // negative margin instead left a hairline of background at every
        // boundary — arithmetic that was one pixel out, on every author, all
        // the way down.
        paddingTop: continues ? GROUP_GAP : "var(--timeline-block-gap)",
      }}
    >
      {/* Every child names its own row as well as its column. Two items that
          each give only a column and leave the row to auto-placement do not
          reliably land in the same one — the packing cursor the spec leaves
          implementation-defined advanced past row 1 for the second of them,
          stacking a rail clock and a rail nickname that share no column
          instead of setting them side by side. */}
      {layout.clockAtRail && layout.clockColumn !== null && (
        <div data-ui="rail-clock" style={{ gridColumn: layout.clockColumn, gridRow: 1 }}>
          {railClock}
        </div>
      )}
      {layout.nickAtRail && layout.nickColumn !== null && (
        <div data-ui="rail-nick" style={{ gridColumn: layout.nickColumn, gridRow: 1 }}>
          {railNick}
        </div>
      )}
      {/* Rounded on the right only. The radius is for the hover fill and the
          focus ring, but a radius on this box rounds the left border with it,
          and that border is the rule — a rounded 2px stroke rasterises as an
          antialiased path instead of a snapped rect, so at 0.8 zoom it lost 5%
          of its colour along its length and faded over ~3px at both ends of
          every block. The neutral spine below, which has no radius, stayed
          exact: the hue that names a conversation was the dimmer of the two. */}
      {spine && drawn && onSpineClick !== undefined ? (
        <button
          type="button"
          data-spine="solid"
          data-ui="group-spine"
          className="rounded-r-[var(--radius-sm)] hover:bg-[var(--surface-hover)]"
          aria-label={spinePressed ? "Show all conversations" : "Focus this conversation"}
          aria-pressed={spinePressed}
          title={spinePressed ? "Show all conversations" : "Focus this conversation"}
          onClick={onSpineClick}
          style={{
            gridColumn: layout.spineColumn,
            gridRow: 1,
            width: "calc(var(--timeline-spine-width) + var(--timeline-spine-gap))",
            // A border rather than a fill: only a border can be dashed.
            borderLeftWidth: "var(--timeline-spine-width)",
            borderLeftStyle: "solid",
            borderLeftColor: spineTint,
            // Overlap the block above. Block heights are fractional, so a
            // boundary rounds either way and leaves a hairline of background at
            // some of them and not others — measured on a screenshot, invisible
            // in jsdom, and worse than a clean break because it reads as an
            // accident rather than as a division.
            //
            // Two, because one is a CSS pixel and the seam is a device one. The
            // window scale goes to the webview's own zoom (ZOOM_LEVELS bottoms
            // out at 0.8), where -1px buys 0.8 device px and stops closing it:
            // a group's rule came back dashed at one block per author.
            //
            // Only where the blocks meet. A theme that leaves a group gap wants
            // the break, and -2px would eat into it.
            marginTop: continues ? SPINE_OVERLAP : undefined,
          }}
        />
      ) : spine && drawn ? (
        <div
          data-spine="solid"
          style={{
            gridColumn: layout.spineColumn,
            gridRow: 1,
            borderLeftWidth: "var(--timeline-spine-width)",
            borderLeftStyle: "solid",
            borderLeftColor: spineTint,
            marginTop: continues ? SPINE_OVERLAP : undefined,
          }}
          aria-hidden="true"
        />
      ) : null}
      <div
        style={{
          gridColumn: layout.contentColumn,
          gridRow: 1,
          paddingTop: continues
            ? `calc(var(--timeline-block-gap) - ${GROUP_GAP})`
            : undefined,
        }}
      >
        {children}
      </div>
    </div>
  );
}

interface Props {
  messages: ChatMessage[];
  ownNick: string | null;
  highlight: HighlightRule;
  parentOf: (msgid: string) => ChatMessage | undefined;
  onJump: (msgid: string) => void;
  canTag: boolean;
  onReact: (msgid: string, emoji: string, active: boolean) => void;
  onReply: (msgid: string) => void;
  flashId: string | null;
  group: Group | null;
  opensGroup: boolean;
  /** Who is in the conversation, folded. A sender who is not cannot be
   * addressing anybody in it. */
  present: ReadonlySet<string>;
  focusedGroup?: string | null;
  onFocusGroup?: (group: string | null) => void;
}

/**
 * The name of a declared group, above the first block in it.
 *
 * Only the declared grade is named, because it is the only one a person named.
 * An addressed group carries no label — both people are in the blocks below in
 * their own colours, so a caption naming them says nothing new.
 */
function GroupName({ name, tint }: { name: string; tint: string }) {
  return (
    <div data-ui="group-name" className="flex items-baseline gap-2 text-[11px]">
      <span className="font-[family-name:var(--font-mono)] font-medium" style={{ color: tint }}>
        {name}
      </span>
    </div>
  );
}

/**
 * Whether the message above this one already quoted the same parent, and so
 * said what this one is answering.
 */
function repeatsQuote(messages: ChatMessage[], at: number): boolean {
  const above = messages[at - 1];
  const message = messages[at]!;
  return above !== undefined && message.replyTo !== null && message.replyTo === above.replyTo;
}

/**
 * One run of one person's lines: their name and the time stated once above it,
 * and every line beneath starting at the same left edge as the name.
 *
 * The nickname used to be printed beside every line, in a column sized to the
 * widest name the block held. Because a block was a minute, that column changed
 * width from one minute to the next and took the prose with it: five different
 * left edges on one screen of #libera-dev. The name is still written out in
 * full, being the identifier colour only reinforces — once, at the head.
 *
 * A reader who wants it on every line can have it, and this head is what goes
 * when they do: `SenderPrefix` in MessageRow states who and when in front of
 * each line instead. What does not come back is the column — the prefix is in
 * the flow of the prose, so the left edge is where the first word is and no
 * name can move it.
 */
export function MessageBlock({
  messages,
  ownNick,
  highlight,
  parentOf,
  onJump,
  canTag,
  onReact,
  onReply,
  flashId,
  group,
  opensGroup,
  present,
  focusedGroup = null,
  onFocusGroup,
}: Props) {
  const head = messages[0]!;
  const brackets = useAppStore((s) => s.presentation.nickBrackets);
  const clockSide = useAppStore((s) => s.presentation.clockSide);
  const clock = useAppStore((s) => s.presentation.clock);
  const nickAtRail = useAppStore((s) => s.presentation.nickAtRail);
  const everyLine = useAppStore((s) => s.presentation.nickEveryLine);
  const compactSingletons = useAppStore((s) => s.presentation.compactSingletons);
  const nickColors = useAppStore((s) => s.presentation.nickColors);
  const spineColors = useAppStore((s) => s.presentation.spineColors);
  const compactSingleton = compactSingletons && messages.length === 1 && !writesOwnNick(head.kind);
  const addressed = messages.some((message) => isHighlight(message, highlight, present));
  const failures = failureRuns(messages);
  // A rule raises a message to the same loudness a mention has — the badge
  // does not distinguish them — so the spine says so the same way. Which line
  // and which rule is on the row, where the message is.
  const raised = messages.some((message) => (message.raisedBy ?? []).length > 0);

  // The group keeps the spine; a mention takes it only where there is no group
  // to lose.
  //
  // This was the other way round, on the argument that a mention has nowhere
  // else to go. It has two: the block prints "X addressed you by name" above
  // the run, and the row itself is tinted. The spine was a third mark on the
  // same message and the only one carrying something the others cannot — which
  // conversation it belongs to.
  //
  // Watching an exchange settled it. A reply to you names you, because that is
  // what replying on IRC is, so the accent took the second block of every
  // exchange the reader was in and the hue survived only on conversations
  // between other people.
  const groupTint = group === null ? undefined : nickColor(group.opener);
  // Outside a group the spine is neutral, unless the theme or the reader has
  // asked for every speaker's colour; then the run takes its speaker's, as its
  // name does. A group still overrides it, so a conversation reads as one hue
  // down the rail, and a mention still takes the accent.
  const speakerTint =
    spineColors === "speakers" && nickColors ? nickColor(head.sender.nick) : undefined;
  const spineTint = groupTint ?? (addressed || raised ? "var(--accent)" : speakerTint);

  const showsHead = !(writesOwnNick(head.kind) || everyLine || compactSingleton);
  const label = brackets ? `<${head.sender.nick}>` : head.sender.nick;
  const nameColor = nickColors ? nickColor(head.sender.nick) : "var(--text-primary)";
  const name = showsHead ? (
    <span
      data-ui="message-nick"
      className="font-[family-name:var(--font-mono)] text-[13px] font-semibold"
      style={{ color: nameColor }}
    >
      {label}
    </span>
  ) : null;
  // Right-aligned against the spine and cut off rather than given the room, so
  // a name longer than the column never moves it — the same bargain the
  // clock's own column keeps with the widest hour of the day. `text-align:
  // right` on the whole run is what does the right-aligning: a short `<syk>`
  // has nothing else pinning it to either end, so without it the run falls
  // back to sitting at the *left* of the column, opening a gap between `<`
  // and the name instead of before it.
  //
  // The name's own box is a *maximum* of `NICK_RAIL_CHARS`, not a width: a
  // width would hold every name to exactly sixteen characters of box whether
  // or not it had that many to show, reopening the same gap for anything
  // shorter. A flex-shrink split was tried before this and rejected for the
  // opposite failure — the browser gives a shrunk flex sibling whatever is
  // left of the row to the sub-pixel, and a name landing exactly at the limit
  // had nothing to spare when the mono face's own metrics rounded a hair
  // short, truncating sixteen real characters to fourteen and an ellipsis.
  // `max-width` compares the name's own measured width against its own
  // declared bound rather than subtracting two siblings from a shared total,
  // which is what makes it hold exactly at the limit instead of just under.
  const railNick =
    showsHead && nickAtRail ? (
      <span
        className="block text-right font-[family-name:var(--font-mono)] text-[13px] font-semibold whitespace-nowrap"
        style={{ width: `${nickRailWidth(brackets)}ch`, color: nameColor }}
        title={head.sender.nick}
      >
        {brackets && "<"}
        <span
          data-part="nick"
          className="inline-block truncate align-bottom"
          style={{ maxWidth: `${NICK_RAIL_CHARS}ch` }}
        >
          {head.sender.nick}
        </span>
        {brackets && ">"}
      </span>
    ) : undefined;
  // Nothing to line the prose up behind when the clock prints nothing, and
  // nothing left in the content column to line up behind once the name has
  // moved to the rail — the clock followed it there too.
  const leadingClock = !nickAtRail && clockSide === "left" && clock !== "off";

  const rows = messages.map((message, at) => (
    <MessageRow
      key={message.id}
      failure={failures[at]!}
      message={message}
      quotedAbove={repeatsQuote(messages, at)}
      ownNick={ownNick}
      highlight={highlight}
      parentOf={parentOf}
      onJump={onJump}
      canTag={canTag}
      onReact={onReact}
      onReply={onReply}
      present={present}
      flashing={message.id === flashId}
      prefixSender={compactSingleton}
    />
  ));

  return (
    <Block
      spine
      spineTint={spineTint}
      spineContinues={group !== null && !opensGroup}
      dimmed={focusedGroup !== null && group?.id !== focusedGroup}
      onSpineClick={group === null || onFocusGroup === undefined ? undefined : () => onFocusGroup(group.id)}
      spinePressed={group !== null && group.id === focusedGroup}
      railClock={<Clock at={head.timestamp} column />}
      railNick={railNick}
    >
      {opensGroup && group !== null && group.name !== null && (
        <GroupName name={group.name} tint={groupTint ?? "var(--text-faint)"} />
      )}
      {/* Why the run is marked, in the words for it. A tint on its own leaves
          the reader to work out what the client noticed, and the answer — your
          name is in here — is the one thing they cannot get from the colour.
          Certain rather than inferred: it is their own nick, matched by the
          same pattern that decided to highlight the row at all. */}
      {addressed && (
        <div className="text-[11px]" style={{ color: "var(--text-faint)" }}>
          <span style={{ color: nickColors ? nickColor(head.sender.nick) : "var(--text-primary)" }}>
            {head.sender.nick}
          </span>{" "}
          addressed
          you by name
        </div>
      )}
      {/* The name in front of the clock, the clock in front of the name, or
          neither: an action and a notice write their own nick into the body,
          a reader who asked for the name on every line is about to be told who
          and when by each row for itself, and a reader who put the name at the
          rail has already been told by `railNick` above — the header line it
          otherwise opens is one more place saying the same thing. */}
      {name === null || nickAtRail ? (
        rows
      ) : leadingClock ? (
        /* The clock opens a column and the run is set beside it, so the prose
           starts under the name exactly as it does with the clock behind it.
           A grid rather than an indent: the column is as wide as the clock in
           the mono face the reader chose, which is a width this element cannot
           name in pixels. `Clock` holds it to the widest the format prints, so
           the edge does not move when the hour rolls over to two digits. */
        <div
          data-ui="clock-column"
          className="grid items-baseline"
          style={{ gridTemplateColumns: "max-content minmax(0, 1fr)", columnGap: "8px" }}
        >
          <Clock at={head.timestamp} column />
          <div data-ui="message-head">{name}</div>
          <div style={{ gridColumn: 2 }}>{rows}</div>
        </div>
      ) : (
        <>
          <div data-ui="message-head" className="flex items-baseline gap-2">
            {name}
            {clockSide === "right" && <Clock at={head.timestamp} />}
          </div>
          {rows}
        </>
      )}
    </Block>
  );
}
