/**
 * Fichiers et texte reçus du menu « Partager » d'Android (PartageRecu.kt).
 * MainActivity les annonce par `window.__SION_PARTAGE_RECU__` ; l'utilisateur
 * choisit le salon (ChoixSalonPartage), puis ils rejoignent la zone de saisie :
 * rien ne part sans qu'il appuie sur Envoyer.
 */
import { create } from "zustand";
import { useAppStore } from "../stores/useAppStore";
import { useMatrixStore } from "../stores/useMatrixStore";
import type { Channel } from "../types/matrix";
import { canSendMessage, getMaxUploadSize } from "./matrixService";

export interface FichierRecu {
  id: number;
  nom: string;
  type: string;
  /** Octets ; -1 si l'application d'origine ne le dit pas. */
  taille: number;
}

export interface PartageRecu {
  fichiers: FichierRecu[];
  texte: string;
  /** Fichiers que Sion n'a pas pu prendre. */
  ignores: number;
}

interface EtatPartage {
  partage: PartageRecu | null;
  recevoir: (partage: PartageRecu) => void;
  oublier: () => void;
}

export const usePartageRecuStore = create<EtatPartage>((set) => ({
  partage: null,
  recevoir: (partage) => set({ partage }),
  // Ferme aussi les fichiers restés ouverts côté Android.
  oublier: () => { window.__SION_PARTAGE__?.oublierRecu?.(); set({ partage: null }); },
}));

/** Point d'entrée de MainActivity. Un partage reçu sans session attend la
 *  connexion : le choix du salon ne s'affiche que dans l'application. */
export function installerPartagesRecus(): () => void {
  const fenetre = window as unknown as Record<string, unknown>;
  fenetre.__SION_PARTAGE_RECU__ = (json: string) => {
    usePartageRecuStore.getState().recevoir(JSON.parse(json) as PartageRecu);
  };
  return () => { delete fenetre.__SION_PARTAGE_RECU__; };
}

export interface SalonProposable {
  salon: Channel;
  /** Espaces qui le contiennent. */
  espaces: string[];
}

/** Salons où écrire, le plus récemment actif d'abord. */
export function salonsProposables(salons: Channel[], quittes: string[], recherche = ""): SalonProposable[] {
  const espaces = salons.filter((s) => s.isSpace);
  const terme = recherche.trim().toLocaleLowerCase();
  return salons
    .filter((s) => !s.isSpace && !s.isSoundboard && !s.isTranscript && s.membership !== "invite"
      && !quittes.includes(s.id) && canSendMessage(s.id))
    .map((salon) => ({
      salon,
      espaces: salon.isDM ? [] : espaces.filter((e) => e.spaceChildren?.includes(salon.id)).map((e) => e.name),
    }))
    .filter(({ salon, espaces: noms }) => [salon.name, ...noms].join(" ").toLocaleLowerCase().includes(terme))
    .sort((a, b) => b.salon.lastActivity - a.salon.lastActivity);
}

function octets(base64: string): Uint8Array<ArrayBuffer> {
  const brut = atob(base64);
  const resultat = new Uint8Array(brut.length);
  for (let i = 0; i < brut.length; i++) resultat[i] = brut.charCodeAt(i);
  return resultat;
}

/** Lit un fichier reçu, morceau par morceau ; l'écran reste vivant entre deux. */
export async function lireFichierRecu(fichier: FichierRecu): Promise<File> {
  const lire = window.__SION_PARTAGE__?.lireRecu;
  if (!lire) throw new Error("pont de partage absent");
  const morceaux: Blob[] = [];
  for (;;) {
    // Méthode d'un pont Android : elle s'appelle sur son objet.
    const base64 = window.__SION_PARTAGE__!.lireRecu!(fichier.id);
    if (!base64) break;
    morceaux.push(new Blob([octets(base64)]));
    await new Promise((suite) => setTimeout(suite));
  }
  return new File(morceaux, fichier.nom, { type: fichier.type });
}

/** Ouvre le salon et met le partage dans sa zone de saisie. Rend les noms des
 *  fichiers restés de côté : trop lourds, ou devenus illisibles. */
export async function deposerPartage(partage: PartageRecu, salon: Channel): Promise<{ tropLourds: string[]; illisibles: string[] }> {
  const app = useAppStore.getState();
  app.setActiveChannel(salon.id, salon.hasVoice);
  void useMatrixStore.getState().loadRoomHistory(salon.id);
  if (partage.texte) app.setTexteRecu(partage.texte);
  const limite = await getMaxUploadSize().catch(() => Infinity);
  const tropLourds: string[] = [];
  const illisibles: string[] = [];
  for (const fichier of partage.fichiers) {
    // Avant la lecture : une vidéo refusée ne passe pas par la mémoire.
    if (fichier.taille > limite) { tropLourds.push(fichier.nom); continue; }
    try {
      const lu = await lireFichierRecu(fichier);
      if (lu.size > limite) tropLourds.push(fichier.nom);
      else await app.addPendingFile(lu);
    } catch (e) {
      console.warn("[Sion][partage] fichier non lu :", e instanceof Error ? e.message : e);
      illisibles.push(fichier.nom);
    }
  }
  return { tropLourds, illisibles };
}
