/**
 * Transcription de réunion, côté réception. Les moteurs (reconnaissance
 * vocale, résumé) tournent dans le client bureau (GPUI) : chacun y transcrit
 * sa propre voix et publie ses segments dans le salon (`com.sion.transcript`).
 * Cette application les affiche, avec :
 * - l'intention « armé » des pairs, reçue sur un data packet natif
 *   (`sion-transcribe-arm`) : l'invitation visible ;
 * - les sessions (`com.sion.transcript.session`), ancres de l'historique.
 */

import { useAppStore } from "../stores/useAppStore";
import { useTranscriptStore } from "../stores/useTranscriptStore";

/** Topic natif de l'intention « je participe à la transcription ». */
export const TRANSCRIBE_ARM_TOPIC = "sion-transcribe-arm";

// ---------------------------------------------------------------------------
// Intention « armé » des pairs — data packet natif.
// ---------------------------------------------------------------------------

const armedTranscribers = new Set<string>();

/** Pairs armés → invitation visible (bandeau, pastille), avec leurs noms.
 *  Plus rien ne la remplissait depuis le passage au moteur vocal natif :
 *  le paquet arrivait, l'invitation ne s'affichait jamais (02/10). */
function publierPairsArmes(): void {
  void import("../stores/useLiveKitStore").then(({ useLiveKitStore }) => {
    const participants = useLiveKitStore.getState().participants;
    const pairs = Array.from(armedTranscribers).map((identity) => ({
      identity,
      name: participants.find((p) => p.identity === identity)?.name
        || identity.replace(/^@/, "").split(":")[0],
    }));
    useTranscriptStore.getState().setArmedPeers(pairs);
  }).catch(() => {});
}

// Hors du vocal, plus d'invitation : un pair désarmé pendant notre absence
// ne doit pas réapparaître à l'appel suivant.
useAppStore.subscribe((state, prev) => {
  if (prev.connectedVoiceChannel && !state.connectedVoiceChannel && armedTranscribers.size > 0) {
    armedTranscribers.clear();
    publierPairsArmes();
  }
});

/** Paquet `sion-transcribe-arm` d'un pair (relayé par `useLiveKit`). */
export function handleArmData(sender: string, payload: Uint8Array): void {
  if (!sender) return;
  try {
    const parsed = JSON.parse(new TextDecoder().decode(payload)) as { armed?: boolean };
    const before = armedTranscribers.size;
    if (parsed.armed === true) armedTranscribers.add(sender);
    else armedTranscribers.delete(sender);
    if (armedTranscribers.size !== before) {
      console.log(
        `[Sion][transcribe] ${sender} ${parsed.armed ? "armé" : "désarmé"} (${armedTranscribers.size} pair(s) armé(s))`,
      );
      publierPairsArmes();
    }
  } catch { /* paquet étranger */ }
}

/** Retire les pairs partis (appelé à chaque mise à jour des participants). */
export function syncArmedTranscribers(identities: string[]): void {
  const present = new Set(identities);
  let changed = false;
  for (const id of Array.from(armedTranscribers)) {
    if (!present.has(id)) {
      armedTranscribers.delete(id);
      changed = true;
    }
  }
  if (changed) {
    console.log(`[Sion][transcribe] pairs armés après départ: ${armedTranscribers.size}`);
    publierPairsArmes();
  }
}

// ---------------------------------------------------------------------------
// Sessions : démarrées et terminées par les clients bureau.
// ---------------------------------------------------------------------------

/** Ignore les démarrages plus vieux que ça lors du rejeu d'historique : une
 *  session dont le client a crashé sans `end` ne doit pas ressusciter. */
const SESSION_FRESHNESS_MS = 12 * 3600 * 1000;

/** React to a `com.sion.transcript.session` event (live, echo or history
 *  replay). Called from the useMatrixStore timeline/decrypted routers. */
export function handleSessionEvent(roomId: string, action: "start" | "end", id: string, ts: number, sender: string): void {
  const store = useTranscriptStore.getState();
  const cur = store.sessions[roomId];

  // Every sighting feeds the history, including starts too stale to adopt
  // as the live session below.
  store.upsertHistorySession(
    roomId,
    action === "start" ? { id, ts, startedBy: sender } : { id, endedAt: ts },
  );

  if (action === "start") {
    if (Date.now() - ts > SESSION_FRESHNESS_MS) return; // stale history
    if (cur && !cur.endedAt) {
      // Concurrent proposals: adopt the earliest (ties: lowest uuid) so all
      // clients converge on the same session id.
      if (cur.id === id) return;
      if (ts > cur.ts || (ts === cur.ts && id > cur.id)) return;
    }
    store.setSession(roomId, { id, ts, startedBy: sender });
    console.log(`[Sion][transcribe] session ${id.slice(0, 8)} adopted (started by ${sender || "?"})`);
    return;
  }

  // action === "end"
  if (!cur || cur.id !== id || cur.endedAt) return;
  store.setSession(roomId, { ...cur, endedAt: ts });
  console.log(`[Sion][transcribe] session ${id.slice(0, 8)} ended for everyone`);
}
