import { getCurrentWindow } from "@tauri-apps/api/window";
import { insideTauri, ipc, onIrcxEvent } from "@/lib/ipc";
import { notifyForEvents } from "@/lib/notifications";
import { useAppStore } from "@/store";
import { targetKey } from "@/store/keys";
import type { BuildFeatures, IrcxEvent } from "@/types";

/** Connects the store to the backend: subscribe first, then load the opening snapshot. */
export async function startBridge(): Promise<() => void> {
  const held: IrcxEvent[] = [];
  let loaded = false;
  const stopFollowingFocus = followFocus();

  const unlisten = await onIrcxEvent((events) => {
    if (loaded) {
      useAppStore.getState().applyEvents(events);
      // After the store has taken them, so what is muted and what is on screen
      // are asked of the state the reader is looking at rather than the one
      // before this batch.
      notifyForEvents(events);
    } else held.push(...events);
  });

  const stop = () => {
    stopFollowingFocus();
    unlisten();
  };

  try {
    await loadSnapshot();
  } catch (reason) {
    // Undone before this is re-thrown.
    stop();
    throw reason;
  } finally {
    loaded = true;
    // The held events are what arrived while the snapshot was in flight, which
    // is the first fraction of a second of a launch.
    useAppStore.getState().applyEvents(held);
    held.length = 0;
  }

  return stop;
}

/** Tells the backend a conversation has been read when the pane showing it takes focus. */
function followFocus(): () => void {
  const appWindow = insideTauri() ? getCurrentWindow() : null;
  let focused = appWindow === null;
  let lastTarget: string | null = null;
  let lastUnread = 0;
  let stopped = false;
  let stopWindow = () => {};

  const markCurrent = (force = false) => {
    const state = useAppStore.getState();
    const view = state.activeViewId ? state.views[state.activeViewId] : undefined;
    if (!view || !view.network || view.target === "") {
      lastTarget = null;
      lastUnread = 0;
      return;
    }

    const at = targetKey(view.network, view.target);
    const unread = state.channels[at]?.unread ?? state.queries[at]?.unread ?? 0;
    const moved = at !== lastTarget;
    const grew = !moved && unread > lastUnread;
    lastTarget = at;
    lastUnread = unread;
    if (!focused || (!force && !moved && !grew)) return;

    // `mark_read` is `tell_if_connected`, so a conversation with no session
    // costs nothing and cannot fail in a way the user sees.
    void ipc.markRead(view.network, view.target).catch(() => {});
  };

  const stopStore = useAppStore.subscribe(() => markCurrent());
  if (appWindow !== null) {
    let focusVersion = 0;
    void (async () => {
      try {
        const unlisten = await appWindow.onFocusChanged(({ payload }) => {
          if (stopped) return;
          focusVersion += 1;
          focused = payload;
          if (focused) markCurrent(true);
        });
        if (stopped) {
          unlisten();
          return;
        }
        stopWindow = unlisten;

        const versionBeforeQuery = focusVersion;
        const initiallyFocused = await appWindow.isFocused();
        if (stopped || focusVersion !== versionBeforeQuery) return;
        focused = initiallyFocused;
        if (focused) markCurrent(true);
      } catch (reason) {
        focused = false;
        if (stopped) return;
        console.warn("ircx could not follow whether its window has focus", reason);
      }
    })();
  }

  return () => {
    stopped = true;
    stopStore();
    stopWindow();
  };
}

/** Which optional parts this build has. */
async function readFeatures(): Promise<BuildFeatures> {
  try {
    return await ipc.buildFeatures();
  } catch (reason) {
    console.warn("ircx could not ask which features this build has", reason);
    return { dcc: true, calls: true };
  }
}

/** The snapshot is the same state the events describe, so it goes in as
 * events: networks first, then the targets that hang off them. */
async function loadSnapshot(): Promise<void> {
  const [snapshot, bookmarks, transfers, calls, rooms, features] = await Promise.all([
    ipc.getSnapshot(),
    // Answered with nothing rather than failing, for the reason the transfers
    // below are: a conversation is not worth losing over the marks somebody put
    // on it.
    ipc.listBookmarks(null, null, 10_000).catch((reason: unknown) => {
      console.warn("ircx could not read the bookmarks", reason);
      return [];
    }),
    // Not part of the snapshot: a transfer is a live connection rather than
    // state a conversation has, and it outlives a reload of this window while
    // the events describing it do not.
    ipc.listTransfers().catch((reason: unknown) => {
      console.warn("ircx could not list the transfers in flight", reason);
      return [];
    }),
    // A call outlives a reload of this window, as a transfer does.
    ipc.listCalls().catch((reason: unknown) => {
      console.warn("ircx could not list the calls", reason);
      return [];
    }),
    ipc.listVoiceRooms().catch((reason: unknown) => {
      console.warn("ircx could not list the voice rooms", reason);
      return [];
    }),
    readFeatures(),
  ]);
  const { applyEvent } = useAppStore.getState();
  useAppStore.getState().setFeatures(features);

  for (const network of snapshot.networks) applyEvent({ type: "networkUpdated", network });
  for (const channel of snapshot.channels) applyEvent({ type: "channelUpdated", channel });
  for (const query of snapshot.queries) applyEvent({ type: "queryUpdated", query });
  for (const transfer of transfers) applyEvent({ type: "transferUpdated", transfer });
  for (const call of calls) applyEvent({ type: "callUpdated", call });
  for (const room of rooms) {
    applyEvent({ type: "voiceRoomUpdated", network: room.network, channel: room.channel, room });
  }
  useAppStore.getState().seedLastLines(snapshot.lastLines);
  for (const draft of snapshot.drafts) {
    const { network, target } = draft;
    useAppStore.getState().setDraftPresence(network, target, true);
    // The snapshot says which conversations hold one; the sidebar shows it.
    void ipc
      .getDraft(network, target)
      .then((text) => useAppStore.getState().setDraftText(network, target, text ?? ""))
      .catch((reason: unknown) => console.warn("ircx could not read a draft", reason));
  }
  for (const hit of bookmarks) {
    useAppStore.getState().setBookmarked(
      hit.message.network,
      hit.message.target,
      hit.message.id,
      true,
    );
  }

  // Member lists are not part of the snapshot.
  await Promise.all(
    snapshot.channels
      .filter((channel) => channel.joined)
      .map(async ({ network, name }) => {
        try {
          const members = await ipc.listMembers(network, name);
          applyEvent({ type: "membersReplaced", network, channel: name, members });
        } catch (reason) {
          // The channel still renders; the next NAMES fills the list in.
          console.warn(`ircx could not list the members of ${name}`, reason);
        }
      }),
  );
}
