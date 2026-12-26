/**
 * Small synchronous readings about a room, from the cache (`cacheRust`),
 * refreshed in the background.
 */
import * as cacheRust from "./cacheRust";
import { useMatrixStore } from "../stores/useMatrixStore";

/** Join rule ("public", "invite"…). */
export function regleAcces(salon: string): string | undefined {
  return cacheRust.detailsSalon(salon)?.regleAcces ?? undefined;
}

/** Identifier of the connected user. */
export function monId(): string {
  return useMatrixStore.getState().currentUserId ?? "";
}

/** Is the user a (joined) member of the room? */
export function estMembre(salon: string, utilisateur: string): boolean {
  return cacheRust.detailsSalon(salon)?.membres.some((m) => m.userId === utilisateur) ?? false;
}
