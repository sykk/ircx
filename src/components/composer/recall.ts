import { useState } from "react";
import { useAppStore } from "@/store";
import { useInputHistory } from "@/store/selectors";

/**
 * Where the box sits in the lines already sent here, while it is showing one of
 * them rather than what was typed.
 */
interface Browsing {
  /** Index into the history, 0 being the line sent most recently. */
  index: number;
  /** What the box held when recall started. */
  pending: string;
}

interface Recall {
  /** The line before this one, or null at the oldest. */
  older: (current: string) => string | null;
  /** The line after this one, or what was being typed once past the newest. */
  newer: () => string | null;
  /** What the box held before recall started, or null when it holds what was typed. */
  pending: string | null;
  /** Files a sent line under this conversation and leaves recall. */
  remember: (text: string) => void;
  /** Leaves recall, keeping whatever is in the box. */
  reset: () => void;
}

/** Stepping back through what was already sent in one conversation. */
export function useRecall(network: string, target: string): Recall {
  const history = useInputHistory(network, target);
  const [browsing, setBrowsing] = useState<Browsing | null>(null);

  return {
    pending: browsing?.pending ?? null,

    older: (current) => {
      const index = browsing ? browsing.index + 1 : 0;
      if (index >= history.length) return null;
      setBrowsing({ index, pending: browsing?.pending ?? current });
      return history[index]!;
    },

    newer: () => {
      if (!browsing) return null;
      if (browsing.index === 0) {
        setBrowsing(null);
        return browsing.pending;
      }
      const index = browsing.index - 1;
      setBrowsing({ ...browsing, index });
      return history[index]!;
    },

    remember: (text) => {
      useAppStore.getState().rememberInput(network, target, text);
      setBrowsing(null);
    },

    reset: () => setBrowsing(null),
  };
}
