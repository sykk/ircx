import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { openPath, openUrl } from "@tauri-apps/plugin-opener";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type {
  ArchiveScope,
  ArchiveSummary,
  AppSnapshot,
  BuildFeatures,
  Attachment,
  Call,
  AudioDevices,
  MediaDevice,
  CallSettings,
  ChatMessage,
  CommandOutcome,
  ComposerAction,
  HistoryRequest,
  IgnoredPerson,
  InstalledPlugin,
  IrcxEvent,
  Member,
  MutedConversation,
  NetworkConfig,
  PageBackOutcome,
  PluginGrants,
  PluginPermissionInfo,
  Query,
  SearchHit,
  SearchRequest,
  ThemeSource,
  Transfer,
  TransferSettings,
  TraySettings,
  WatchedPerson,
} from "@/types";
import { SERVER_TARGET } from "@/types";

/** A file dragged onto the window, with the path a plugin's action needs. */
interface FileDrop {
  kind: "over" | "drop" | "leave";
  paths: string[];
}

/** Whether this is running inside the app rather than a plain browser or vitest. */
export function insideTauri(): boolean {
  return "__TAURI_INTERNALS__" in window;
}

/** The window's own drop events, not the webview's. */
export function onFileDrop(handler: (event: FileDrop) => void): Promise<() => void> {
  if (!insideTauri()) return Promise.resolve(() => {});
  return getCurrentWebview().onDragDropEvent((event) => {
    const payload = event.payload;
    handler({
      kind: payload.type === "enter" ? "over" : (payload.type as FileDrop["kind"]),
      paths: "paths" in payload ? payload.paths : [],
    });
  });
}

const EVENT_CHANNEL = "ircx://event";
const THEMES_CHANNEL = "ircx://themes";
/** A channel or a nick — something the server will accept as a recipient. */
function isConversation(target: string): boolean {
  return target !== "" && target !== SERVER_TARGET;
}

/** Mirrors the Rust handlers in `src-tauri/src/commands.rs`. */
export const ipc = {
  getSnapshot: () => invoke<AppSnapshot>("get_snapshot"),
  /** Which optional parts this build was compiled with. */
  buildFeatures: () => invoke<BuildFeatures>("build_features"),
  listNetworkConfigs: () => invoke<NetworkConfig[]>("list_network_configs"),
  saveNetwork: (config: NetworkConfig) =>
    invoke<string>("save_network", { config }),
  registerAccount: (network: string, account: string, password: string, email: string) =>
    invoke<void>("register_account", { network, account, password, email }),
  removeNetwork: (network: string) => invoke<void>("remove_network", { network }),
  showMessageNotification: (
    title: string,
    body: string,
    network: string,
    target: string,
    messageId: string,
  ) => invoke<void>("show_message_notification", { title, body, network, target, messageId }),

  connectNetwork: (network: string) => invoke<void>("connect_network", { network }),
  disconnectNetwork: (network: string, quitMessage?: string) =>
    invoke<void>("disconnect_network", { network, quitMessage: quitMessage ?? null }),

  joinChannel: (network: string, channel: string, key?: string) =>
    invoke<void>("join_channel", { network, channel, key: key ?? null }),
  openQuery: (network: string, nick: string) =>
    invoke<Query>("open_query", { network, nick }),
  closeTarget: (network: string, target: string) =>
    invoke<void>("close_target", { network, target }),

  /** `replyTo` is the server msgid this message answers, and follows the same
   * rule as `react` below. */
  submitInput: (network: string, target: string, input: string, replyTo?: string) =>
    invoke<CommandOutcome>("submit_input", {
      network,
      target,
      input,
      replyTo: replyTo ?? null,
    }),
  /** Reacting has no command of its own: it is `/react`, spelled here so the
   * timeline does not have to know it. */
  react: (network: string, target: string, message: string, emoji: string, active: boolean) =>
    invoke<CommandOutcome>("submit_input", {
      network,
      target,
      input: `${active ? "/react" : "/unreact"} ${message} ${emoji}`,
      replyTo: null,
    }),

  listMembers: (network: string, channel: string) =>
    invoke<Member[]>("list_members", { network, channel }),
  archiveSummary: (network: string | null, target: string | null) =>
    invoke<ArchiveSummary>("archive_summary", { network, target }),
  setRetention: (network: string, target: string | null, days: number | null) =>
    invoke<void>("set_retention", { network, target, days }),
  highlightWords: () => invoke<string[]>("highlight_words"),
  setHighlightWords: (words: string[]) => invoke<void>("set_highlight_words", { words }),
  hushedNicks: () => invoke<string[]>("hushed_nicks"),
  setHushedNicks: (nicks: string[]) => invoke<void>("set_hushed_nicks", { nicks }),
  mutedConversations: () => invoke<MutedConversation[]>("muted_conversations"),
  setMuted: (network: string, target: string | null, muted: boolean) =>
    invoke<void>("set_muted", { network, target, muted }),
  ignoredPeople: () => invoke<IgnoredPerson[]>("ignored_people"),
  setIgnored: (network: string, nick: string, ignored: boolean) =>
    invoke<void>("set_ignored", { network, nick, ignored }),
  watchedPeople: () => invoke<WatchedPerson[]>("watched_people"),
  setWatched: (network: string, nick: string, watched: boolean) =>
    invoke<void>("set_watched", { network, nick, watched }),
  exportArchive: (scope: ArchiveScope, path: string) =>
    invoke<number>("export_archive", { scope, path }),
  exportProfile: (path: string, contents: string) =>
    invoke<number>("export_profile", { path, contents }),
  readProfile: (path: string) => invoke<string>("read_profile", { path }),
  deleteArchive: (scope: ArchiveScope) => invoke<void>("delete_archive", { scope }),

  loadHistory: (req: HistoryRequest) => invoke<ChatMessage[]>("load_history", { req }),
  loadHistoryAround: (network: string, target: string, messageId: string, limit: number) =>
    invoke<ChatMessage[]>("load_history_around", { network, target, messageId, limit }),
  /** What the server holds behind the archive, asked for once the archive has run out. */
  pageBack: (network: string, target: string, from: string, msgid: string | null, ask: string) =>
    isConversation(target)
      ? invoke<PageBackOutcome>("page_back", { network, target, from, msgid, ask })
      : Promise.resolve<PageBackOutcome>("end"),
  searchHistory: (req: SearchRequest) => invoke<SearchHit[]>("search_history", { req }),
  listBookmarks: (network: string | null, target: string | null, limit: number) =>
    invoke<SearchHit[]>("list_bookmarks", { network, target, limit }),
  setBookmark: (network: string, target: string, messageId: string, active: boolean) =>
    invoke<void>("set_bookmark", { network, target, messageId, active }),
  setBookmarkNote: (network: string, target: string, messageId: string, note: string) =>
    invoke<void>("set_bookmark_note", { network, target, messageId, note }),
  markRead: (network: string, target: string) =>
    invoke<void>("mark_read", { network, target }),
  /** Silent for anything that is not a conversation. */
  setTyping: (network: string, target: string, active: boolean) =>
    isConversation(target)
      ? invoke<void>("set_typing", { network, target, active })
      : Promise.resolve(),

  /** Asked when an inspector opens on somebody whose real name is not known. */
  lookUpMember: (network: string, nick: string) =>
    invoke<void>("look_up_member", { network, nick }),

  loadPreview: (url: string) => invoke<Attachment>("load_preview", { url }),
  getDraft: (network: string, target: string) =>
    invoke<string | null>("get_draft", { network, target }),
  setDraft: (network: string, target: string, text: string) =>
    invoke<void>("set_draft", { network, target, text }),

  /** How calls reach the other side. The TURN password is never read back:
   * leave it `null` to keep the one already kept. */
  callSettings: () => invoke<CallSettings>("call_settings"),
  setCallSettings: (settings: CallSettings) => invoke<void>("set_call_settings", { settings }),
  listAudioDevices: () => invoke<AudioDevices>("list_audio_devices"),
  listCameras: () => invoke<MediaDevice[]>("list_cameras"),
  /** Opens the microphone alone and hands its level, 0 to 1, to `onLevel`;
   * a level below 0 means the test is over. Returns a function that stops it. */
  testMicrophone: (
    input: string | null,
    onLevel: (level: number) => void,
    onError: (reason: unknown) => void,
  ): (() => void) => {
    const channel = new Channel<number>();
    channel.onmessage = onLevel;
    invoke<void>("test_microphone", { input, onLevel: channel }).catch(onError);
    return () => {
      channel.onmessage = () => {};
      invoke<void>("stop_microphone_test").catch(() => {});
    };
  },
  setCallCamera: (network: string, id: string, on: boolean) =>
    invoke<void>("set_call_camera", { network, id, on }),
  /** A call's pictures, each handed to `onPicture` as it arrives, until the
   * returned function is called. */
  watchCallVideo: (id: string, onPicture: (buffer: ArrayBuffer) => void): (() => void) => {
    const channel = new Channel<ArrayBuffer>();
    channel.onmessage = onPicture;
    invoke<void>("watch_call_video", { id, onPicture: channel }).catch((reason: unknown) => {
      console.warn("ircx could not watch the call's video", reason);
    });
    return () => {
      channel.onmessage = () => {};
      invoke<void>("unwatch_call_video", { id }).catch(() => {});
    };
  },
  /** Every network's calls, ringing, running or recently ended. */
  listCalls: () => invoke<Call[]>("list_calls"),
  /** Rings one person; a call already running goes on hold. */
  startCall: (network: string, nick: string, video: boolean) =>
    invoke<Call>("start_call", { network, nick, video }),
  acceptCall: (network: string, id: string, video: boolean) =>
    invoke<void>("accept_call", { network, id, video }),
  declineCall: (network: string, id: string) => invoke<void>("decline_call", { network, id }),
  hangUp: (network: string, id: string) => invoke<void>("hang_up", { network, id }),
  holdCall: (network: string, id: string, held: boolean) =>
    invoke<void>("hold_call", { network, id, held }),
  setCallMuted: (network: string, id: string, muted: boolean) =>
    invoke<void>("set_call_muted", { network, id, muted }),
  /** Where received files land and what this client can say about reaching it. */
  transferSettings: () => invoke<TransferSettings>("transfer_settings"),
  setTransferSettings: (settings: TransferSettings) =>
    invoke<void>("set_transfer_settings", { settings }),
  /** `available` is answered fresh each call: whether the desktop gave this
   * client a status icon is a fact about the session, not a stored choice. */
  awayAfter: () => invoke<number | null>("away_after"),
  setAwayAfter: (minutes: number | null) => invoke<void>("set_away_after", { minutes }),
  setIdle: (idle: boolean) => invoke<void>("set_idle", { idle }),
  traySettings: () => invoke<TraySettings>("tray_settings"),
  setCloseToTray: (hide: boolean) => invoke<void>("set_close_to_tray", { hide }),
  /** Every network's transfers. */
  listTransfers: () => invoke<Transfer[]>("list_transfers"),
  /** Offers a file to one person. */
  offerFile: (network: string, target: string, path: string) =>
    invoke<Transfer>("offer_file", { network, target, path }),
  /** Takes an offer. */
  acceptTransfer: (network: string, id: string, path: string | null) =>
    invoke<void>("accept_transfer", { network, id, path }),
  declineTransfer: (network: string, id: string) =>
    invoke<void>("decline_transfer", { network, id }),
  cancelTransfer: (network: string, id: string) =>
    invoke<void>("cancel_transfer", { network, id }),

  listThemes: () => invoke<ThemeSource[]>("list_themes"),
  /** Copies a theme folder in and answers with the id it landed under. */
  installTheme: (source: string) => invoke<string>("install_theme", { source }),
  /** Writes a theme made here into the themes directory under its id. */
  saveTheme: (theme: ThemeSource) => invoke<string>("save_theme", { theme }),
  themesDirectory: () => invoke<string>("themes_directory"),

  listPlugins: () => invoke<InstalledPlugin[]>("list_plugins"),
  /** The plain-terms line each permission is shown as. */
  pluginPermissions: () => invoke<PluginPermissionInfo[]>("plugin_permissions"),
  /** `source` is a folder holding a `plugin.json` and its script. */
  installPlugin: (source: string) => invoke<InstalledPlugin>("install_plugin", { source }),
  /** The whole grant set, not a change to it: revoking is granting less. */
  setPluginGrants: (plugin: string, grants: PluginGrants) =>
    invoke<InstalledPlugin>("set_plugin_grants", { plugin, grants }),
  removePlugin: (plugin: string) => invoke<void>("remove_plugin", { plugin }),
  /** `null` clears the setting. */
  setPluginSetting: (plugin: string, key: string, value: string | null) =>
    invoke<InstalledPlugin>("set_plugin_setting", { plugin, key, value }),
  /** The buttons plugins add beside the composer. */
  pluginActions: () => invoke<ComposerAction[]>("plugin_actions"),
  /** `files` only for an action that picks them: the paths the picker or a drop gave. */
  pressPluginAction: (
    network: string,
    target: string,
    plugin: string,
    action: string,
    files: string[],
  ) =>
    invoke<CommandOutcome>("press_plugin_action", { network, target, plugin, action, files }),
  cancelPluginRequest: (network: string, id: string) =>
    invoke<void>("cancel_plugin_request", { network, id }),

  /** Says `message` to a screen reader, through the window rather than the page. */
  announce: (message: string) => invoke<void>("announce", { message }),

  /** The SHA-256 of a certificate file, lowercase hex, for the user to register
   * with their account service. */
  certificateFingerprint: (path: string) =>
    invoke<string>("certificate_fingerprint", { path }),

  /** The instrument's lines, appended to the file `IRCX_PROBE` names. */
  probe: (lines: string[]) => invoke<void>("probe", { lines }),
};

/** Hands a URL to the system browser. */
export async function openExternal(url: string): Promise<void> {
  await openUrl(url);
}

/** Shows a directory in the file manager. */
export async function revealFolder(path: string): Promise<void> {
  await openPath(path);
}

/** Scales the whole window, using the webview's own zoom rather than a stylesheet. */
export async function setWindowZoom(factor: number): Promise<void> {
  try {
    await getCurrentWebview().setZoom(factor);
  } catch (reason) {
    console.warn("ircx could not set the window scale", reason);
  }
}

/** The native folder picker, or null if it was dismissed. */
export async function chooseFolder(title: string): Promise<string | null> {
  const picked = await open({ directory: true, title });
  return typeof picked === "string" ? picked : null;
}

/** The native file picker, or null if it was dismissed. */
export async function chooseFile(
  title: string,
  filters: { name: string; extensions: string[] }[],
): Promise<string | null> {
  const picked = await open({ directory: false, multiple: false, title, filters });
  return typeof picked === "string" ? picked : null;
}

/** The native file picker taking as many files as the user selects, or null if it was dismissed. */
export async function chooseFiles(title: string): Promise<string[] | null> {
  const picked = await open({ directory: false, multiple: true, title });
  return Array.isArray(picked) ? picked : null;
}

/** The native save dialog, or null if it was dismissed. */
export async function chooseSavePath(
  defaultPath: string,
  filters: { name: string; extensions: string[] }[],
): Promise<string | null> {
  return await save({ defaultPath, filters });
}

/** Tauri rejects with the handler's user-facing string; anything else is a bug
 * in the bridge and gets the caller's sentence instead. */
export function reasonOr(reason: unknown, fallback: string): string {
  return typeof reason === "string" && reason.trim() !== "" ? reason : fallback;
}

/** The backend delivers a window's worth of events as one message, so the
 * handler takes the batch and the store writes once for it. */
export function onIrcxEvent(handler: (events: IrcxEvent[]) => void) {
  return listen<IrcxEvent[]>(EVENT_CHANNEL, (e) => handler(e.payload));
}

/** Fires with the whole themes directory whenever a file in it changes. */
export function onThemesChanged(handler: (themes: ThemeSource[]) => void) {
  return listen<ThemeSource[]>(THEMES_CHANNEL, (e) => handler(e.payload));
}
