import * as cacheRust from "./cacheRust";

/**
 * Find the admin room (Continuwuity's admin room).
 */
export function findAdminRoom(): string | null {
  return cacheRust.salonAdmin();
}

/**
 * Send an admin command and wait for the bot's response by polling the timeline.
 */
export async function sendAdminCommand(command: string, timeoutMs = 15000): Promise<string> {
  // The core sends and waits for the answer of the bot (15 s).
  void timeoutMs;
  const { commandeAdmin } = await import("./matrixCore");
  return commandeAdmin(command);
}

/**
 * Parse the user list response from admin commands.
 * Returns user IDs found in the response.
 */
export function parseUserList(response: string): string[] {
  const userIds: string[] = [];
  const text = response.replace(/<[^>]+>/g, " ");
  const matches = text.matchAll(/@[a-zA-Z0-9._=-]+:[a-zA-Z0-9.-]+/g);
  for (const match of matches) {
    if (!match[0].includes("conduit") && !match[0].includes("continuwuity")) {
      if (!userIds.includes(match[0])) {
        userIds.push(match[0]);
      }
    }
  }
  return userIds;
}

/**
 * Account announced by the sign-up notice that Continuwuity posts in the
 * administration room (`admin_room_notices`, on by default): `New user
 * "@x:server" registered on this server from IP …`. `null` for any other
 * message, or when it does not come from the bot of the server.
 */
export function compteAnnonceInscrit(texte: string, expediteur: string | undefined): string | null {
  if (!expediteur || !/^@(conduit|continuwuity):/.test(expediteur)) return null;
  const m = texte.match(/New user "(@[^"\s]+:[^"\s]+)" registered on this server/);
  return m ? m[1] : null;
}

/**
 * Brings an account of this server into a room through the bot. Since
 * Continuwuity 26.11, the bot follows the rules of the room: the core first
 * invites into a room that is not public, then checks the membership with the
 * server (a refusal of the bot is not taken for a success).
 */
export async function forcerEntree(userId: string, roomId: string): Promise<void> {
  const { forcerEntree: forcer } = await import("./matrixCore");
  await forcer(userId, roomId);
}
