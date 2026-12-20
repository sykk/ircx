import { ipc } from "@/lib/ipc";
import { useAppStore } from "@/store";

/** Reads the composer's plugin buttons again. Called at startup and after the
 * plugins page installs, grants or removes, which are the only things that
 * change them. A failure leaves no buttons rather than stale ones: a button for
 * a plugin that was just removed would only say so when pressed. */
export async function refreshPluginActions(): Promise<void> {
  try {
    useAppStore.getState().setPluginActions(await ipc.pluginActions());
  } catch (reason) {
    console.warn("ircx could not list the plugins' buttons", reason);
    useAppStore.getState().setPluginActions([]);
  }
}
