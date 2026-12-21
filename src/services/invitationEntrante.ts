/**
 * Liens reçus par Android. Invitations à créer un compte : lien de la page
 * Sion ouvert par App Links (`https://join.sionchat.fr/inscription#…`), lien
 * `sion:inscription?…`, ou QR code scanné sur l'écran d'inscription. Retour du
 * navigateur après une connexion ou un compte créé sur la page du serveur
 * (`fr.sionchat.join.sion:/retour?…`).
 *
 * MainActivity rejoue le lien par `window.__SION_LIEN__` une fois la page
 * prête. Le lien est lu par le cœur Rust (`lire_invitation`, même règle que
 * l'ordinateur) ; il n'est jamais écrit sur disque ni dans un journal : le
 * token qu'il porte crée un compte.
 */
import { create } from "zustand";
import { lireInvitation, retourNavigateur, type Invitation } from "./matrixCore";
import { moteurRust } from "./moteur";
import { lienEspace, rejoindreEspace } from "./espacesService";
import { useEspacesStore } from "../stores/useEspacesStore";
import { useMatrixStore } from "../stores/useMatrixStore";

interface InvitationState {
  /** Invitation à ouvrir dans l'écran d'inscription. */
  invitation: Invitation | null;
  /** Serveur d'une invitation reçue alors qu'une session est ouverte. */
  dejaConnecte: string | null;
  recevoir: (invitation: Invitation, connecte: boolean) => void;
  oublier: () => void;
}

export const useInvitationStore = create<InvitationState>((set) => ({
  invitation: null,
  dejaConnecte: null,
  recevoir: (invitation, connecte) =>
    set(connecte ? { dejaConnecte: invitation.serveur } : { invitation, dejaConnecte: null }),
  oublier: () => set({ invitation: null, dejaConnecte: null }),
}));

/** Lit un texte (lien, QR) : l'invitation, ou `null` si ce n'en est pas une. */
export async function lireTexteInvitation(texte: string): Promise<Invitation | null> {
  if (!moteurRust()) return null;
  try {
    return await lireInvitation(texte);
  } catch {
    return null;
  }
}

/** Schéma rendu par le navigateur (`sion-matrix/src/entree.rs`,
 *  `AndroidManifest.xml`). */
const SCHEMA_RETOUR = "fr.sionchat.join.sion:";

/** Point d'entrée de MainActivity. `connecte` : une session est ouverte. */
export function installerLiensEntrants(connecte: () => boolean): () => void {
  const fenetre = window as unknown as Record<string, unknown>;
  fenetre.__SION_LIEN__ = (texte: string) => {
    if (texte.startsWith(SCHEMA_RETOUR)) {
      // Le code qu'il porte ouvre une session : jamais journalisé.
      void retourNavigateur(texte)
        .then((attendu) => console.info(`[Sion][lien] retour du navigateur${attendu ? "" : " que rien n'attendait"}`))
        .catch((e) => console.warn("[Sion][lien] retour du navigateur refusé :", e));
      return;
    }
    void lireTexteInvitation(texte).then((invitation) => {
      if (!invitation) {
        console.warn("[Sion][lien] lien ignoré : ce n'est pas une invitation à créer un compte");
        return;
      }
      console.info(`[Sion][lien] invitation pour ${invitation.serveur}`);
      useInvitationStore.getState().recevoir(invitation, connecte());
    });
  };
  return () => {
    delete fenetre.__SION_LIEN__;
  };
}

const CLE_ESPACE = "sion_espace_invitation";

/** Compte créé avec une invitation qui mène à un espace de son serveur :
 *  l'espace est gardé (jamais le token) et ouvert une fois le compte validé. */
export function retenirEspaceInvitation(invitation: Invitation | null, utilisateur: string | undefined): void {
  if (!invitation?.espace || !utilisateur) return;
  if (utilisateur.slice(utilisateur.indexOf(":") + 1) !== invitation.serveur) return;
  localStorage.setItem(CLE_ESPACE, JSON.stringify({ espace: invitation.espace, utilisateur }));
  console.info("[Sion][lien] espace de l'invitation gardé jusqu'à la validation du compte");
}

/** Compte validé : rejoint (ou ouvre) l'espace de son invitation, une fois. */
export async function ouvrirEspaceInvitation(utilisateur: string): Promise<void> {
  let garde: { espace?: unknown; utilisateur?: unknown } | null = null;
  try {
    garde = JSON.parse(localStorage.getItem(CLE_ESPACE) ?? "null");
  } catch { /* illisible : oublié */ }
  if (!garde) return;
  localStorage.removeItem(CLE_ESPACE);
  if (garde.utilisateur !== utilisateur || typeof garde.espace !== "string") return;
  const espace = garde.espace;
  const membre = useMatrixStore.getState().channels.some((c) => c.id === espace && c.isSpace && c.membership === "join");
  if (membre) {
    useEspacesStore.getState().choisir(espace);
    return;
  }
  const serveur = utilisateur.slice(utilisateur.indexOf(":") + 1);
  try {
    // Un ID v12 (« !… » sans « : ») n'a pas de serveur à proposer.
    const domaine = espace.includes(":") ? espace.slice(espace.indexOf(":") + 1) : serveur;
    await rejoindreEspace(lienEspace(espace, [...new Set([domaine, serveur])]));
    console.info("[Sion][lien] espace de l'invitation rejoint");
  } catch (e) {
    console.warn("[Sion][lien] espace de l'invitation non rejoint :", e instanceof Error ? e.message : e);
  }
}
