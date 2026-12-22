import { useAppStore, type AppActions } from "@/store";
import { selectFirstConversation } from "@/store/selectors";
import type { AppState } from "@/store/types";

/** Gives an empty window the first conversation there is. */
export function openFirstConversation(): () => void {
  let stop = () => {};

  const openIfEmpty = (state: AppState & AppActions) => {
    if (state.layout) {
      stop();
      return;
    }
    const first = selectFirstConversation(state);
    // Nothing to open yet.
    if (!first) return;
    state.showTarget(first);
  };

  // Subscribed before the first look, so opening a pane below arrives back here
  // as a state with a layout in it and takes the subscription away again.
  stop = useAppStore.subscribe(openIfEmpty);
  openIfEmpty(useAppStore.getState());

  return stop;
}
