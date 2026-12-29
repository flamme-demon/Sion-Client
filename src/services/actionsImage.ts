/**
 * "Copy the picture" and "Save the picture" for the pictures of the thread
 * (menu, viewer).
 */
import { useAppStore } from "../stores/useAppStore";
import { downloadFileToDownloads } from "../utils/openExternal";

/** Saves the picture in Downloads, like the button of the files. */
export async function enregistrerImage(url: string, nom: string): Promise<void> {
  const chemin = await downloadFileToDownloads(url, nom);
  if (chemin) {
    useAppStore.getState().markAsDownloaded(url);
    useAppStore.getState().showDownloadNotification(nom, chemin);
  }
}
