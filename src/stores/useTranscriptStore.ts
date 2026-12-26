import { create } from "zustand";

/** One transcribed utterance, as carried by a `com.sion.transcript` event. */
export interface TranscriptEntry {
  /** Matrix event id (or a local placeholder until the echo reconciles). */
  id: string;
  roomId: string;
  senderId: string;
  senderName: string;
  text: string;
  /** Utterance start/end, epoch ms (from the speaker's clock). */
  t0: number;
  t1: number;
  /** Transcription session this segment belongs to. Missing on segments from
   *  pre-session clients. */
  sessionId?: string;
}

/** One meeting-transcription session: born when a SECOND participant arms
 *  (uuid + date), ended for everyone by any participant. The unit of the
 *  future transcript history. */
interface TranscriptSession {
  id: string;
  /** Session start, epoch ms (from the starter's clock). */
  ts: number;
  /** Matrix user who emitted the adopted start event. */
  startedBy: string;
  /** Set when an end event arrived — the session is over for everyone. */
  endedAt?: number;
}

/**
 * Meeting this account took part in: one private room per session, linked to
 * the voice room.
 */
export interface Reunion {
  salon: string;
  parent: string;
  creeLe: number;
}

interface ResumeReunion {
  text: string;
  ts: number;
  /** Written by someone who arrived along the way. */
  partiel?: boolean;
}

/** Cap per room — a 3 h meeting is well under this; beyond it we drop the
 *  oldest entries to bound memory. */
const MAX_ENTRIES_PER_ROOM = 5000;

interface TranscriptStore {
  /** Entries per room, sorted by t0. */
  entries: Record<string, TranscriptEntry[]>;
  /** Active (or last) session per room. null/absent = none. */
  sessions: Record<string, TranscriptSession | null>;
  /** Every session ever seen per room (live events + history backfill),
   *  sorted newest first — the transcript history. */
  history: Record<string, TranscriptSession[]>;
  /**
   * Published summaries, by room then by session: the most recent complete one,
   * otherwise the most recent (same choice as on the computer).
   */
  summaries: Record<string, Record<string, ResumeReunion>>;
  /** Transcribed meetings of this account, newest first. */
  reunions: Reunion[];
  /** Remote participants currently armed ("waiting for a 2nd") in OUR voice
   *  channel — the visible invitation. Rempli par `transcriptionService`
   *  (paquets `sion-transcribe-arm`). */
  armedPeers: { identity: string; name: string }[];

  addEntry: (entry: TranscriptEntry) => void;
  /** A whole meeting at once: a single update of the display. */
  ajouterEntrees: (roomId: string, entrees: TranscriptEntry[]) => void;
  definirReunions: (reunions: Reunion[]) => void;
  /** Sign-out: nothing of a meeting stays for the next account. */
  vider: () => void;
  setSession: (roomId: string, session: TranscriptSession | null) => void;
  /** Merge a session sighting into the history (by id): earliest ts wins,
   *  endedAt/startedBy fill in as they become known. */
  upsertHistorySession: (roomId: string, session: Partial<TranscriptSession> & { id: string }) => void;
  setSummary: (roomId: string, sessionId: string, text: string, ts: number, partiel?: boolean) => void;
  setArmedPeers: (peers: { identity: string; name: string }[]) => void;
}

export const useTranscriptStore = create<TranscriptStore>((set) => ({
  entries: {},
  sessions: {},
  history: {},
  summaries: {},
  reunions: [],
  armedPeers: [],

  addEntry: (entry) =>
    set((s) => {
      const list = s.entries[entry.roomId] || [];
      // Dedup: the same utterance can reach us twice (local echo with a "~"
      // id then the server event, or a decrypt replay). The content
      // (sender, t0, text) is stable across both deliveries, unlike the event
      // id — compared field by field: building a signature string for every
      // stored entry on every add was quadratic (01/10).
      if (list.some((e) => e.id === entry.id
        || (e.senderId === entry.senderId && e.t0 === entry.t0 && e.text === entry.text))) {
        return s;
      }
      // Inserted in place (segments nearly always arrive in order) rather
      // than re-sorting the whole list on every add; after any equal t0, as
      // the stable sort did.
      let i = list.length;
      while (i > 0 && list[i - 1].t0 > entry.t0) i--;
      let next = list.slice();
      next.splice(i, 0, entry);
      if (next.length > MAX_ENTRIES_PER_ROOM) {
        next = next.slice(next.length - MAX_ENTRIES_PER_ROOM);
      }
      return { entries: { ...s.entries, [entry.roomId]: next } };
    }),

  ajouterEntrees: (roomId, entrees) =>
    set((s) => {
      const avant = s.entries[roomId] ?? [];
      const contenu = (e: TranscriptEntry) => `${e.senderId}\n${e.t0}\n${e.text}`;
      const vus = new Set(avant.flatMap((e) => [e.id, contenu(e)]));
      const nouvelles = entrees.filter((e) => {
        if (vus.has(e.id) || vus.has(contenu(e))) return false;
        vus.add(e.id).add(contenu(e));
        return true;
      });
      if (nouvelles.length === 0) return s;
      const toutes = [...avant, ...nouvelles].sort((a, b) => a.t0 - b.t0).slice(-MAX_ENTRIES_PER_ROOM);
      return { entries: { ...s.entries, [roomId]: toutes } };
    }),
  // The core publishes the rooms again at each message: an unchanged list keeps
  // its array and redraws nothing.
  definirReunions: (reunions) =>
    set((s) => (JSON.stringify(s.reunions) === JSON.stringify(reunions) ? s : { reunions })),
  vider: () => set({ entries: {}, sessions: {}, history: {}, summaries: {}, reunions: [], armedPeers: [] }),

  setSession: (roomId, session) =>
    set((s) => ({ sessions: { ...s.sessions, [roomId]: session } })),
  upsertHistorySession: (roomId, incoming) =>
    set((s) => {
      const list = s.history[roomId] || [];
      const existing = list.find((h) => h.id === incoming.id);
      let next: TranscriptSession[];
      if (existing) {
        const merged: TranscriptSession = {
          ...existing,
          // An "end" seen before its "start" seeds ts with the end time —
          // let the real (earlier) start correct it later.
          ts: incoming.ts != null ? Math.min(existing.ts, incoming.ts) : existing.ts,
          startedBy: existing.startedBy || incoming.startedBy || "",
          endedAt: incoming.endedAt ?? existing.endedAt,
        };
        if (
          merged.ts === existing.ts &&
          merged.startedBy === existing.startedBy &&
          merged.endedAt === existing.endedAt
        ) {
          return s;
        }
        next = list.map((h) => (h.id === incoming.id ? merged : h));
      } else {
        next = [
          ...list,
          {
            id: incoming.id,
            ts: incoming.ts ?? incoming.endedAt ?? Date.now(),
            startedBy: incoming.startedBy || "",
            ...(incoming.endedAt != null ? { endedAt: incoming.endedAt } : {}),
          },
        ];
      }
      next.sort((a, b) => b.ts - a.ts);
      return { history: { ...s.history, [roomId]: next } };
    }),
  setSummary: (roomId, sessionId, text, ts, partiel = false) =>
    set((s) => {
      const room = s.summaries[roomId] || {};
      const existing = room[sessionId];
      // A session can be re-summarized — keep the most recent posting, but a
      // complete one always wins over a partial one.
      if (existing && (existing.partiel ?? false) === partiel ? existing.ts >= ts : existing && partiel) return s;
      return {
        summaries: {
          ...s.summaries,
          [roomId]: { ...room, [sessionId]: { text, ts, ...(partiel ? { partiel } : {}) } },
        },
      };
    }),
  setArmedPeers: (peers) => set({ armedPeers: peers }),
}));
