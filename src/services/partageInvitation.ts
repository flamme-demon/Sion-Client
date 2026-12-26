import { lienEspace } from "./espacesService";

export type ResultatPartage = "partage" | "copie" | "annule";

declare global {
  interface Window {
    __SION_PARTAGE__?: {
      partagerLien: (titre: string, lien: string) => boolean;
      /** Next base64 piece of a received file, empty at the end (partageRecu.ts). */
      lireRecu?: (id: number) => string;
      oublierRecu?: () => void;
    };
  }
}

/** Called directly from the click to keep the activation of the system share. */
export async function partagerInvitation(espace: string, titre: string, mobile: boolean): Promise<ResultatPartage> {
  const url = lienEspace(espace);
  if (window.__SION_PARTAGE__?.partagerLien(titre, url)) return "partage";
  if (mobile && navigator.share) {
    try {
      await navigator.share({ title: titre, url });
      return "partage";
    } catch (erreur) {
      if (erreur && typeof erreur === "object" && "name" in erreur && erreur.name === "AbortError") return "annule";
      throw erreur;
    }
  }
  await navigator.clipboard.writeText(url);
  return "copie";
}
