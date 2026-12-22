/**
 * Accueil d'un compte neuf (clé de récupération, profil, premier espace).
 *
 * L'étape est gardée : un compte validé plus tard, ou Sion fermé en route, le
 * reprend là où il en était. Sans elle, l'accueil reviendrait à la clé et en
 * proposerait une nouvelle, qui annulerait celle déjà mise de côté.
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
  } catch { /* illisible : pas d'accueil en cours */ }
  return { utilisateur: null, etape: 0 };
}

function garder(utilisateur: string | null, etape: EtapeBienvenue) {
  try {
    if (utilisateur) localStorage.setItem(CLE, JSON.stringify({ utilisateur, etape }));
    else localStorage.removeItem(CLE);
  } catch { /* stockage indisponible : l'accueil vaut pour cette ouverture */ }
}

export const useBienvenueStore = create<EtatBienvenue>((set, get) => ({
  ...lire(),
  commencer: (utilisateur) => { garder(utilisateur, 0); set({ utilisateur, etape: 0 }); },
  aller: (etape) => { garder(get().utilisateur, etape); set({ etape }); },
  finir: () => { garder(null, 0); set({ utilisateur: null, etape: 0 }); },
}));
