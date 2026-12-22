import { ipc } from "@/lib/ipc";
import { useAppStore } from "@/store";

/** Reads the words that raise a conversation into the store. */
export async function loadHighlightWords(): Promise<void> {
  try {
    useAppStore.getState().setHighlightWords(await ipc.highlightWords());
  } catch (reason) {
    // The nick on its own is what the rule was before anybody added a word, so
    // a list that cannot be read leaves the timeline quieter than it should be
    // rather than wrong about who said what.
    console.warn("ircx could not read the words that raise a conversation", reason);
  }
}

/** Reads whose lines never raise the reader into the store. */
export async function loadHushedNicks(): Promise<void> {
  try {
    useAppStore.getState().setHushedNicks(await ipc.hushedNicks());
  } catch (reason) {
    // Hushing nobody is louder than the reader asked for rather than quieter,
    // which is the direction the words fail in too.
    console.warn("ircx could not read whose lines never raise a conversation", reason);
  }
}
