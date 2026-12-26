/**
 * Voice reconnection after a long cut.
 *
 * The LiveKit SDK resumes a cut session by itself, but gives up after ten
 * attempts (~1 min 40). Beyond that (restarted server), Sion would leave the
 * call without trying anything. Here, Sion joins the same room again, at
 * growing intervals, for 30 minutes at most, unless the user gives up (button),
 * hangs up, or joins another room.
 */
import { useAppStore } from "../stores/useAppStore";

const PAUSES_S = [3, 5, 10, 20, 30];
const DUREE_MAX_MS = 30 * 60_000;

/**
 * Joining a voice room: the function of the buttons of the interface,
 * registered by App (same path as a click).
 */
let rejoindre: ((salon: string) => Promise<void>) | null = null;
export function enregistrerRejoindre(fn: (salon: string) => Promise<void>): void {
  rejoindre = fn;
}

interface Reprise {
  salon: string;
  essai: number;
  debut: number;
  /** Microphone and deafened state at the time of the loss. */
  muet: boolean;
  sourd: boolean;
  minuteur?: ReturnType<typeof setTimeout>;
}
let enCours: Reprise | null = null;

function journal(message: string): void {
  console.info(`[Sion][voix] reconnexion : ${message}`);
  void import("@tauri-apps/plugin-log").then(({ info }) => info(`[Sion][voix] reconnexion : ${message}`)).catch(() => {});
}

/**
 * Session lost against the user's will: to call BEFORE the microphone and
 * deafened states are reset.
 */
export function demarrerReconnexion(salon: string, muet: boolean, sourd: boolean): void {
  arreterReconnexion();
  enCours = { salon, essai: 0, debut: Date.now(), muet, sourd };
  useAppStore.getState().setReconnexionVocale({ salon, essai: 0 });
  journal(`session perdue, reprise de ${salon}`);
  planifier(enCours);
}

/** Giving up (button), hanging up, another room, signing out. */
export function arreterReconnexion(): void {
  if (!enCours) return;
  clearTimeout(enCours.minuteur);
  enCours = null;
  useAppStore.getState().setReconnexionVocale(null);
}

/** A room joined by hand: the resumption of ANOTHER room stops. */
export function salonRejointALaMain(salon: string): void {
  if (enCours && enCours.salon !== salon) arreterReconnexion();
}

function planifier(r: Reprise): void {
  const pause = PAUSES_S[Math.min(r.essai, PAUSES_S.length - 1)] * 1000;
  r.minuteur = setTimeout(() => void essayer(r), pause);
}

async function essayer(r: Reprise): Promise<void> {
  if (enCours !== r || !rejoindre) return;
  const app = useAppStore.getState();
  if (app.connectedVoiceChannel || app.connectingVoiceChannel) {
    // Joined in the meantime (by hand, or elsewhere): nothing to resume any
    // more.
    if (app.connectedVoiceChannel) arreterReconnexion();
    else planifier(r);
    return;
  }
  r.essai += 1;
  app.setReconnexionVocale({ salon: r.salon, essai: r.essai });
  // Microphone off BEFORE joining: the user does not come back with an open
  // microphone.
  if (useAppStore.getState().isMuted !== r.muet) await useAppStore.getState().toggleMute(true);
  try {
    await rejoindre(r.salon);
  } catch (err) {
    journal(`essai ${r.essai} échoué (${String(err)})`);
  }
  if (enCours !== r) return;
  if (useAppStore.getState().connectedVoiceChannel === r.salon) {
    journal(`salon rejoint à l'essai ${r.essai}`);
    arreterReconnexion();
    if (r.sourd && !useAppStore.getState().isDeafened) await useAppStore.getState().toggleDeafen();
    return;
  }
  if (Date.now() - r.debut > DUREE_MAX_MS) {
    journal("abandon après 30 minutes");
    arreterReconnexion();
    return;
  }
  planifier(r);
}
