import { ipc } from "@/lib/ipc";
import { useAppStore } from "@/store";

/** Reads the installed plugins into the store at startup, because the status
 * bar reports them whether or not the sheet has ever been opened. */
export async function loadPlugins(): Promise<void> {
  try {
    useAppStore.getState().setPlugins(await ipc.listPlugins());
  } catch (reason) {
    useAppStore
      .getState()
      .setPluginsUnavailable(
        typeof reason === "string" && reason.length > 0
          ? reason
          : "The installed plugins could not be read.",
      );
  }
}
