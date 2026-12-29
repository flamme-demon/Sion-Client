/**
 * Push notification service using ntfy + Matrix pushers.
 *
 * Steps:
 * 1. make a unique topic for this device;
 * 2. declare to Matrix an HTTP pusher that points to the URL of this topic.
 *
 * The page does not receive the notifications itself: ntfy delivers them to the
 * system.
 */

import * as core from "./matrixCore";

// ntfy server of Sion: public (it appears in each pusher declared to the Matrix
// server); `VITE_NTFY_BASE_URL` replaces it for another server. The default
// value lives here because the CI has no `.env`.
export const NTFY_BASE_URL: string = import.meta.env.VITE_NTFY_BASE_URL || "https://push.sionchat.fr";
const PUSH_APP_ID = "fr.sionchat.client";

/** Administration room already muted on the server during this session. */
let salonAdminMuet: string | null = null;

/**
 * The administration room does not push to the phones: the commands of the
 * other admins and the answers of the bot would arrive by dozens per hour, each
 * push waking up the radio for nothing. Room rule: it only looks at the
 * identifier, reliable even when encrypted. The unread counts of Sion are
 * computed by the client and do not depend on it. The rules hold for the whole
 * account: a single device is enough to set it.
 */
export async function couperPushSalonAdmin(salon: string): Promise<void> {
  if (salonAdminMuet === salon) return;
  const corps = { actions: [] };
  await core.definirReglePush("global", "room", salon, corps);
  salonAdminMuet = salon;
}

/**
 * ntfy topic of this device: 128 random bits drawn when it is first declared,
 * then kept as long as the account and the device stay the same. The name of
 * the topic is the only secret that protects the listening: derived from the
 * account and the device, it could be guessed, and anyone could have read the
 * message notices (room, event) or published false ones. Once lost (data
 * erased), a new one is drawn: the core then removes the pusher of the old one.
 */
const CLE_SUJET = "sion-push-sujet";
const FORME_SUJET = /^sion_[0-9a-f]{32}$/;

export function sujetAppareil(userId: string, deviceId: string): string {
  const compte = `${userId}|${deviceId}`;
  try {
    const garde = JSON.parse(localStorage.getItem(CLE_SUJET) ?? "null") as { compte?: string; sujet?: string } | null;
    if (garde?.compte === compte && garde.sujet && FORME_SUJET.test(garde.sujet)) return garde.sujet;
  } catch { /* unreadable: draw another one */ }
  const octets = crypto.getRandomValues(new Uint8Array(16));
  const sujet = `sion_${Array.from(octets, (o) => o.toString(16).padStart(2, "0")).join("")}`;
  try {
    localStorage.setItem(CLE_SUJET, JSON.stringify({ compte, sujet }));
  } catch { /* storage not available: topic for this session only */ }
  return sujet;
}

/** Sign-out: the next account (or device) will have its own topic. */
function oublierSujet(): void {
  try {
    localStorage.removeItem(CLE_SUJET);
  } catch { /* nothing to forget */ }
}

/** For the logs: the address without the secret. */
export function sujetMasque(topicUrl: string): string {
  return topicUrl.replace(/(sion_[0-9a-z]{4})[0-9a-z]+/, "$1…");
}

/**
 * Matrix gateway of ntfy ("push gateway" specification): the server posts
 * there, ntfy publishes on the topic given as the pusher key.
 */
const PASSERELLE = `${NTFY_BASE_URL}/_matrix/push/v1/notify`;

/** Topic of this device, from the session. */
async function sujetRust(): Promise<{ topicUrl: string; appareil: string } | null> {
  const { useAuthStore } = await import("../stores/useAuthStore");
  const c = useAuthStore.getState().credentials;
  if (!c?.userId || !c.deviceId) return null;
  return { topicUrl: `${NTFY_BASE_URL}/${sujetAppareil(c.userId, c.deviceId)}`, appareil: c.deviceId };
}

/** Register a Matrix HTTP pusher that sends notifications to our ntfy topic */
export async function registerPusher(): Promise<void> {
  const s = await sujetRust();
  if (!s) return;
  try {
    await core.enregistrerPusher(PASSERELLE, s.topicUrl, PUSH_APP_ID, s.appareil);
    console.info(`[Sion][push] pusher déclaré (${sujetMasque(s.topicUrl)})`);
    const { startPushListener } = await import("./androidVoiceService");
    startPushListener(s.topicUrl);
  } catch (err) {
    console.warn("[Sion][push] pusher non déclaré :", err);
  }
  return;
}

/** Unregister the pusher (on logout) */
export async function unregisterPusher(): Promise<void> {
  // The listening stops whatever happens to the removal on the server.
  const { stopPushListener } = await import("./androidVoiceService");
  stopPushListener();
  const s = await sujetRust();
  if (!s) return;
  await core.retirerPusher(s.topicUrl, PUSH_APP_ID).catch(() => {});
  oublierSujet();
  return;
}
