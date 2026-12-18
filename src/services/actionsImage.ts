/**
 * « Copier l'image » et « Enregistrer l'image » pour les images du fil (menu
 * du clic droit, visionneuse).
 */
import { useAppStore } from "../stores/useAppStore";
import { downloadFileToDownloads } from "../utils/openExternal";

/** Enregistre l'image dans Téléchargements, comme le bouton des fichiers. */
export async function enregistrerImage(url: string, nom: string): Promise<void> {
  const chemin = await downloadFileToDownloads(url, nom);
  if (chemin) {
    useAppStore.getState().markAsDownloaded(url);
    useAppStore.getState().showDownloadNotification(nom, chemin);
  }
}
