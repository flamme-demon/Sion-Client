/**
 * Welcome of a new account (recovery key, profile, first space).
 *
 * The step is kept: an account approved later, or Sion closed on the way,
 * resumes where it stopped. Without it, the welcome would go back to the key
 * and offer a new one, which would cancel the one already put aside.
 */
import { create } from "zustand";

export type EtapeBienvenue = 0 | 1 | 2;
const CLE = "sion_bienvenue";

interface EtatBienvenue {
  utilisateur: string | null;
  etape: EtapeBienvenue;
  commencer: (utilisateur: string) => void;
  aller: (etape: EtapeBienvenue) => void;
  finir: () => void;
}

function lire(): { utilisateur: string | null; etape: EtapeBienvenue } {
  try {
    const garde = JSON.parse(localStorage.getItem(CLE) ?? "null") as { utilisateur?: unknown; etape?: unknown } | null;
    if (typeof garde?.utilisateur === "string") {
      return { utilisateur: garde.utilisateur, etape: garde.etape === 1 || garde.etape === 2 ? garde.etape : 0 };
    }
  } catch { /* unreadable: no welcome in progress */ }
  return { utilisateur: null, etape: 0 };
}

function garder(utilisateur: string | null, etape: EtapeBienvenue) {
  try {
    if (utilisateur) localStorage.setItem(CLE, JSON.stringify({ utilisateur, etape }));
    else localStorage.removeItem(CLE);
  } catch { /* storage not available: the welcome holds for this opening */ }
}

export const useBienvenueStore = create<EtatBienvenue>((set, get) => ({
  ...lire(),
  commencer: (utilisateur) => { garder(utilisateur, 0); set({ utilisateur, etape: 0 }); },
  aller: (etape) => { garder(get().utilisateur, etape); set({ etape }); },
  finir: () => { garder(null, 0); set({ utilisateur: null, etape: 0 }); },
}));
