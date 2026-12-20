import { getMatrixClient } from "./matrixService";
import * as cacheRust from "./cacheRust";
import { moteurRust } from "./moteur";

/**
 * Find the admin room (Continuwuity's admin room).
 */
export function findAdminRoom(): string | null {
  if (moteurRust()) {
    return cacheRust.salonAdmin();
  }
  const client = getMatrixClient();
  if (!client) return null;

  const serverName = client.getDomain() || "";
  const botId = `@conduit:${serverName}`;

  // Single pass: score each room and pick the best match
  let bestRoom: string | null = null;
  let bestScore = 0;

  for (const room of client.getRooms()) {
    const members = room.getJoinedMembers();
    const name = (room.name || "").toLowerCase();
    const alias = room.getCanonicalAlias() || "";
    const hasBot = members.some((m) => m.userId === botId);
    const hasConduitMember = members.some((m) => m.userId.includes("conduit"));

    let score = 0;

    // Priority 1: bot present. Un DM avec le bot (2 membres) est un PIÈGE :
    // il contient le bot lui aussi et ferait jeu égal avec la vraie salle
    // admin — d'où un score moindre, pour que la salle où le bot répond aux
    // commandes gagne.
    if (hasBot) score += members.length > 2 ? 12 : 6;
    // Priority 2: admin room name
    if (name.includes("admin") && (name.includes("conduit") || name.includes("continuwuity"))) score += 8;
    // Priority 3: admin alias
    if (alias.includes("#admins:") || alias.includes("#conduit:")) score += 6;
    // Priority 4: DM with bot (2 members only)
    if (hasBot && members.length === 2) score += 4;
    // Priority 5: any conduit-related member
    if (hasConduitMember && score === 0) score += 1;

    if (score > bestScore) {
      bestScore = score;
      bestRoom = room.roomId;
    }
  }

  return bestRoom;
}

/**
 * Get the bot user ID for the current server.
 */
function getBotId(): string {
  const client = getMatrixClient();
  const serverName = client?.getDomain() || "";
  return `@conduit:${serverName}`;
}

/**
 * Send an admin command and wait for the bot's response by polling the timeline.
 */
export async function sendAdminCommand(command: string, timeoutMs = 15000): Promise<string> {
  if (moteurRust()) {
    // Envoi et attente de la réponse du robot par le cœur (15 s).
    void timeoutMs;
    const { commandeAdmin } = await import("./matrixCore");
    return commandeAdmin(command);
  }
  const client = getMatrixClient();
  if (!client) throw new Error("Matrix client not initialized");

  const adminRoomId = findAdminRoom();
  if (!adminRoomId) throw new Error("Admin room not found");

  const botId = getBotId();
  const room = client.getRoom(adminRoomId);
  if (!room) throw new Error("Admin room not accessible");

  // Remember the timestamp before sending
  const sendTime = Date.now();

  // Send the command
  await client.sendTextMessage(adminRoomId, command);

  // Poll the timeline for the bot's response
  const pollInterval = 500;
  const maxAttempts = Math.ceil(timeoutMs / pollInterval);

  for (let i = 0; i < maxAttempts; i++) {
    await new Promise((r) => setTimeout(r, pollInterval));

    // Check recent timeline events
    const timeline = room.getLiveTimeline().getEvents();
    for (let j = timeline.length - 1; j >= 0; j--) {
      const event = timeline[j];
      const ts = event.getTs?.() || 0;

      // Only look at events after we sent the command
      if (ts < sendTime - 2000) break;

      if (event.getType?.() !== "m.room.message") continue;
      if (event.getSender?.() !== botId) continue;

      const content = event.getContent?.();
      const body = content?.formatted_body || content?.body || "";
      if (body) return body;
    }
  }

  throw new Error("Admin command timeout");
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
 * Compte annoncé par l'avis d'inscription que Continuwuity poste dans le
 * salon d'administration (`admin_room_notices`, actif par défaut) :
 * `New user "@x:serveur" registered on this server from IP …`. `null` pour
 * tout autre message, ou s'il ne vient pas du bot du serveur.
 */
export function compteAnnonceInscrit(texte: string, expediteur: string | undefined): string | null {
  if (!expediteur || !/^@(conduit|continuwuity):/.test(expediteur)) return null;
  const m = texte.match(/New user "(@[^"\s]+:[^"\s]+)" registered on this server/);
  return m ? m[1] : null;
}

/**
 * Fait entrer un compte de ce serveur dans un salon par le robot. Depuis
 * Continuwuity 26.11, le robot suit les règles du salon : le moteur Rust
 * invite d'abord dans un salon qui n'est pas public, puis vérifie l'adhésion
 * auprès du serveur (un refus du robot n'est plus pris pour un succès).
 */
export async function forcerEntree(userId: string, roomId: string): Promise<void> {
  if (moteurRust()) {
    const { forcerEntree: forcer } = await import("./matrixCore");
    await forcer(userId, roomId);
    return;
  }
  await sendAdminCommand(`!admin users force-join-room ${userId} ${roomId}`);
}
