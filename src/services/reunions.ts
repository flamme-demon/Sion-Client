/**
 * Réunions transcrites, en lecture seule. Sion sur ordinateur transcrit et
 * résume ; chaque réunion vit dans un salon privé que le compte a rejoint, avec
 * ses phrases, son début, sa fin et ses résumés. Le téléphone les relit.
 */
import { historiqueFiltre } from "./matrixCore";
import { segmentTranscrit, traiterEvenementSion, type ContexteSion } from "./evenementsSion";
import { useTranscriptStore } from "../stores/useTranscriptStore";

const TYPES = ["com.sion.transcript", "com.sion.transcript.session", "com.sion.transcript.summary"];
/** Ni début, ni fin, ni résumé ne regardent qui les envoie. */
const SANS_CONTEXTE: ContexteSion = { moi: () => null, niveau: () => 0, nom: () => undefined };
const enCours = new Map<string, Promise<void>>();

/** Relit une réunion dans le magasin ; sans effet si elle est déjà en route. */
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
