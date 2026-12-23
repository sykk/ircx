import { useState, type FormEvent, type ReactNode } from "react";
import clsx from "clsx";
import { ipc, openExternal } from "@/lib/ipc";
import { Icon } from "@/components/common/Icon";
import { leavingLabel } from "@/components/common/LeavesTheClient";
import { useAppStore } from "@/store";
import { sameTarget, targetKey } from "@/store/keys";
import { groupOf } from "@/components/drawer/members";
import { useChannelForView, useNetwork } from "@/store/selectors";
import type { ViewId } from "@/store/types";
import { useAnnounce } from "@/hooks/useAnnounce";
import { ClosePaneButton } from "./ClosePaneButton";
import { HeaderButton } from "./HeaderButton";
import { VoiceSetup } from "./VoiceSetup";
import { CatchUpIcon, ChevronIcon } from "./icons";

export function ChannelHeader({
  view,
  catchUp = false,
  onCatchUp,
}: {
  view: ViewId | null;
  catchUp?: boolean;
  onCatchUp?: () => void;
}) {
  const channel = useChannelForView(view);
  const network = useNetwork(channel?.network);
  // The channel name carries the focus indicator, so an unfocused pane reads a
  // step quieter.
  const focused = useAppStore((s) => s.viewOrder.length < 2 || s.activeViewId === view);
  const rosterShown = useAppStore((s) => (view ? s.rosterHidden[view] !== true : false));
  const toggleRoster = useAppStore((s) => s.toggleRoster);
  const openSearch = useAppStore((s) => s.openSearch);
  const clearBuffer = useAppStore((s) => s.clearBuffer);
  const openSetup = useAppStore((s) => s.openSetup);

  // Only an op can give a channel a voice room, and only where the server
  // keeps channel metadata.
  const canSetVoice = useAppStore((s) => {
    const nick = network?.currentNick;
    if (channel === undefined || !s.features.calls || !nick) return false;
    if (!network.capsEnabled.includes("draft/metadata-2")) return false;
    const self = s.members[targetKey(channel.network, channel.name)]?.find((m) =>
      sameTarget(m.nick, nick),
    );
    return self !== undefined && groupOf(self) === "operators";
  });
  const hasVoice = useAppStore((s) =>
    channel === undefined ? false : s.voiceRooms[targetKey(channel.network, channel.name)] !== undefined,
  );

  const [menuOpen, setMenuOpen] = useState(false);
  const [topicExpanded, setTopicExpanded] = useState(false);
  const [inviting, setInviting] = useState(false);
  const [settingVoice, setSettingVoice] = useState(false);
  const [invitee, setInvitee] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [topicError, setTopicError] = useState<string | null>(null);
  useAnnounce(error);
  useAnnounce(topicError);

  if (channel === undefined) return null;

  function closeMenu() {
    setMenuOpen(false);
    setInviting(false);
    setSettingVoice(false);
    setError(null);
  }

  const invite = async (event: FormEvent) => {
    event.preventDefault();
    const nick = invitee.trim();
    if (!nick) return;
    setError(null);
    try {
      const outcome = await ipc.submitInput(
        channel.network,
        channel.name,
        `/invite ${nick} ${channel.name}`,
      );
      if (outcome.kind === "rejected") {
        setError(outcome.value);
        return;
      }
      setInvitee("");
      closeMenu();
    } catch (reason) {
      setError(typeof reason === "string" ? reason : "The invite could not be sent.");
    }
  };

  const topic = channel.topic?.text ? channel.topic : null;
  const nickHere =
    network && network.currentNick !== network.configuredNick ? network.currentNick : null;

  return (
    <header className="contents">
      <div
        data-ui="channel-header-row"
        className={clsx(
          "col-start-1 row-start-1 flex h-12 min-w-0 items-center gap-3 bg-[var(--surface-base)] pr-3 pl-6",
          // With a topic under it, the line goes under that instead.
          topic === null && "border-b border-[var(--border-subtle)]",
        )}
      >
        <h1
          className={clsx(
            "max-w-[50%] shrink-0 truncate text-[15px] font-semibold",
            focused ? "text-[var(--text-primary)]" : "text-[var(--text-muted)]",
          )}
        >
          {channel.name}
        </h1>

        <span className="min-w-0 truncate text-[12px] text-[var(--text-muted)]">
          {[
            network?.name,
            channel.memberCount > 0 &&
              `${channel.memberCount} ${channel.memberCount === 1 ? "person" : "people"}`,
            // Only when it is not the nick the reader asked for, which is
            // when they need telling.
            nickHere !== null && `as ${nickHere}`,
          ]
            .filter(Boolean)
            .join(" · ")}
        </span>

        <div data-ui="header-actions" className="ml-auto flex shrink-0 items-center gap-3">
          {/* On its own only while it is on, as the way back out of it. */}
          {onCatchUp && catchUp && (
            <HeaderButton
              label="Catch up"
              title="Return to all messages"
              pressed
              onClick={onCatchUp}
            >
              <CatchUpIcon size={15} />
            </HeaderButton>
          )}

          <HeaderButton label={`Search ${channel.name}`} onClick={() => openSearch()}>
            <Icon name="search" size={15} />
          </HeaderButton>

          <div
            className="relative"
            onKeyDown={(event) => {
              if (event.key !== "Escape") return;
              event.stopPropagation();
              closeMenu();
            }}
          >
            <HeaderButton
              label="More actions"
              expanded={menuOpen}
              onClick={() => (menuOpen ? closeMenu() : setMenuOpen(true))}
            >
              <Icon name="more" size={15} />
            </HeaderButton>

            {menuOpen && (
              <div
                role="menu"
                aria-label={`${channel.name} actions`}
                className="absolute top-full right-0 z-20 mt-1 w-64 rounded-[var(--radius-md)] border border-[var(--border-default)] bg-[var(--surface-overlay)] p-1 shadow-[var(--shadow-overlay)]"
              >
                {settingVoice ? (
                  <VoiceSetup network={channel.network} channel={channel.name} onDone={closeMenu} />
                ) : inviting ? (
                  <form onSubmit={invite} className="p-1">
                    <div className="flex gap-1">
                      <input
                        autoFocus
                        value={invitee}
                        onChange={(event) => setInvitee(event.target.value)}
                        aria-label={`Nick to invite to ${channel.name}`}
                        placeholder="nick"
                        className="min-w-0 flex-1 rounded-[var(--radius-sm)] border border-[var(--border-default)] bg-[var(--surface-raised)] px-2 py-1 text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                      />
                      <button
                        type="submit"
                        className="rounded-[var(--radius-sm)] bg-[var(--accent)] px-2 py-1 text-[var(--text-inverse)] hover:bg-[var(--accent-hover)]"
                      >
                        Send
                      </button>
                    </div>
                    {error !== null && (
                      <p role="alert" className="pt-1 text-[var(--danger)]">
                        {error}
                      </p>
                    )}
                  </form>
                ) : (
                  <>
                    {onCatchUp && (
                      <MenuItem
                        onClick={() => {
                          closeMenu();
                          onCatchUp();
                        }}
                      >
                        {catchUp ? "Show all messages" : "Catch up on what matters"}
                      </MenuItem>
                    )}
                    <MenuItem
                      onClick={() => {
                        closeMenu();
                        if (view) toggleRoster(view);
                      }}
                    >
                      {rosterShown ? "Hide member list" : "Show member list"}
                    </MenuItem>
                    <MenuItem onClick={() => setInviting(true)}>Invite</MenuItem>
                    {canSetVoice && (
                      <MenuItem
                        onClick={() => {
                          setError(null);
                          if (!hasVoice) {
                            setSettingVoice(true);
                            return;
                          }
                          ipc
                            .setChannelVoice(channel.network, channel.name, false)
                            .then(closeMenu, (reason: unknown) => {
                              setError(
                                typeof reason === "string"
                                  ? reason
                                  : "The voice room could not be changed.",
                              );
                            });
                        }}
                      >
                        {hasVoice ? "Remove the voice room" : "Give this channel a voice room"}
                      </MenuItem>
                    )}
                    <MenuItem
                      onClick={() => {
                        closeMenu();
                        openSetup(channel.network);
                      }}
                    >
                      {network ? `${network.name} settings` : "Network settings"}
                    </MenuItem>
                    <MenuItem
                      danger
                      onClick={() => {
                        closeMenu();
                        clearBuffer(targetKey(channel.network, channel.name));
                      }}
                    >
                      Clear buffer
                    </MenuItem>
                    {error !== null && (
                      <p role="alert" className="px-2 pt-1 text-[var(--danger)]">
                        {error}
                      </p>
                    )}
                  </>
                )}
              </div>
            )}
          </div>

          <ClosePaneButton view={view} />
        </div>
      </div>

      {topic !== null && (
        <div
          data-ui="topic-banner"
          className="col-start-1 row-start-2 flex min-h-7 min-w-0 items-center gap-1 border-b border-[var(--border-subtle)] bg-[var(--surface-raised)] py-1 pr-3 pl-6"
        >
          <p
            title={topic.text}
            className={clsx(
              "selectable min-w-0 text-[var(--text-secondary)]",
              topicExpanded ? "whitespace-pre-wrap break-words" : "truncate",
            )}
          >
            {topicExpanded ? (
              topic.text
            ) : (
              <CollapsedTopic
                text={topic.text}
                onOpen={(url) => {
                  setTopicError(null);
                  void openExternal(url).catch((reason: unknown) => {
                    setTopicError(`Could not open ${url} — ${String(reason)}`);
                  });
                }}
              />
            )}
          </p>
          {(topic.setBy !== null || topic.setAt !== null) && topicExpanded && (
            <p className="max-w-[45%] shrink-0 truncate text-[11px] text-[var(--text-muted)]">
              {topicMetadata(topic.setBy, topic.setAt)}
            </p>
          )}
          <button
            type="button"
            aria-label={topicExpanded ? "Collapse topic" : "Expand topic"}
            aria-expanded={topicExpanded}
            onClick={() => setTopicExpanded((expanded) => !expanded)}
            className="shrink-0 rounded-[var(--radius-sm)] p-1 text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
          >
            <span className={clsx("block", !topicExpanded && "rotate-[-90deg]")}>
              <ChevronIcon size={14} />
            </span>
          </button>
          {topicError !== null && (
            <span role="alert" className="min-w-0 truncate text-[11px] text-[var(--danger)]">
              {topicError}
            </span>
          )}
        </div>
      )}
    </header>
  );
}

interface TopicSegment {
  label: string | null;
  url: string | null;
  text: string;
}

export function parseTopicSegments(text: string): TopicSegment[] {
  return text.split(/\s+(?:--|—|\|)\s+/).map((segment) => {
    const linked = segment.match(/^(.*?):\s*(https?:\/\/\S+)(.*)$/);
    if (linked === null) return { label: null, url: null, text: segment };
    return {
      label: linked[1]!.trim(),
      url: linked[2]!,
      text: linked[3]!.trim(),
    };
  });
}

function CollapsedTopic({ text, onOpen }: { text: string; onOpen: (url: string) => void }) {
  const segments = parseTopicSegments(text);
  return segments.map((segment, index) => (
    <span key={`${segment.url ?? segment.text}:${index}`}>
      {index > 0 && <span className="px-1.5 text-[var(--text-faint)]">·</span>}
      {segment.url === null ? (
        segment.text
      ) : (
        <>
          <button
            type="button"
            aria-label={leavingLabel(segment.url)}
            title={segment.url}
            onClick={() => {
              if (segment.url !== null) onOpen(segment.url);
            }}
            className="text-[var(--accent)] underline decoration-[var(--border-strong)] underline-offset-2 hover:text-[var(--accent-hover)]"
          >
            {segment.label}
          </button>
          {segment.text !== "" && ` ${segment.text}`}
        </>
      )}
    </span>
  ));
}

function topicMetadata(setBy: string | null, setAt: string | null): string {
  const setter = setBy === null ? null : `Set by ${setBy}`;
  const timestamp = setAt === null ? null : formatTopicTimestamp(setAt);
  return [setter, timestamp].filter((part) => part !== null).join(" on ");
}

export function formatTopicTimestamp(timestamp: string): string {
  const date = new Date(timestamp);
  if (Number.isNaN(date.getTime())) return timestamp;
  const day = date.toISOString().slice(0, 10);
  const time = date.toISOString().slice(11, 16);
  return `${day} at ${time} UTC`;
}

function MenuItem({
  onClick,
  children,
  danger = false,
}: {
  onClick: () => void;
  children: ReactNode;
  danger?: boolean;
}) {
  return (
    <button
      type="button"
      role="menuitem"
      onClick={onClick}
      className={clsx(
        "w-full rounded-[var(--radius-sm)] px-2 py-1 text-left hover:bg-[var(--surface-hover)]",
        danger
          ? "text-[var(--danger)] hover:text-[var(--danger)]"
          : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]",
      )}
    >
      {children}
    </button>
  );
}
