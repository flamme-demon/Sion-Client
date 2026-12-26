/**
 * Meeting transcription, receiving side. The engines (speech recognition,
 * summary) run in the desktop client (GPUI): everyone transcribes their own
 * voice there and publishes their segments in the room (`com.sion.transcript`).
 * This application shows them, with:
 * - the "armed" intent of the peers, received in a native data packet
 *   (`sion-transcribe-arm`): the visible invitation;
 * - the sessions (`com.sion.transcript.session`), anchors of the history.
 */

import { useAppStore } from "../stores/useAppStore";
import { useTranscriptStore } from "../stores/useTranscriptStore";

/** Native topic of the intent "I take part in the transcription". */
export const TRANSCRIBE_ARM_TOPIC = "sion-transcribe-arm";

// --- "Armed" intent of the peers: native data packet ---

const armedTranscribers = new Set<string>();

/** Armed peers → visible invitation (banner, badge), with their names. */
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

// Outside the voice room, no invitation any more: a peer disarmed while the
// user was away must not reappear at the next call.
useAppStore.subscribe((state, prev) => {
  if (prev.connectedVoiceChannel && !state.connectedVoiceChannel && armedTranscribers.size > 0) {
    armedTranscribers.clear();
    publierPairsArmes();
  }
});

/** `sion-transcribe-arm` packet of a peer (relayed by `useLiveKit`). */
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
  } catch { /* foreign packet */ }
}

/** Removes the peers who left (called at each update of the participants). */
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

// --- Sessions: started and ended by the desktop clients ---

/**
 * Ignores the starts older than this when the history is replayed: a session
 * whose client crashed without an `end` must not come back to life.
 */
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
