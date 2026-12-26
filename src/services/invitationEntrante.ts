/**
 * Links received from Android. Invitations to create an account: link of the
 * Sion page opened by App Links (`https://join.sionchat.fr/inscription#…`),
 * `sion:inscription?…` link, or QR code scanned on the sign-up screen. Return
 * from the browser after signing in or creating an account on the page of the
 * server (`fr.sionchat.join.sion:/retour?…`).
 *
 * MainActivity replays the link through `window.__SION_LIEN__` once the page is
 * ready. The link is read by the Rust core (`lire_invitation`, same rule as on
 * the computer); it is never written to disk or to a log: the token it carries
 * creates an account.
 */
import { create } from "zustand";
import { lireInvitation, retourNavigateur, type Invitation } from "./matrixCore";
import { lienEspace, rejoindreEspace } from "./espacesService";
import { useEspacesStore } from "../stores/useEspacesStore";
import { useMatrixStore } from "../stores/useMatrixStore";

interface InvitationState {
  /** Invitation to open in the sign-up screen. */
  invitation: Invitation | null;
  /** Server of an invitation received while a session is open. */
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

/**
 * Reads a text (link, QR code): the invitation, or `null` when it is not one.
 */
export async function lireTexteInvitation(texte: string): Promise<Invitation | null> {
  try {
    return await lireInvitation(texte);
  } catch {
    return null;
  }
}

/**
 * Scheme returned by the browser (`sion-matrix/src/entree.rs`,
 * `AndroidManifest.xml`).
 */
const SCHEMA_RETOUR = "fr.sionchat.join.sion:";

/** Entry point of MainActivity. `connecte`: a session is open. */
export function installerLiensEntrants(connecte: () => boolean): () => void {
  const fenetre = window as unknown as Record<string, unknown>;
  fenetre.__SION_LIEN__ = (texte: string) => {
    if (texte.startsWith(SCHEMA_RETOUR)) {
      // The code it carries opens a session: never logged.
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

/**
 * Account created with an invitation that leads to a space of its server: the
 * space is kept (never the token) and opened once the account is approved.
 */
export function retenirEspaceInvitation(invitation: Invitation | null, utilisateur: string | undefined): void {
  if (!invitation?.espace || !utilisateur) return;
  if (utilisateur.slice(utilisateur.indexOf(":") + 1) !== invitation.serveur) return;
  localStorage.setItem(CLE_ESPACE, JSON.stringify({ espace: invitation.espace, utilisateur }));
  console.info("[Sion][lien] espace de l'invitation gardé jusqu'à la validation du compte");
}

/** Account approved: joins (or opens) the space of its invitation, once. */
export async function ouvrirEspaceInvitation(utilisateur: string): Promise<void> {
  let garde: { espace?: unknown; utilisateur?: unknown } | null = null;
  try {
    garde = JSON.parse(localStorage.getItem(CLE_ESPACE) ?? "null");
  } catch { /* unreadable: forgotten */ }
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
    // A v12 ID ("!…" without ":") has no server to suggest.
    const domaine = espace.includes(":") ? espace.slice(espace.indexOf(":") + 1) : serveur;
    await rejoindreEspace(lienEspace(espace, [...new Set([domaine, serveur])]));
    console.info("[Sion][lien] espace de l'invitation rejoint");
  } catch (e) {
    console.warn("[Sion][lien] espace de l'invitation non rejoint :", e instanceof Error ? e.message : e);
  }
}
