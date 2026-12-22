import { chooseFile, ipc } from "@/lib/ipc";

/** Picks a file and offers it to one person. */
export async function sendFileTo(network: string, nick: string): Promise<void> {
  const path = await chooseFile(`Send a file to ${nick}`, []);
  if (path === null) return;
  await ipc.offerFile(network, nick, path);
}
