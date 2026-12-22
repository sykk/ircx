import type { IconName } from "@/components/common/Icon";
import type { BuildFeatures } from "@/types";

export type SectionId =
  | "appearance"
  | "notifications"
  | "transfers"
  | "calls"
  | "privacy"
  | "plugins"
  | "diagnostics"
  | "networks";

interface Section {
  id: SectionId;
  name: string;
  icon: IconName;
}

/** The sections, in the order the sidebar lists them. */
export const SECTIONS: readonly Section[] = [
  { id: "appearance", name: "Appearance", icon: "droplet" },
  { id: "notifications", name: "Notifications", icon: "bell" },
  { id: "transfers", name: "Transfers", icon: "tray" },
  { id: "calls", name: "Calls", icon: "phone" },
  { id: "privacy", name: "Privacy", icon: "shield" },
  { id: "plugins", name: "Plugins", icon: "plug" },
  { id: "diagnostics", name: "Diagnostics", icon: "settings" },
  { id: "networks", name: "Networks", icon: "globe" },
];

/** Whether this build has a section at all. */
export function hasSection(id: SectionId, features: BuildFeatures): boolean {
  if (id === "transfers") return features.dcc;
  if (id === "calls") return features.calls;
  return true;
}
