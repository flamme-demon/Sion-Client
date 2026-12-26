/**
 * Events specific to Sion received in the thread of a room: removal from a
 * voice room (`com.sion.voice_kick`), meeting transcription
 * (`com.sion.transcript`, `com.sion.transcript.session`). The Rust core relays
 * them (`matrix-evenement-sion`).
 */
import { useAppStore } from "../stores/useAppStore";
import type { TranscriptEntry } from "../stores/useTranscriptStore";
import { playKickCue, playMemberKickedCue, noteKicked } from "./voiceChannelSounds";

export interface EvenementSionRecu {
  salon: string;
  type: string;
  sender: string;
  ts: number;
  content: Record<string, unknown> | null | undefined;
  /** Identifier of the event, when it is known. */
  id?: string;
}

/** What is known of the session and of the members. */
export interface ContexteSion {
  /** Notre identifiant Matrix. */
  moi: () => string | null;
  /** Power level of a member of the room. */
  niveau: (salon: string, utilisateur: string) => number | Promise<number>;
  /** Displayed name of a member, when it is known. */
  nom: (salon: string, utilisateur: string) => string | undefined;
}

/**
 * The same removal may arrive twice (local echo then decrypted event, under two
 * identifiers): it is handled once per target person within this window.
 */
const KICK_HANDLE_DEDUP_MS = 8000;
const recentlyHandledKicks = new Map<string, number>();

/**
 * Beyond this, it is a replay (initial synchronisation, reload), not a removal.
 */
const EJECTION_PERIMEE_MS = 60_000;

export async function traiterEvenementSion(ev: EvenementSionRecu, ctx: ContexteSion): Promise<void> {
  switch (ev.type) {
    case "com.sion.voice_kick":
      return traiterEjection(ev, ctx);
    case "com.sion.transcript.session":
      return traiterSessionTranscription(ev);
    case "com.sion.transcript":
      return traiterSegmentTranscription(ev, ctx);
    case "com.sion.transcript.summary":
      return traiterResume(ev);
  }
}

async function traiterEjection(ev: EvenementSionRecu, ctx: ContexteSion): Promise<void> {
  if (Date.now() - ev.ts > EJECTION_PERIMEE_MS) return;
  const content = ev.content;
  const vise = typeof content?.kicked_user === "string" ? content.kicked_user : "";
  if (!vise) return;

  // Only a moderator (level ≥ 50) can remove someone: holds for the target as
  // well as for the witnesses, so that a forged removal neither cuts nor plays
  // anything.
  const niveau = await ctx.niveau(ev.salon, ev.sender);
  if (niveau < 50) {
    console.warn("[Sion] Ignoring voice kick from non-moderator:", ev.sender, "PL:", niveau);
    return;
  }

  // Deduplicated AFTER checking the level: otherwise a forged removal would
  // mark the person as handled and neutralise a real one during the window.
  const now = Date.now();
  const last = recentlyHandledKicks.get(vise);
  if (last != null && now - last < KICK_HANDLE_DEDUP_MS) return;
  recentlyHandledKicks.set(vise, now);

  if (vise !== ctx.moi()) {
    // Someone else is removed: the other members of this call hear it, only
    // when in this same voice room.
    if (useAppStore.getState().connectedVoiceChannel === ev.salon) {
      // Their imminent LiveKit departure must not play a sound as well.
      noteKicked(vise);
      playMemberKickedCue();
    }
    return;
  }

  // The user is the one being removed.
  playKickCue();
  const parQui = (typeof content?.kicked_by_name === "string" && content.kicked_by_name)
    || ctx.nom(ev.salon, ev.sender) || ev.sender;
  console.warn("[Sion] Voice kicked by:", parQui);

  // Full departure: LiveKit and membership of the call.
  const salonQuitte = useAppStore.getState().connectedVoiceChannel;
  if (salonQuitte) {
    const { cleanupVoiceOnKick } = await import("../hooks/useVoiceChannel");
    void cleanupVoiceOnKick();
  }

  // Persistent message, with the room to come back to it.
  const raison = typeof content?.reason === "string" && content.reason ? ` — ${content.reason}` : "";
  useAppStore.setState({ kickMessage: `Kick par ${parQui}${raison}`, kickedFromRoom: salonQuitte || ev.salon });
}

async function traiterSessionTranscription(ev: EvenementSionRecu): Promise<void> {
  // Start (identifier and date) or collective end of a session: the service
  // decides on the adoption and on the reaction of the engine.
  const c = ev.content;
  if ((c?.action !== "start" && c?.action !== "end") || typeof c?.id !== "string") return;
  const { handleSessionEvent } = await import("./transcriptionService");
  handleSessionEvent(ev.salon, c.action, c.id, typeof c.ts === "number" ? c.ts : ev.ts, ev.sender);
}

/** A transcribed sentence, or `null` (empty content: deleted event). */
export function segmentTranscrit(ev: EvenementSionRecu, nom?: string): TranscriptEntry | null {
  const c = ev.content;
  const text = c?.text;
  if (typeof text !== "string" || !text) return null;
  return {
    id: ev.id || `${ev.salon}:${ev.ts}`,
    roomId: ev.salon,
    senderId: ev.sender,
    senderName: nom || ev.sender.replace(/^@/, "").split(":")[0],
    text,
    t0: typeof c?.t0 === "number" ? c.t0 : ev.ts,
    t1: typeof c?.t1 === "number" ? c.t1 : 0,
    ...(typeof c?.session === "string" ? { sessionId: c.session } : {}),
  };
}

async function traiterSegmentTranscription(ev: EvenementSionRecu, ctx: ContexteSion): Promise<void> {
  const segment = segmentTranscrit(ev, ctx.nom(ev.salon, ev.sender));
  if (!segment) return;
  const { useTranscriptStore } = await import("../stores/useTranscriptStore");
  // The store deduplicates by content: a segment received twice (local echo
  // then server, or replayed decryption) is only shown once.
  useTranscriptStore.getState().addEntry(segment);
}

/** Summary of a meeting, written by Sion on a computer in its private room. */
async function traiterResume(ev: EvenementSionRecu): Promise<void> {
  const c = ev.content;
  const text = typeof c?.text === "string" ? c.text.trim() : "";
  if (!text || typeof c?.session !== "string" || !c.session) return;
  const { useTranscriptStore } = await import("../stores/useTranscriptStore");
  const ecritLe = typeof c.generated_at === "number" ? c.generated_at : ev.ts;
  useTranscriptStore.getState().setSummary(ev.salon, c.session, text, ecritLe, c.complete !== true);
}

/** For the tests: forgets the removals already handled. */
export function oublierEjections(): void {
  recentlyHandledKicks.clear();
}
