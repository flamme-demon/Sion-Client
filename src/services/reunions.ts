/**
 * Transcribed meetings, read only. Sion on a computer transcribes and
 * summarises; each meeting lives in a private room the account has joined, with
 * its sentences, its start, its end and its summaries. The phone reads them.
 */
import { historiqueFiltre } from "./matrixCore";
import { segmentTranscrit, traiterEvenementSion, type ContexteSion } from "./evenementsSion";
import { useTranscriptStore } from "../stores/useTranscriptStore";

const TYPES = ["com.sion.transcript", "com.sion.transcript.session", "com.sion.transcript.summary"];
/** Neither the start, nor the end, nor the summary look at who sends them. */
const SANS_CONTEXTE: ContexteSion = { moi: () => null, niveau: () => 0, nom: () => undefined };
const enCours = new Map<string, Promise<void>>();

/**
 * Reads a meeting into the store; does nothing when it is already under way.
 */
export function chargerReunion(salon: string): Promise<void> {
  const deja = enCours.get(salon);
  if (deja) return deja;
  const lecture = (async () => {
    const evenements = (await historiqueFiltre(salon, TYPES)).map((e) => ({ ...e, id: e.eventId }));
    useTranscriptStore.getState().ajouterEntrees(salon, evenements
      .filter((e) => e.type === "com.sion.transcript").flatMap((e) => segmentTranscrit(e) ?? []));
    for (const e of evenements) if (e.type !== "com.sion.transcript") await traiterEvenementSion(e, SANS_CONTEXTE);
  })().finally(() => enCours.delete(salon));
  enCours.set(salon, lecture);
  return lecture;
}
