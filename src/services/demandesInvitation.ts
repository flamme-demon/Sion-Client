/**
 * Demandes d'invitation (sion-matrix › demandes) : un membre demande un lien
 * aux admins du serveur depuis la fenêtre d'un espace ; un admin crée le lien
 * (ou refuse) depuis Administration. Même fonctionnement que l'ordinateur
 * (sion-gpui/src/ui/admin_menu/asks.rs).
 */
import { create } from "zustand";
import { demandesInvitation, type DemandeInvitation } from "./matrixCore";

interface EtatDemandes {
  demandes: DemandeInvitation[] | null;
  contacts: string[];
  chargement: boolean;
  erreur: string | null;
  /** Réponses déjà vues que « Nouvelle demande » a écartées (session). */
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

/** Ma dernière demande pour cet espace (les plus récentes d'abord). */
export function maDemande(demandes: DemandeInvitation[], moi: string, espace: string): DemandeInvitation | undefined {
  return demandes.find((d) => d.auteur === moi && d.espace === espace);
}

/** Lien encore valable d'une demande traitée. */
export function lienPret(demande: DemandeInvitation, maintenant: number): { lien: string; expire?: number } | null {
  const lien = demande.reponse?.lien;
  if (!lien) return null;
  const expire = demande.reponse?.expire;
  if (expire !== undefined && expire <= maintenant) return null;
  return { lien, expire };
}

/** Partie locale d'un identifiant (`@paul:serveur` → `paul`). */
export function nomLocal(id: string): string {
  return id.replace(/^@/, "").split(":")[0] || id;
}
