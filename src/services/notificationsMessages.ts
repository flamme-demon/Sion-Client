/** System notifications of the received messages. */
import i18n from "../i18n";
import { useAppStore } from "../stores/useAppStore";
import type { NotificationMode } from "../stores/useSettingsStore";

/** Someone in front of Sion: no need to notify. */
export { utilisateurPresent, etatPresence } from "./premierPlan";

// --- Should it notify? ---

export interface NatureMessage {
  poke: boolean;
  mp: boolean;
  mention: boolean;
  reponseAMoi: boolean;
  /** Message of the voice room the user is connected to. */
  salonVocal: boolean;
}

/**
 * The "Notifications" setting:
 * - poke: always;
 * - "all": direct messages, mentions, replies, and the voice room the user is
 *   in;
 * - "mentions": direct messages, mentions and replies to the user's messages;
 * - "minimal": direct messages only.
 */
export function doitNotifier(nature: NatureMessage, mode: NotificationMode): boolean {
  if (nature.poke) return true;
  if (mode === "all") return nature.salonVocal || nature.mp || nature.mention || nature.reponseAMoi;
  if (mode === "mentions") return nature.mp || nature.mention || nature.reponseAMoi;
  if (mode === "minimal") return nature.mp;
  return false;
}

/**
 * Does the message mention the user? Sion inserts `@<display name>`; `@<local
 * part>` and a link to the user's identifier (other clients) are accepted too.
 */
export function estMention(
  texte: string | undefined,
  html: string | undefined,
  moi: string | null | undefined,
  nomAffiche?: string | null,
): boolean {
  if (!moi) return false;
  const partieLocale = moi.slice(0, moi.indexOf(":") > 0 ? moi.indexOf(":") : undefined);
  const corps = texte ?? "";
  if (partieLocale && corps.includes(partieLocale)) return true;
  if (nomAffiche && nomAffiche !== moi && corps.includes(`@${nomAffiche}`)) return true;
  return !!html && html.includes(moi);
}

// ── Envoi ────────────────────────────────────────────────────────────────────

let actionsEnregistrees = false;

/**
 * Opens the room of a notification, then its message (even outside the loaded
 * thread). On a phone, also switches from the list to the chat.
 */
export function ouvrirMessage(salon: string, evenement?: string | null): void {
  const app = useAppStore.getState();
  app.setActiveChannel(salon, false);
  app.setMobileView("chat");
  if (evenement) {
    // Lets the room show before looking for the message in it.
    setTimeout(() => void import("./allerAuMessage").then((m) => m.allerAuMessage(evenement)), 300);
  }
}

/**
 * Android: the "Messages" channel of the push service, of high importance
 * (banner on the screen). Without it, the Tauri module published on its
 * "default" channel, of normal importance: a poke vibrated without showing up
 * on an unlocked screen. Created here when it does not exist yet (push service
 * never started); Android leaves an existing one as it is.
 */
const CANAL_MESSAGES = "sion_push_messages";
let canalPret: Promise<void> | null = null;
export async function canalMessagesAndroid(): Promise<string | undefined> {
  canalPret ??= import("@tauri-apps/plugin-notification")
    .then(({ createChannel, Importance }) =>
      createChannel({
        id: CANAL_MESSAGES,
        name: "Messages",
        description: i18n.t("chat.notificationChannel"),
        importance: Importance.High,
        vibration: true,
      }))
    .catch(() => {});
  await canalPret;
  return CANAL_MESSAGES;
}

/**
 * System notification (`tauri-plugin-notification`, Android): "Reply" (text
 * field) and "Open".
 */
export async function envoyerNotification(n: { titre: string; corps: string; salon: string; evenement?: string }): Promise<void> {
  try {
    const { sendNotification, isPermissionGranted, requestPermission, registerActionTypes } =
      await import("@tauri-apps/plugin-notification");
    let autorise = await isPermissionGranted();
    if (!autorise) autorise = (await requestPermission()) === "granted";
    if (!autorise) return;

    if (!actionsEnregistrees) {
      actionsEnregistrees = true;
      await registerActionTypes([{
        id: "msg-reply",
        actions: [
          { id: "reply", title: i18n.t("chat.reply"), input: true, inputButtonTitle: i18n.t("common.send"), inputPlaceholder: i18n.t("chat.reply") },
          { id: "open", title: i18n.t("common.open"), foreground: true },
        ],
      }]).catch(() => {});
      // MainActivity handles the touch and the reply (even with the app closed)
      // and replays them through `__SION_OPEN_ROOM__` / `__SION_REPONDRE__`
      // (App.tsx); nothing to listen to here.
    }

    const channelId = await canalMessagesAndroid();
    sendNotification({
      title: n.titre,
      body: n.corps,
      icon: "icons/128x128.png",
      actionTypeId: "msg-reply",
      extra: { roomId: n.salon, eventId: n.evenement ?? "" },
      ...(channelId ? { channelId } : {}),
    });
  } catch {
    // Outside Tauri: web notification, a click opens the room.
    if (typeof Notification !== "undefined" && Notification.permission === "granted") {
      const notif = new Notification(n.titre, { body: n.corps, icon: "/icons/128x128.png" });
      notif.onclick = () => {
        window.focus();
        ouvrirMessage(n.salon, n.evenement);
      };
    }
  }
}
