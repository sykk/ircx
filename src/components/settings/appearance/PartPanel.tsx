import type { ReactNode } from "react";
import { Group, Note } from "@/components/onboarding/fields";
import { nickColorIndex } from "@/lib/nickColor";
import { TOKEN_CATALOGUE, type Theme } from "@/lib/theme";
import { useAppStore } from "@/store";
import {
  AlignField,
  BracketsField,
  ClockEmphasisField,
  ClockFormatField,
  CompactRunsField,
  CompactSidebarField,
  DensityControl,
  IrcFormattingField,
  MeasureField,
  NickAtRailField,
  NickEveryLineField,
  ProseField,
  SpeakerColour,
  SpineField,
  TextSize,
  Timestamps,
} from "./lookFields";
import { partTokens, type PartId } from "./parts";
import { PREVIEW_MEMBERS } from "./previewChannel";
import { TokenField, useTokenEdits } from "./TokenField";

/** The three measurements a density states. One other than Comfortable wins
 * over an edit to any of them. */
const SPACING = new Set(["--timeline-row-pad-y", "--timeline-block-gap", "--timeline-body-leading"]);

/** Groups whose colours belong to one part. Any other is a colour the rest of
 * the window is drawn in as well. */
const OWN_GROUPS = new Set(["Nick palette", "Unread & mention", "Classic lines"]);

/** Who in the sample is drawn in a palette entry. The number says nothing about
 * which name on the left it is the colour of. */
function usedBy(token: string): string | undefined {
  const nicks = PREVIEW_MEMBERS.filter((nick) => token === `--nick-${nickColorIndex(nick)}`);
  return nicks.length === 0 ? undefined : `In the sample: ${nicks.join(", ")}`;
}

/** One part of the look: the settings that change it, then the colours and
 * measurements it is drawn in. */
export function PartPanel({ theme, part }: { theme: Theme; part: PartId }) {
  const editing = useTokenEdits(theme);
  const density = useAppStore((s) => s.density);
  const modern = theme.manifest.kind !== "classic";

  const defined = partTokens(part, modern).filter((token) => token in theme.tokens);
  const fixed = density !== "comfortable" && defined.some((token) => SPACING.has(token));
  const tokens = defined.filter((token) => !(fixed && SPACING.has(token)));
  const colours = tokens.filter((token) => TOKEN_CATALOGUE[token]?.kind === "color");
  const measures = tokens.filter((token) => TOKEN_CATALOGUE[token]?.kind !== "color");
  const shared =
    part !== "window" &&
    colours.some((token) => !OWN_GROUPS.has(TOKEN_CATALOGUE[token]?.group ?? ""));

  return (
    <>
      {settingsFor(part, theme, modern)}

      {colours.length > 0 && (
        <Group title={colours.length === 1 ? "Colour" : "Colours"}>
          {shared && (
            <Note>The rest of the window uses {colours.length === 1 ? "this" : "some of these"} too.</Note>
          )}
          {part === "window" && !modern && (
            <Note>The bars are above the conversation and along the bottom of the window.</Note>
          )}
          {colours.map((token) => (
            <TokenField key={token} token={token} editing={editing} usedBy={usedBy(token)} />
          ))}
        </Group>
      )}

      {(measures.length > 0 || fixed) && (
        <Group title="Size and spacing">
          {fixed && <Note>Choose Comfortable to set the spacing between lines yourself.</Note>}
          {measures.map((token) => (
            <TokenField key={token} token={token} editing={editing} />
          ))}
        </Group>
      )}
    </>
  );
}

function settingsFor(part: PartId, theme: Theme, modern: boolean): ReactNode {
  switch (part) {
    case "nick":
      return (
        <>
          <SpeakerColour modern={modern} />
          {modern && (
            <>
              <NickEveryLineField />
              <NickAtRailField />
              <BracketsField />
            </>
          )}
        </>
      );
    case "time":
      return (
        <>
          <Timestamps theme={theme} modern={modern} />
          <ClockFormatField />
          {modern && <ClockEmphasisField />}
        </>
      );
    case "spine":
      return (
        <>
          <SpineField />
          <SpeakerColour modern={modern} />
        </>
      );
    case "message":
      return (
        <>
          <TextSize />
          <ProseField />
          {modern && <CompactRunsField />}
          <IrcFormattingField />
        </>
      );
    case "conversation":
      return (
        <>
          <DensityControl />
          {modern && (
            <>
              <AlignField />
              <MeasureField />
            </>
          )}
        </>
      );
    case "window":
      return <CompactSidebarField />;
    case "mention":
    case "system":
      return null;
  }
}
