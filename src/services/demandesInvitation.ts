/**
 * Invitation requests (sion-matrix › demandes): a member asks the admins of the
 * server for a link from the window of a space; an admin creates the link (or
 * refuses) from Administration. Same behaviour as on the computer
 * (sion-gpui/src/ui/admin_menu/asks.rs).
 */
import { create } from "zustand";
import { demandesInvitation, type DemandeInvitation } from "./matrixCore";

interface EtatDemandes {
  demandes: DemandeInvitation[] | null;
  contacts: string[];
  chargement: boolean;
  erreur: string | null;
  /** Answers already seen that "New request" dismissed (session). */
  ecartees: string[];
  charger: () => Promise<void>;
  ecarter: (ids: string[]) => void;
}

export const useDemandesStore = create<EtatDemandes>((set, get) => ({
  demandes: null,
  contacts: [],
  chargement: false,
  erreur: null,
  ecartees: [],
  charger: async () => {
    if (get().chargement) return;
    set({ chargement: true, erreur: null });
    try {
      const { requests, contacts } = await demandesInvitation();
      set({ demandes: requests, contacts, chargement: false });
    } catch (e) {
      set({ erreur: e instanceof Error ? e.message : String(e), chargement: false });
    }
  },
  ecarter: (ids) => set((etat) => ({ ecartees: [...new Set([...etat.ecartees, ...ids])] })),
}));

/** The user's last request for this space (newest first). */
export function maDemande(demandes: DemandeInvitation[], moi: string, espace: string): DemandeInvitation | undefined {
  return demandes.find((d) => d.auteur === moi && d.espace === espace);
}

/** Still valid link of a handled request. */
export function lienPret(demande: DemandeInvitation, maintenant: number): { lien: string; expire?: number } | null {
  const lien = demande.reponse?.lien;
  if (!lien) return null;
  const expire = demande.reponse?.expire;
  if (expire !== undefined && expire <= maintenant) return null;
  return { lien, expire };
}

/** Local part of an identifier (`@paul:server` → `paul`). */
export function nomLocal(id: string): string {
  return id.replace(/^@/, "").split(":")[0] || id;
}
