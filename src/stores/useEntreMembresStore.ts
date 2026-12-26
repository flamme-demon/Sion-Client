/**
 * Between members: who is typing, "seen by", ignored users. Apart from
 * `useMatrixStore`: a read receipt or a keystroke arrives every few seconds,
 * and must not redraw the thread.
 */
import { create } from "zustand";
import type { Frappe, LecturesSalon, Personne } from "../services/matrixCore";

interface EntreMembresState {
  /** Room → who is typing there (except oneself and the ignored users). */
  frappes: Record<string, Personne[]>;
  /** Room → message (`eventId`) → members whose reading stops there. */
  lectures: Record<string, Record<string, Personne[]>>;
  /** Ignored users (`m.ignored_user_list`). */
  ignores: string[];
  definirFrappe: (f: Frappe) => void;
  definirLectures: (l: LecturesSalon) => void;
  definirIgnores: (liste: string[]) => void;
  vider: () => void;
}

/**
 * Keeps the unchanged arrays (same content): a message whose readers have not
 * moved is not redrawn.
 */
export function fusionnerLectures(
  avant: Record<string, Personne[]> | undefined,
  apres: Record<string, Personne[]>,
): Record<string, Personne[]> {
  if (!avant) return apres;
  const fusion: Record<string, Personne[]> = {};
  let identique = Object.keys(avant).length === Object.keys(apres).length;
  for (const [ev, lecteurs] of Object.entries(apres)) {
    const ancien = avant[ev];
    const garde = ancien && JSON.stringify(ancien) === JSON.stringify(lecteurs) ? ancien : lecteurs;
    if (garde !== ancien) identique = false;
    fusion[ev] = garde;
  }
  return identique ? avant : fusion;
}

export const useEntreMembresStore = create<EntreMembresState>((set) => ({
  frappes: {},
  lectures: {},
  ignores: [],
  definirFrappe: (f) =>
    set((s) => {
      const avant = s.frappes[f.salon] ?? [];
      if (JSON.stringify(avant) === JSON.stringify(f.personnes)) return s;
      return { frappes: { ...s.frappes, [f.salon]: f.personnes } };
    }),
  definirLectures: (l) =>
    set((s) => {
      const avant = s.lectures[l.salon];
      const fusion = fusionnerLectures(avant, l.lectures);
      return fusion === avant ? s : { lectures: { ...s.lectures, [l.salon]: fusion } };
    }),
  definirIgnores: (liste) => set({ ignores: [...liste].sort() }),
  vider: () => set({ frappes: {}, lectures: {}, ignores: [] }),
}));

/** Reads the list of the ignored users from the server. */
export async function rafraichirIgnores(): Promise<void> {
  const core = await import("../services/matrixCore");
  useEntreMembresStore.getState().definirIgnores(await core.ignores());
}
