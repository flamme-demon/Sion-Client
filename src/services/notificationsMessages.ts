/**
 * Notifications système des messages reçus, communes aux deux moteurs.
 *
 * Elles ne vivaient que dans le moteur JS (`useMatrixStore`) : depuis que le
 * cœur Rust est le moteur par défaut (2.0 beta 2), aucune mention, réponse ni
 * MP ne notifiait plus (28/09).
 */
import { useAppStore } from "../stores/useAppStore";
import type { NotificationMode } from "../stores/useSettingsStore";
import { SUR_ANDROID } from "../utils/plateforme";

/** Quelqu'un devant Sion : inutile de notifier. */
export { utilisateurPresent, etatPresence } from "./premierPlan";

// ── Faut-il notifier ? ───────────────────────────────────────────────────────

export interface NatureMessage {
  poke: boolean;
  mp: boolean;
  mention: boolean;
  reponseAMoi: boolean;
  /** Message du salon vocal où l'on est connecté. */
  salonVocal: boolean;
}

/**
 * Le réglage « Notifications » :
 * - poke : toujours ;
 * - « all » : MP, mentions, réponses, et le salon vocal où l'on est ;
 * - « mentions » : MP, mentions et réponses à mes messages ;
 * - « minimal » : MP seulement.
 */
export function doitNotifier(nature: NatureMessage, mode: NotificationMode): boolean {
  if (nature.poke) return true;
  if (mode === "all") return nature.salonVocal || nature.mp || nature.mention || nature.reponseAMoi;
  if (mode === "mentions") return nature.mp || nature.mention || nature.reponseAMoi;
  if (mode === "minimal") return nature.mp;
  return false;
}

/**
 * Le message me mentionne-t-il ? Sion insère `@<nom affiché>` ; on accepte
 * aussi `@<partie locale>` et un lien vers mon identifiant (autres clients).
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

/** Ouvre le salon d'une notification, puis son message (même hors du fil
 *  chargé). Sur téléphone, bascule aussi de la liste au chat. */
export function ouvrirMessage(salon: string, evenement?: string | null): void {
  const app = useAppStore.getState();
  app.setActiveChannel(salon, false);
  app.setMobileView("chat");
  if (evenement) {
    // Laisse le salon s'afficher avant d'y chercher le message.
    setTimeout(() => void import("./allerAuMessage").then((m) => m.allerAuMessage(evenement)), 300);
  }
}

/** Android : le canal « Messages » du service push, en importance haute
 *  (bandeau à l'écran). Sans lui, le module de Tauri publiait sur son canal
 *  « default », en importance normale : un poke vibrait sans s'afficher,
 *  écran déverrouillé (01/10). Créé ici s'il n'existe pas encore (service
 *  push jamais lancé) ; existant, Android le laisse tel quel. */
const CANAL_MESSAGES = "sion_push_messages";
let canalPret: Promise<void> | null = null;
export async function canalMessagesAndroid(): Promise<string | undefined> {
  if (!SUR_ANDROID) return undefined;
  canalPret ??= import("@tauri-apps/plugin-notification")
    .then(({ createChannel, Importance }) =>
      createChannel({
        id: CANAL_MESSAGES,
        name: "Messages",
        description: "Notifications de nouveaux messages",
        importance: Importance.High,
        vibration: true,
      }))
    .catch(() => {});
  await canalPret;
  return CANAL_MESSAGES;
}

/** Notification système (`tauri-plugin-notification`, Android) : « Répondre »
 *  (champ de saisie) et « Ouvrir ». */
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
          { id: "reply", title: "Répondre", input: true, inputButtonTitle: "Envoyer", inputPlaceholder: "Votre réponse..." },
          { id: "open", title: "Ouvrir", foreground: true },
        ],
      }]).catch(() => {});
      // MainActivity reprend le toucher et la réponse (même appli fermée) et
      // les rejoue par `__SION_OPEN_ROOM__` / `__SION_REPONDRE__` (App.tsx) ;
      // le module ne les transmet plus, rien à écouter ici.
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
    // Hors Tauri : notification web, clic = ouvrir le salon.
    if (typeof Notification !== "undefined" && Notification.permission === "granted") {
      const notif = new Notification(n.titre, { body: n.corps, icon: "/icons/128x128.png" });
      notif.onclick = () => {
        window.focus();
        ouvrirMessage(n.salon, n.evenement);
      };
    }
  }
}
