import { ipc } from "@/lib/ipc";
import type { ChatMessage } from "@/types";

/** The services that take an account's password, as `session.rs` lists them. */
const ACCOUNT_SERVICE = /^(?:(?:nickserv|serv|userserv|authserv)(?:@.*)?|[qx]@.*)$/i;

/** What a service is told a password with, once Serv's word for NickServ is
 * past. A space after it is where the password starts. */
const CREDENTIAL_VERB =
  /^(?:identify|id|register|saregister|setpass|passwd|password|resetpass|ghost|release|regain|login|auth)\s/i;
const SERV_ACCOUNT_GROUP = /^(?:nick|nickserv|ns|account|n)\s+/i;

function tellsAServiceASecret(target: string, text: string): boolean {
  if (!ACCOUNT_SERVICE.test(target)) return false;
  const said = text.trimStart();
  const isServ = /^serv(?:@|$)/i.test(target);
  return CREDENTIAL_VERB.test(isServ ? said.replace(SERV_ACCOUNT_GROUP, "") : said);
}

/** Whether what was typed in this conversation carries a secret in it, so that
 * it is neither recalled nor kept as a draft. */
export function carriesACredential(input: string, target: string): boolean {
  const typed = input.trimStart();
  if (!typed.startsWith("/")) return tellsAServiceASecret(target, typed);
  if (/^\/oper(\s|$)/i.test(typed)) return true;

  const told = /^\/(?:msg|notice|query)\s+(\S+)\s+([^]*)$/i.exec(typed);
  if (told) return tellsAServiceASecret(told[1]!, told[2]!);

  const line = /^\/(?:raw|quote)\s+([^]*)$/i.exec(typed)?.[1];
  if (line === undefined) return false;
  if (/^(?:pass|oper|authenticate|register)\s/i.test(line)) return true;
  const message = /^(?:privmsg|notice)\s+(\S+)\s+:?([^]*)$/i.exec(line);
  if (message) return tellsAServiceASecret(message[1]!, message[2]!);
  const service = /^(nickserv|ns|serv)\s+:?([^]*)$/i.exec(line);
  if (!service) return false;
  return tellsAServiceASecret(/^serv$/i.test(service[1]!) ? "Serv" : "NickServ", service[2]!);
}

/** Whether the core took a password out of this message, which leaves nothing
 * to send again. */
export function hadACredential(message: ChatMessage): boolean {
  return message.sender.isSelf && message.text.endsWith(" <credentials>");
}

export interface SlashCommand {
  name: string;
  /** Where the command runs. */
  runs?: "session" | "connection";
  /** `<>` is required and `[]` is optional. */
  args: string;
  summary: string;
}

export const COMMANDS: SlashCommand[] = [
  { name: "join", args: "<channel> [key]", summary: "Join a channel" },
  { name: "part", args: "[channel] [reason]", summary: "Leave a channel" },
  { name: "query", args: "<nick>", summary: "Open a private conversation" },
  { name: "msg", args: "<target> <message>", summary: "Send without opening a tab" },
  { name: "me", args: "<action>", summary: "Send an action" },
  { name: "notice", args: "<target> <message>", summary: "Send a notice" },
  { name: "ctcp", args: "<nick> <command> [args]", summary: "Send a CTCP query" },
  { name: "react", args: "<msgid> <value>", summary: "React to a message" },
  { name: "unreact", args: "<msgid> <value>", summary: "Take a reaction back" },
  { name: "redact", args: "<msgid> [reason]", summary: "Withdraw a message you sent" },
  { name: "nick", args: "<nick>", summary: "Change your nickname" },
  { name: "setname", args: "<text>", summary: "Change the real name a whois shows" },
  { name: "topic", args: "[topic]", summary: "Show or set the channel topic" },
  { name: "mode", args: "<target> <modes>", summary: "Change channel or user modes" },
  { name: "kick", args: "<nick> [reason]", summary: "Remove someone from the channel" },
  { name: "kickban", args: "<nick> [reason]", summary: "Ban the nick and remove them" },
  { name: "op", args: "<nick>...", summary: "Give channel operator" },
  { name: "deop", args: "<nick>...", summary: "Take channel operator away" },
  { name: "voice", args: "<nick>...", summary: "Give voice" },
  { name: "devoice", args: "<nick>...", summary: "Take voice away" },
  { name: "ban", args: "[nick|mask]...", summary: "Ban, or read the list with no argument" },
  { name: "unban", args: "<mask>...", summary: "Lift a ban" },
  { name: "names", args: "[channel]", summary: "Who is in it, as the server has it" },
  { name: "cycle", args: "[channel]", summary: "Leave and come straight back" },
  {
    name: "knock",
    args: "<channel> [text]",
    summary: "Ask to be let into an invite-only channel",
  },
  { name: "oper", args: "<name> <password>", summary: "Take server operator" },
  { name: "invite", args: "<nick> [channel]", summary: "Invite someone" },
  { name: "list", args: "[pattern]", summary: "List the channels on this network" },
  { name: "whois", args: "<nick>", summary: "Look someone up" },
  { name: "whowas", args: "<nick>", summary: "Look up somebody who has gone" },
  {
    name: "verify",
    args: "[account] <code>",
    summary: "Finish registering an account",
  },
  { name: "away", args: "[reason]", summary: "Mark yourself away" },
  { name: "back", args: "", summary: "Come back from away" },
  { name: "ignore", args: "[nick]", summary: "Stop hearing from someone, or list who is ignored" },
  { name: "unignore", args: "<nick>", summary: "Hear from them again" },
  { name: "watch", args: "[nick|-nick]", summary: "Watch a nick, remove one, or list them" },
  { name: "quit", args: "[reason]", summary: "Disconnect from the network" },
  { name: "raw", args: "<line>", summary: "Send a protocol line unchanged" },
  { name: "close", args: "[target]", summary: "Close this conversation and forget it" },
  {
    name: "connect",
    args: "",
    summary: "Connect this network",
    runs: "connection",
  },
  {
    name: "disconnect",
    args: "[reason]",
    summary: "Disconnect this network, leaving its conversations open",
    runs: "connection",
  },
  { name: "help", args: "", summary: "List the commands ircx knows" },
];

/** What the composer prints above the box. */
export function usage(command: SlashCommand): string {
  return command.args === "" ? `/${command.name}` : `/${command.name} ${command.args}`;
}

/** What the window does itself, rather than sending. */
export async function runConnectionCommand(
  input: string,
  network: string,
): Promise<boolean> {
  if (!input.startsWith("/")) return false;
  const [typed = "", ...rest] = input.slice(1).split(" ");
  const command = COMMANDS.find(
    (known) => known.runs === "connection" && known.name === typed.toLowerCase(),
  );
  if (!command) return false;

  if (command.name === "connect") await ipc.connectNetwork(network);
  else await ipc.disconnectNetwork(network, rest.join(" ").trim() || undefined);
  return true;
}

/** The commands to hint for, or null when the caret is not on a bare command word. */
export function matchCommands(text: string): SlashCommand[] | null {
  const typed = /^\/([a-z0-9]*)$/i.exec(text);
  if (!typed) return null;
  const prefix = typed[1]!.toLowerCase();
  const matches = COMMANDS.filter((c) => c.name.startsWith(prefix));
  return matches.length > 0 ? matches : null;
}

/** The one channel `input` joins, if it joins exactly one. */
export function channelJoinedBy(input: string): string | null {
  if (!input.startsWith("/")) return null;
  const [name = "", channel = ""] = input.slice(1).split(/\s+/);
  if (!["join", "j"].includes(name.toLowerCase())) return null;
  return /^[#&!+][^,]*$/.test(channel) ? channel : null;
}
