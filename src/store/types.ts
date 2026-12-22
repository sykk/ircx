import type {
  BrokenTheme,
  DensityId,
  ClassicEditsByTheme,
  Overrides,
  Presentation,
  PresentationChoices,
  TypographyChoices,
  Theme,
  Typography,
} from "@/lib/theme";
import type {
  BuildFeatures,
  Call,
  Channel,
  ChannelListing,
  ChatMessage,
  Member,
  Network,
  Query,
  Transfer,
  VoiceRoom,
} from "@/types";
import type { SectionId } from "@/components/settings/sections";
import type { TargetKey } from "./keys";

export interface ActiveTarget {
  network: string;
  target: string;
}

export type ViewId = string;

/** One chat pane. */
export interface ChatView {
  id: ViewId;
  network: string;
  /** Channel or query, or `SERVER_TARGET` for the network's console. */
  target: string;
  /** Nick whose inspector is open in this view's context panel. */
  selectedUser: string | null;
  /** On a console target, whether the pane shows the protocol log instead of
   * what the server said. */
  raw: boolean;
}

export interface ConsoleInput {
  text: string;
  /** Why core refused the last command sent from this box, drawn above it. */
  error: string | null;
}

/** `row` puts the two panes side by side, `column` stacks them. */
export type SplitDirection = "row" | "column";
export type SidebarFilter = "unread" | "mentions" | "drafts" | null;
export type SearchMode = "search" | "bookmarks" | "attention";

export interface IrcLinkSetup {
  host: string;
  port: number;
  tls: boolean;
  target: string | null;
}

/** How the panes divide the window. */
export type Layout =
  | { type: "view"; id: ViewId }
  | {
      type: "split";
      direction: SplitDirection;
      children: [Layout, Layout];
      /** Share of the split the first child takes, 0 to 1. */
      ratio?: number;
    };

/** `Layout` as it survives a restart. */
export type StoredLayout =
  | { type: "view"; network: string; target: string; raw: boolean }
  | {
      type: "split";
      direction: SplitDirection;
      children: [StoredLayout, StoredLayout];
      ratio?: number;
    };

export interface TimelineState {
  messages: ChatMessage[];
  /** msgid of the first message below the unread rule; null when caught up. */
  unreadFrom: string | null;
  /** Where the server says this reader stopped, as a server timestamp, or null
   * where nothing has said. */
  readMarker: string | null;
  /** False once the backend reports no older messages remain. */
  hasMore: boolean;
  /** The newest message of a window that does not reach the present, and null
   * while the timeline is the live conversation. */
  detachedAt: string | null;
  loadingOlder: boolean;
  /** The message the server was last asked for the page behind, and null before
   * it has been asked anything. */
  askedBehind: string | null;
}

/** Split into three, and the split is load-bearing. */
export interface AppState {
  // World.
  networks: Record<string, Network>;
  /** Pinned networks first, then the remaining names; networks arrive unordered. */
  networkOrder: string[];
  channels: Record<TargetKey, Channel>;
  queries: Record<TargetKey, Query>;
  members: Record<TargetKey, Member[]>;
  timelines: Record<TargetKey, TimelineState>;
  /** nick -> epoch ms when the indicator expires. */
  typing: Record<TargetKey, Record<string, number>>;
  /** Who is ignored, per network, spelled as it was typed. */
  ignored: Record<string, string[]>;
  /** The server msgid the next message in a conversation answers. */
  replyTo: Record<TargetKey, string>;
  /** Lines already sent in a conversation, newest first, for the composer to recall. */
  inputHistory: Record<TargetKey, string[]>;
  /** Conversations whose persisted composer holds unsent text. */
  drafts: Record<TargetKey, boolean>;
  /** What those say, for the sidebar's preview line. A pause in the typing
   * behind the composer, so a keystroke does not redraw the list. */
  draftText: Record<TargetKey, string>;
  /** The newest thing said in each conversation, for the sidebar's preview
   * line: from the archive at startup, then from what arrives. */
  lastLines: Record<TargetKey, ChatMessage>;
  bookmarks: Record<TargetKey, string[]>;
  /** Raw protocol log per network, capped; the console pane's raw view. */
  rawLog: Record<string, string[]>;
  /** The last `LIST` a network answered, whole. */
  channelList: Record<string, { channels: ChannelListing[]; truncated: boolean }>;
  /** Why the window could not read its own data at startup, or `null` when it
   * did — which is also the state while it is still trying. */
  startupFailure: string | null;
  /** Files moving between this client and one other person, by transfer id. */
  transfers: Record<string, Transfer>;
  /** Calls ringing, running or ended, by call id. */
  calls: Record<string, Call>;
  /** Opted-in channels' voice rooms, by `targetKey`. */
  voiceRooms: Record<string, VoiceRoom>;
  /** The call whose side panel was closed, by its place in `calls`: it runs
   * on in the sidebar's call bar until the reader goes back to it. */
  callPanelClosed: string | null;
  /** When a network was seen to disconnect, in epoch ms. One that was never
   * connected this run is not here. */
  disconnectedAt: Record<string, number>;

  // View.
  views: Record<ViewId, ChatView>;
  /** Where each pane is reading, as the id of the timeline row at the top of
   * its screen, or `null` for one following the live edge. */
  viewAnchor: Record<ViewId, string | null>;
  /** Message a pane should center once it is present in the rendered window. */
  messageJump: Record<ViewId, string>;
  /** Panes to put back at the live edge, set by the composer that sent a line. */
  latestJump: Record<ViewId, true>;
  /** What is typed into each console pane's command box, and the refusal under it. */
  consoleInput: Record<ViewId, ConsoleInput>;
  /** Where each pane showing the protocol log is reading, as the index of the
   * line at the top of its screen, or `null` for one following the tail. */
  rawAnchor: Record<ViewId, number | null>;
  /** Why the last line each pane tried to send was refused, drawn above its composer. */
  composerError: Record<ViewId, string | null>;
  /** Depth-first pane order, derived from `layout`. */
  viewOrder: ViewId[];
  activeViewId: ViewId | null;
  /** Null until the first view opens. */
  layout: Layout | null;
  /** The section settings is open on, or null while it is closed. */
  settings: SectionId | null;

  // Chrome.
  /** Panes whose member list the user has hidden. */
  rosterHidden: Record<ViewId, boolean>;
  /** What each pane's roster is narrowed to. */
  memberFilter: Record<ViewId, string>;
  paletteOpen: boolean;
  shortcutsOpen: boolean;
  searchOpen: boolean;
  searchMode: SearchMode;
  /** Which screen the Networks page is on: null for the list, otherwise the id
   * of the network whose form is open — or null inside, for one that does not
   * exist yet. */
  setup: { network: string | null; link?: IrcLinkSetup } | null;
  /** Which optional parts this build has. */
  features: BuildFeatures;
  /** The network whose channel list is on screen, or null. */
  channelsOpen: string | null;
  /** The words that raise a conversation beside the reader's nickname, as the
   * backend holds them. */
  highlightWords: string[];
  /** After how many idle minutes to say the reader is away, `null` for never. */
  awayAfter: number | null;
  /** The names whose lines never raise the reader, as the backend holds them. */
  hushedNicks: string[];
  collapsedNetworks: Record<string, boolean>;
  sidebarWidth: number;
  /** Fits more network and conversation rows without changing their type. */
  sidebarCompact: boolean;
  /** Each conversation's last line under its name, which shows channel text in
   * the sidebar: off for screen sharing. */
  sidebarPreviews: boolean;
  sidebarFilter: SidebarFilter;
  /** Networks held above the alphabetical remainder, in pin order. */
  pinnedNetworks: string[];
  pinnedTargets: TargetKey[];
  /** What somebody dragged the member list to, or null while it is still sizing
   * itself to the longest name in it. */
  rosterWidth: number | null;
  /** Most recent first. */
  recent: TargetKey[];
  /** Every theme that loaded, the two built-ins first. */
  themes: Theme[];
  /** Directories that did not load, and why. */
  brokenThemes: BrokenTheme[];
  /** The theme in force. */
  themeId: string;
  /** The timeline's vertical rhythm. */
  density: DensityId;
  /** The spine, the clock and the nickname: what the timeline draws, and in
   * what order, as against what colour it draws it in. */
  presentation: Presentation;
  /** The fields of `presentation` the reader set, and only those. */
  presentationChoices: PresentationChoices;
  /** The two faces and the window scale. */
  typography: Typography;
  /** The fields of `typography` the reader set, and only those; the theme in
   * force supplies faces beneath them. */
  typographyChoices: TypographyChoices;
  /** What the person changed about each theme, keyed by theme id. */
  overrides: Overrides;
  /** What the person changed about how each classic theme writes its lines,
   * keyed by theme id for the same reason. */
  classicEdits: ClassicEditsByTheme;
}
