/**
 * Files and text received from the "Share" menu of Android (PartageRecu.kt).
 * MainActivity announces them through `window.__SION_PARTAGE_RECU__`; the user
 * chooses the room (ChoixSalonPartage), then they go to the input area: nothing
 * is sent until Send is pressed.
 */
import { create } from "zustand";
import { useAppStore } from "../stores/useAppStore";
import { useMatrixStore } from "../stores/useMatrixStore";
import type { Channel } from "../types/matrix";
import { canSendMessage, getMaxUploadSize } from "./matrixService";

interface FichierRecu {
  id: number;
  nom: string;
  type: string;
  /** Bytes; -1 when the original application does not say. */
  taille: number;
}

export interface PartageRecu {
  fichiers: FichierRecu[];
  texte: string;
  /** Files Sion could not take. */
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
  // Also closes the files left open on the Android side.
  oublier: () => { window.__SION_PARTAGE__?.oublierRecu?.(); set({ partage: null }); },
}));

/**
 * Entry point of MainActivity. A share received without a session waits for the
 * sign-in: the choice of the room only appears inside the application.
 */
export function installerPartagesRecus(): () => void {
  const fenetre = window as unknown as Record<string, unknown>;
  fenetre.__SION_PARTAGE_RECU__ = (json: string) => {
    usePartageRecuStore.getState().recevoir(JSON.parse(json) as PartageRecu);
  };
  return () => { delete fenetre.__SION_PARTAGE_RECU__; };
}

export interface SalonProposable {
  salon: Channel;
  /** Spaces that contain it. */
  espaces: string[];
}

/** Rooms where one can write, most recently active first. */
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

/** Reads a received file piece by piece; the screen stays alive in between. */
async function lireFichierRecu(fichier: FichierRecu): Promise<File> {
  const lire = window.__SION_PARTAGE__?.lireRecu;
  if (!lire) throw new Error("pont de partage absent");
  const morceaux: Blob[] = [];
  for (;;) {
    // Method of an Android bridge: it must be called on its object.
    const base64 = window.__SION_PARTAGE__!.lireRecu!(fichier.id);
    if (!base64) break;
    morceaux.push(new Blob([octets(base64)]));
    await new Promise((suite) => setTimeout(suite));
  }
  return new File(morceaux, fichier.nom, { type: fichier.type });
}

/**
 * Opens the room and puts the share in its input area. Returns the names of the
 * files left aside: too large, or no longer readable.
 */
export async function deposerPartage(partage: PartageRecu, salon: Channel): Promise<{ tropLourds: string[]; illisibles: string[] }> {
  const app = useAppStore.getState();
  app.setActiveChannel(salon.id, salon.hasVoice);
  void useMatrixStore.getState().loadRoomHistory(salon.id);
  if (partage.texte) app.setTexteRecu(partage.texte);
  const limite = await getMaxUploadSize().catch(() => Infinity);
  const tropLourds: string[] = [];
  const illisibles: string[] = [];
  for (const fichier of partage.fichiers) {
    // Before reading: a refused video does not go through memory.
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
