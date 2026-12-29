/**
 * Listening volume of each person in a voice room, set for the user only (menu
 * of the participant): muted, or from 0 to 200 %. Kept in the settings and by
 * the voice engine, which applies it to all the tracks of the person, including
 * their other devices and the next calls.
 */
import { invoke } from "@tauri-apps/api/core";
import { useSettingsStore, type ReglageEcoute } from "../stores/useSettingsStore";

/** Volume sent to the engine: 0 when the person is muted. */
export function volumeEffectif(reglage: ReglageEcoute | undefined): number {
  if (!reglage) return 1;
  return reglage.coupe ? 0 : Math.min(2, Math.max(0, reglage.volume));
}

export async function appliquerVolume(utilisateur: string, reglage: ReglageEcoute | undefined): Promise<void> {
  try {
    await invoke("voice_native_set_participant_volume", { utilisateur, volume: volumeEffectif(reglage) });
  } catch (e) {
    console.warn("[Sion][voix] volume non appliqué :", utilisateur, e);
  }
}

/**
 * At startup: the engine only keeps the settings for the life of the process,
 * the settings of Sion keep them from one start to the next.
 */
export function appliquerTousLesVolumes(): void {
  const volumes = useSettingsStore.getState().volumesParticipants;
  for (const [utilisateur, reglage] of Object.entries(volumes)) void appliquerVolume(utilisateur, reglage);
}
