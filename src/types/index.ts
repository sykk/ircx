// Re-exports the ts-rs output so application code imports from one place and
// never reaches into ./generated directly.

/** Where core files what the server says to you rather than to a channel: the
 * connection line, notices, the MOTD, your own umode, unhandled numerics. */
export const SERVER_TARGET = "*";

export type { AppSnapshot } from "./generated/AppSnapshot";
export type { ArchiveScope } from "./generated/ArchiveScope";
export type { ArchiveSummary } from "./generated/ArchiveSummary";
export type { Attachment } from "./generated/Attachment";
export type { AudioDevices } from "./generated/AudioDevices";
export type { MediaDevice } from "./generated/MediaDevice";
export type { AttachmentPreview } from "./generated/AttachmentPreview";
export type { Call } from "./generated/Call";
export type { CallDirection } from "./generated/CallDirection";
export type { CallEndReason } from "./generated/CallEndReason";
export type { CallMedia } from "./generated/CallMedia";
export type { CallSettings } from "./generated/CallSettings";
export type { CallState } from "./generated/CallState";
export type { Channel } from "./generated/Channel";
export type { ChannelListing } from "./generated/ChannelListing";
export type { ChatMessage } from "./generated/ChatMessage";
export type { CommandOutcome } from "./generated/CommandOutcome";
export type { ComposerAction } from "./generated/ComposerAction";
export type { ConnectionStatus } from "./generated/ConnectionStatus";
export type { Delivery } from "./generated/Delivery";
export type { DraftTarget } from "./generated/DraftTarget";
export type { EncryptionState } from "./generated/EncryptionState";
export type { HistoryRequest } from "./generated/HistoryRequest";
export type { IgnoredPerson } from "./generated/IgnoredPerson";
export type { InstalledPlugin } from "./generated/InstalledPlugin";
export type { PluginRequestProgress } from "./generated/PluginRequestProgress";
export type { IrcxEvent } from "./generated/IrcxEvent";
export type { Member } from "./generated/Member";
export type { MessageKind } from "./generated/MessageKind";
export type { MessageSource } from "./generated/MessageSource";
export type { MutedConversation } from "./generated/MutedConversation";
export type { Network } from "./generated/Network";
export type { NetworkConfig } from "./generated/NetworkConfig";
export type { PageBackOutcome } from "./generated/PageBackOutcome";
export type { PluginCommand } from "./generated/PluginCommand";
export type { PluginGrants } from "./generated/PluginGrants";
export type { BuildFeatures } from "./generated/BuildFeatures";
export type { WatchedPerson } from "./generated/WatchedPerson";
export type { PluginPermission } from "./generated/PluginPermission";
export type { PluginPermissionInfo } from "./generated/PluginPermissionInfo";
export type { PluginSetting } from "./generated/PluginSetting";
export type { PluginActionIcon } from "./generated/PluginActionIcon";
export type { PluginSettingKind } from "./generated/PluginSettingKind";
export type { PluginSettingOption } from "./generated/PluginSettingOption";
export type { Query } from "./generated/Query";
export type { Annotation } from "./generated/Annotation";
export type { Reaction } from "./generated/Reaction";
export type { SaslConfig } from "./generated/SaslConfig";
export type { SaslMechanism } from "./generated/SaslMechanism";
export type { SaslStatus } from "./generated/SaslStatus";
export type { SearchHit } from "./generated/SearchHit";
export type { SearchRequest } from "./generated/SearchRequest";
export type { Sender } from "./generated/Sender";
export type { Severity } from "./generated/Severity";
export type { ThemeSource } from "./generated/ThemeSource";
export type { Transfer } from "./generated/Transfer";
export type { TurnServer } from "./generated/TurnServer";
export type { TransferDirection } from "./generated/TransferDirection";
export type { TransferSettings } from "./generated/TransferSettings";
export type { TransferState } from "./generated/TransferState";
export type { TraySettings } from "./generated/TraySettings";
export type { Topic } from "./generated/Topic";
