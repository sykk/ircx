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
export type { RingRules } from "./generated/RingRules";
export type { CallState } from "./generated/CallState";
export type { CallTrust } from "./generated/CallTrust";
export type { Channel } from "./generated/Channel";
export type { ChannelListing } from "./generated/ChannelListing";
export type { ChatMessage } from "./generated/ChatMessage";
export type { CommandOutcome } from "./generated/CommandOutcome";
export type { ConnectionStatus } from "./generated/ConnectionStatus";
export type { Delivery } from "./generated/Delivery";
export type { DraftTarget } from "./generated/DraftTarget";
export type { EncryptionState } from "./generated/EncryptionState";
export type { HistoryRequest } from "./generated/HistoryRequest";
export type { IgnoredPerson } from "./generated/IgnoredPerson";
export type { IrcxEvent } from "./generated/IrcxEvent";
export type { Member } from "./generated/Member";
export type { MessageKind } from "./generated/MessageKind";
export type { MessageSource } from "./generated/MessageSource";
export type { MutedConversation } from "./generated/MutedConversation";
export type { Network } from "./generated/Network";
export type { NetworkConfig } from "./generated/NetworkConfig";
export type { PageBackOutcome } from "./generated/PageBackOutcome";
export type { BuildFeatures } from "./generated/BuildFeatures";
export type { WatchedPerson } from "./generated/WatchedPerson";
export type { VerifiedPerson } from "./generated/VerifiedPerson";
export type { Query } from "./generated/Query";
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
export type { RoomLink } from "./generated/RoomLink";
export type { RoomPerson } from "./generated/RoomPerson";
export type { RoomServer } from "./generated/RoomServer";
export type { ServerRoom } from "./generated/ServerRoom";
export type { ServerStage } from "./generated/ServerStage";
export type { VoiceRoom } from "./generated/VoiceRoom";
export type { TurnServer } from "./generated/TurnServer";
export type { TransferDirection } from "./generated/TransferDirection";
export type { TransferSettings } from "./generated/TransferSettings";
export type { TransferState } from "./generated/TransferState";
export type { TraySettings } from "./generated/TraySettings";
export type { Topic } from "./generated/Topic";
