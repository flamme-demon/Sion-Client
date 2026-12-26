import type { Channel } from "../types/matrix";
import { salonsDansEspace } from "./espaces";

export interface EspaceVocalConserve { vocal: string; espace: Channel }

/**
 * The navigation stays free during a call. The boards follow the space of the
 * voice room, so that the library played to the peers does not change.
 */
export function contexteBibliotheque(channels: Channel[], espaceConsulte: string | null,
  vocal: string | null, hierarchies: Record<string, string[]> = {}, conserve?: EspaceVocalConserve | null) {
  if (!vocal) return { espaceId: espaceConsulte, vocalId: null, indisponible: false };
  if (conserve?.vocal === vocal && !channels.some((c) => c.id === conserve.espace.id)) {
    channels = [...channels, conserve.espace];
  }
  const salon = channels.find((c) => c.id === vocal && c.membership !== "invite");
  // Wait for the synchronisation rather than choosing the library of another
  // team (or that of the server) for a voice room still unknown.
  if (!salon || salon.isDM) return { espaceId: null, vocalId: vocal, indisponible: true };
  const parents = channels.filter((c) => c.isSpace && c.membership !== "invite"
    && salonsDansEspace(channels, c.id, hierarchies).some((s) => s.id === vocal));
  // Prefer a space with a library, then a direct parent. Multiple links stay
  // stable even when navigating in another space.
  const score = (c: Channel) => (c.boardRoomId ? 0 : 2) + (c.spaceChildren?.includes(vocal) ? 0 : 1);
  parents.sort((a, b) => score(a) - score(b) || a.id.localeCompare(b.id));
  return { espaceId: parents[0]?.id ?? null, vocalId: vocal, indisponible: false };
}
