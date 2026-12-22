import { ipc } from "@/lib/ipc";
import { useAppStore } from "@/store";

/** Reads the composer's plugin buttons again. */
export async function refreshPluginActions(): Promise<void> {
  try {
    useAppStore.getState().setPluginActions(await ipc.pluginActions());
  } catch (reason) {
    console.warn("ircx could not list the plugins' buttons", reason);
    useAppStore.getState().setPluginActions([]);
  }
}
