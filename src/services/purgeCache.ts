import { invoke } from "@tauri-apps/api/core";
import { definirLecteurActif } from "./lecteurActif";

/**
 * Only erases data that can be generated again. The session, the preferences
 * and the encryption stores stay intact.
 */
export async function purgerCachesApplication(): Promise<void> {
  definirLecteurActif(null);
  if ("__TAURI_INTERNALS__" in window) {
    await invoke("purger_caches_medias");
  }
  // Left behind by the JavaScript Matrix engine (before 3.0); nothing writes it any more.
  try { indexedDB.deleteDatabase("sion-message-cache"); } catch { /* IndexedDB unavailable */ }
}
