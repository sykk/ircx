import { parseStylesheet } from "./parse";

import readingStylesheet from "@/styles/themes/ircx-reading/theme.css?raw";

/** Every custom property the UI reads, taken from the theme that defines them
 * all. Deriving the list rather than writing it down is what keeps a token
 * added to Reading room from being optional everywhere else. */
export const REQUIRED_TOKENS: readonly string[] = Object.keys(
  parseStylesheet(readingStylesheet).tokens,
).sort();

export type TokenKind = "color" | "length" | "number" | "shadow" | "css-color" | "keyword";

export interface TokenSpec {
  /** What the token colours or measures, in the words of somebody looking at
   * the window rather than at the stylesheet. */
  name: string;
  group: string;
  kind: TokenKind;
  /** The whole set a `keyword` token may hold, because there is no editor for
   * a word that only three values are legal for. */
  options?: readonly string[];
}

/** The order the editor lays its sections out in: the palette first, because
 * that is what someone opening it came to change, and the measurements last. */
export const TOKEN_GROUPS: readonly string[] = [
  "Surfaces",
  "Borders",
  "Text",
  "Accent",
  "Status",
  "Connection state",
  "Badges",
  "Unread & mention",
  "Nick palette",
  "Radii",
  "Timeline density",
  "Timeline layout",
  "Classic lines",
  "Focus ring",
  "Scrollbar",
  "Depth",
];

/* This one is written out by hand while REQUIRED_TOKENS above is derived, and
 * the difference is what each list is for. A stylesheet states a token's value
 * and nothing else: it cannot say that --divider-unread and --mention-bg are
 * one section while --danger belongs with the other status colours, or that
 * --disabled-opacity takes a fraction rather than a length, because both are
 * editorial judgements about how the thing should be presented rather than
 * facts about the file. REQUIRED_TOKENS stays the contract a theme is held to;
 * this is only how the editor arranges the same tokens for a person. A token
 * added to the dark theme and forgotten here is therefore missing from the
 * editor, not from the theme, and no theme stops loading over it. */
export const TOKEN_CATALOGUE: Readonly<Record<string, TokenSpec>> = {
  "--surface-base": { name: "Conversation background", group: "Surfaces", kind: "color" },
  "--surface-sidebar": { name: "Sidebar background", group: "Surfaces", kind: "color" },
  "--surface-raised": { name: "Panel background", group: "Surfaces", kind: "color" },
  "--surface-overlay": { name: "Dialog background", group: "Surfaces", kind: "color" },
  "--surface-hover": { name: "Background under the pointer", group: "Surfaces", kind: "color" },
  "--surface-active": { name: "Selected background", group: "Surfaces", kind: "color" },

  "--border-subtle": { name: "Faint line", group: "Borders", kind: "color" },
  "--border-default": { name: "Line", group: "Borders", kind: "color" },
  "--border-strong": { name: "Strong line", group: "Borders", kind: "color" },

  "--text-primary": { name: "Text", group: "Text", kind: "color" },
  "--text-secondary": { name: "Secondary text", group: "Text", kind: "color" },
  "--text-muted": { name: "Quiet text", group: "Text", kind: "color" },
  "--text-faint": { name: "Faintest text", group: "Text", kind: "color" },
  "--text-inverse": { name: "Text on the accent", group: "Text", kind: "color" },
  /* Sits with the text because that is what it is solved against: the fraction
   * is the one that keeps --text-primary readable faded over its surface, so
   * retuning the text colour is what makes this value wrong. */
  "--pending-opacity": { name: "Fade of a message still sending", group: "Text", kind: "number" },
  "--font-smoothing": {
    name: "Font smoothing",
    group: "Text",
    kind: "keyword",
    options: ["antialiased", "auto", "subpixel-antialiased"],
  },

  "--accent": { name: "Accent", group: "Accent", kind: "color" },
  "--accent-hover": { name: "Accent under the pointer", group: "Accent", kind: "color" },
  "--accent-muted": { name: "Accent tint", group: "Accent", kind: "color" },
  /* Sits with the accent because that is what it is solved against: the
   * fraction is the one that keeps --accent faded over its surface visible,
   * so retuning the accent is what makes this value wrong. */
  "--disabled-opacity": { name: "Fade of a disabled control", group: "Accent", kind: "number" },

  "--success": { name: "Success", group: "Status", kind: "color" },
  "--warning": { name: "Warning", group: "Status", kind: "color" },
  "--danger": { name: "Danger", group: "Status", kind: "color" },

  "--state-connected": { name: "Connected", group: "Connection state", kind: "color" },
  "--state-connecting": { name: "Connecting", group: "Connection state", kind: "color" },
  "--state-disconnected": { name: "Disconnected", group: "Connection state", kind: "color" },
  "--state-error": { name: "Connection error", group: "Connection state", kind: "color" },

  "--badge-bg": { name: "Unread badge", group: "Badges", kind: "color" },
  "--badge-text": { name: "Unread badge text", group: "Badges", kind: "color" },
  "--badge-highlight-bg": { name: "Mention badge", group: "Badges", kind: "color" },
  "--badge-highlight-text": { name: "Mention badge text", group: "Badges", kind: "color" },

  "--divider-unread": { name: "Unread line", group: "Unread & mention", kind: "color" },
  "--mention-bg": { name: "Mention background", group: "Unread & mention", kind: "color" },

  "--nick-1": { name: "Nickname colour 1", group: "Nick palette", kind: "color" },
  "--nick-2": { name: "Nickname colour 2", group: "Nick palette", kind: "color" },
  "--nick-3": { name: "Nickname colour 3", group: "Nick palette", kind: "color" },
  "--nick-4": { name: "Nickname colour 4", group: "Nick palette", kind: "color" },
  "--nick-5": { name: "Nickname colour 5", group: "Nick palette", kind: "color" },
  "--nick-6": { name: "Nickname colour 6", group: "Nick palette", kind: "color" },
  "--nick-7": { name: "Nickname colour 7", group: "Nick palette", kind: "color" },
  "--nick-8": { name: "Nickname colour 8", group: "Nick palette", kind: "color" },
  "--nick-9": { name: "Nickname colour 9", group: "Nick palette", kind: "color" },
  "--nick-10": { name: "Nickname colour 10", group: "Nick palette", kind: "color" },

  "--radius-sm": { name: "Small corners", group: "Radii", kind: "length" },
  "--radius-md": { name: "Medium corners", group: "Radii", kind: "length" },
  "--radius-lg": { name: "Large corners", group: "Radii", kind: "length" },

  /* Exactly the three a density states, kept in their own section because an
   * edit to one of them is the edit compact and read supersede. */
  "--timeline-row-pad-y": { name: "Space around a line", group: "Timeline density", kind: "length" },
  "--timeline-block-gap": { name: "Space between runs", group: "Timeline density", kind: "length" },
  "--timeline-body-leading": { name: "Line height", group: "Timeline density", kind: "number" },

  "--timeline-rail-pad": { name: "Space left of the conversation", group: "Timeline layout", kind: "length" },
  "--timeline-spine-width": { name: "Spine width", group: "Timeline layout", kind: "length" },
  "--timeline-spine-gap": { name: "Space after the spine", group: "Timeline layout", kind: "length" },
  "--timeline-rule-gap": { name: "Space around a date line", group: "Timeline layout", kind: "length" },
  "--timeline-measure": { name: "Line width", group: "Timeline layout", kind: "length" },
  "--timeline-actions-col": { name: "Room for hover buttons", group: "Timeline layout", kind: "length" },
  "--timeline-actions-gap": { name: "Space before hover buttons", group: "Timeline layout", kind: "length" },
  "--timeline-quote-width": { name: "Reply line width", group: "Timeline layout", kind: "length" },
  "--timeline-group-gap": { name: "Break in a conversation's spine", group: "Timeline layout", kind: "length" },
  "--timeline-digest-gap": { name: "Space around joins and parts", group: "Timeline layout", kind: "length" },
  "--timeline-rule-style": {
    name: "Date line style",
    group: "Timeline layout",
    kind: "keyword",
    options: ["solid", "dotted", "dashed"],
  },

  /* Only a classic theme defines these, and the editor lists them only for a
   * theme that does. */
  "--classic-prefix": { name: "Event marker", group: "Classic lines", kind: "color" },
  "--classic-event": { name: "Mark on a /me line", group: "Classic lines", kind: "color" },
  "--classic-dim": { name: "Time and small print", group: "Classic lines", kind: "color" },
  "--classic-bracket": { name: "Brackets and separator", group: "Classic lines", kind: "color" },
  "--classic-host": { name: "User and host", group: "Classic lines", kind: "color" },
  "--classic-channel": { name: "Channel name", group: "Classic lines", kind: "color" },
  "--member-op": { name: "Operator mark", group: "Classic lines", kind: "color" },
  "--member-voice": { name: "Voice mark", group: "Classic lines", kind: "color" },
  "--classic-bar": { name: "Topic and status bars", group: "Classic lines", kind: "color" },
  "--classic-bar-text": { name: "Text on the bars", group: "Classic lines", kind: "color" },

  "--focus-ring-width": { name: "Focus ring width", group: "Focus ring", kind: "length" },
  "--focus-ring-offset": { name: "Focus ring distance", group: "Focus ring", kind: "length" },

  "--scrollbar-size": { name: "Scrollbar width", group: "Scrollbar", kind: "length" },
  "--scrollbar-thumb-inset": { name: "Scrollbar inset", group: "Scrollbar", kind: "length" },

  "--scrim": { name: "Shade behind an overlay", group: "Depth", kind: "css-color" },
  "--shadow-overlay": { name: "Dialog shadow", group: "Depth", kind: "shadow" },
};
