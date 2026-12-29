// A single video plays at a time.
//
// This registry lets each card know whether it is still its turn.
import { useSyncExternalStore } from "react";

let actif: string | null = null;
const abonnes = new Set<() => void>();

function prevenir() {
  for (const f of abonnes) f();
}

/** Designates the video being played, or `null` for none. */
export function definirLecteurActif(id: string | null) {
  if (actif === id) return;
  actif = id;
  prevenir();
}

/**
 * Frees the place, but only when this video holds it: a card unmounted after
 * another took over must not stop the new one.
 */
export function libererLecteurActif(id: string) {
  if (actif === id) definirLecteurActif(null);
}

function sabonner(f: () => void) {
  abonnes.add(f);
  return () => {
    abonnes.delete(f);
  };
}

/** True as long as this video is the one playing. */
export function useEstLecteurActif(id: string): boolean {
  return useSyncExternalStore(
    sabonner,
    () => actif === id,
    () => false,
  );
}
