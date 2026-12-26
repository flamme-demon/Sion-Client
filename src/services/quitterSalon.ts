import type { Channel } from "../types/matrix";
import { useAppStore } from "../stores/useAppStore";
import { useMatrixStore } from "../stores/useMatrixStore";
import { useSettingsStore } from "../stores/useSettingsStore";
import { useEspacesStore } from "../stores/useEspacesStore";
import { salonsDansEspace } from "../utils/espaces";
import { leaveRoom } from "./matrixService";

/**
 * Voluntary departure: Matrix decides on the rights, the local list follows the
 * success.
 */
export async function quitterSalon(salon: Channel) {
  const utilisateur = useMatrixStore.getState().currentUserId;
  const espaces = useEspacesStore.getState();
  espaces.initialiser(utilisateur);
  const dejaQuitte = useEspacesStore.getState().salonsQuittes.includes(salon.id);
  // Before /leave: a Matrix update may arrive before its answer.
  if (!salon.isDM) espaces.marquerSalonQuitte(salon.id);
  try {
    await leaveRoom(salon.id);
  } catch (erreur) {
    if (!dejaQuitte && useEspacesStore.getState().utilisateur === utilisateur) espaces.oublierSalonQuitte(salon.id);
    throw erreur;
  }
  if (useMatrixStore.getState().currentUserId !== utilisateur) return;

  const restants = useMatrixStore.getState().channels.filter((c) => c.id !== salon.id);
  useMatrixStore.getState().setChannels(restants);
  const app = useAppStore.getState();
  if (app.pendingAutoJoinVoice === salon.id) app.setPendingAutoJoinVoice(null);
  if (app.activeChannel === salon.id) {
    const visibles = useSettingsStore.getState().sidebarView === "dm"
      ? restants.filter((c) => c.isDM && !c.isSpace && !c.isSoundboard)
      : salonsDansEspace(restants, useEspacesStore.getState().espaceActif, useEspacesStore.getState().hierarchies);
    const prochain = visibles.find((c) => !c.hasVoice) ?? visibles[0];
    app.setActiveChannel(prochain?.id ?? "", prochain?.hasVoice ?? false);
  }
}
