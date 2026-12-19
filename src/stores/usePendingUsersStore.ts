import { useEspacesStore } from "./useEspacesStore";
import { create } from "zustand";
import { getMatrixClient } from "../services/matrixService";
import { checkUserSuspended } from "../services/adminService";
import { sendAdminCommand, parseUserList, findAdminRoom, compteAnnonceInscrit } from "../services/adminCommandService";
import * as cacheRust from "../services/cacheRust";
import { moteurRust } from "../services/moteur";
import { useMatrixStore } from "./useMatrixStore";

interface PendingUsersState {
  pendingCount: number;
  initialized: boolean;
  /** All known user IDs (cached from last full discovery) */
  _knownUserIds: Set<string>;
  /** Quick re-check of suspension status on already-known users. Cheap. */
  refresh: () => Promise<void>;
  /** Full re-discovery: rooms + `!admin users list-users`. Catches users
   *  who registered after the listener started and haven't joined any
   *  room yet (the typical post-registration state with
   *  `suspend_on_register=true`, where Sion auto-joins them nowhere and
   *  they'd otherwise stay invisible until the next app restart). */
  fullDiscover: () => Promise<void>;
  startListening: () => void;
  stopListening: () => void;
}

let pollingInterval: ReturnType<typeof setInterval> | null = null;
let fullDiscoverInterval: ReturnType<typeof setInterval> | null = null;
let arreterAvis: (() => void) | null = null;
let avisEnAttente: ReturnType<typeof setTimeout> | null = null;
/** Statut de suspension des comptes connus (API REST, une requête par
 *  compte) : la validation par un autre admin apparaît dans les 2 min. */
const REFRESH_INTERVAL_MS = 2 * 60 * 1000;
/** Une découverte complète passe par `!admin users list-users`, commande ET
 *  réponse postées dans le salon d'administration, pour chaque admin
 *  connecté : toutes les 5 min, ~24 messages par heure s'y entassaient
 *  (04/10). Les inscriptions arrivent par l'avis du serveur (plus bas) ;
 *  ce tour horaire ne sert que de filet si les avis sont coupés. */
const FULL_DISCOVER_INTERVAL_MS = 60 * 60 * 1000;

/** Discover all local users from rooms + SDK store */
function discoverLocalUsers(): Set<string> {
  if (moteurRust()) {
    // Membres déjà connus du cache (la découverte complète passe par
    // `list-users`, plus bas).
    const domaine = (useMatrixStore.getState().currentUserId ?? "").split(":")[1] ?? "";
    const ids = new Set<string>();
    for (const salon of cacheRust.salonsConnus()) {
      for (const m of cacheRust.detailsSalon(salon.id)?.membres ?? []) {
        if (m.userId.endsWith(`:${domaine}`) && !m.userId.includes("conduit")) ids.add(m.userId);
      }
    }
    return ids;
  }
  const client = getMatrixClient();
  if (!client) return new Set();

  const serverName = client.getDomain() || "";
  const ids = new Set<string>();

  for (const room of client.getRooms()) {
    for (const m of room.getJoinedMembers()) {
      if (m.userId.endsWith(`:${serverName}`) && !m.userId.includes("conduit")) {
        ids.add(m.userId);
      }
    }
    try {
      for (const m of room.getMembersWithMembership("invite")) {
        if (m.userId.endsWith(`:${serverName}`) && !m.userId.includes("conduit")) {
          ids.add(m.userId);
        }
      }
    } catch { /* ignore */ }
  }
  try {
    for (const u of client.getUsers()) {
      if (u.userId.endsWith(`:${serverName}`) && !u.userId.includes("conduit")) {
        ids.add(u.userId);
      }
    }
  } catch { /* ignore */ }

  return ids;
}

/** Build the list of rooms that count for "is the user integrated yet?".
 *  Mirrors the filter in `PendingUsers.handleApprove` so the validation
 *  decision and the validation action stay aligned: a user is considered
 *  integrated iff they're joined to at least one room that the approve
 *  flow would actually force-join them into. */
/** Salons d'admission : l'espace (par défaut l'espace actif) et ses salons
 *  communs, sinon les salons publics avant le premier espace. */
export function getPublicRoomIds(espaceChoisi?: string | null): string[] {
  const espace = espaceChoisi ?? useEspacesStore.getState().espaceActif;
  const channels = useMatrixStore.getState().channels;
  if (espace) {
    const ch = channels.find((c) => c.isSpace && c.id === espace);
    if (!ch || ch.membership === "invite") return [];
    const enfants = new Set(ch.spaceChildren ?? []);
    return [espace, ...new Set([...(ch.commonRoomIds ?? []), ...(ch.boardRoomId ? [ch.boardRoomId] : [])].filter((id) => enfants.has(id)))];
  }
  if (channels.some((c) => c.isSpace)) return [];
  if (moteurRust()) {
    const admin = findAdminRoom();
    return cacheRust
      .salonsConnus()
      .filter((c) => c.id !== admin && !c.isSpace && !c.isDM && cacheRust.detailsSalon(c.id)?.regleAcces === "public")
      .map((c) => c.id);
  }
  const client = getMatrixClient();
  if (!client) return [];
  const adminRoomId = findAdminRoom();
  const dmRoomIds = new Set<string>();
  try {
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const directEvent = client.getAccountData("m.direct" as any);
    const directContent = (directEvent?.getContent() || {}) as Record<string, string[]>;
    for (const ids of Object.values(directContent)) {
      for (const id of ids) dmRoomIds.add(id);
    }
  } catch { /* ignore */ }

  const result: string[] = [];
  for (const room of client.getRooms()) {
    if (room.roomId === adminRoomId) continue;
    if (dmRoomIds.has(room.roomId)) continue;
    // Defensive: untagged 1:1 rooms with no name look like DMs even when
    // m.direct is stale. Same heuristic as handleApprove.
    if (!room.name && room.getJoinedMemberCount() <= 2) continue;
    const joinRule = room.currentState
      .getStateEvents("m.room.join_rules", "")
      ?.getContent?.()?.join_rule;
    if (joinRule !== "public") continue;
    result.push(room.roomId);
  }
  return result;
}

/** True if `userId` is joined to at least one of the public rooms passed
 *  in. Pass the precomputed list from `getPublicRoomIds()` to avoid
 *  re-walking the room graph for every user during a batch check. */
export function isInAnyPublicRoom(userId: string, publicRoomIds: string[]): boolean {
  if (moteurRust()) {
    return publicRoomIds.some((id) => cacheRust.detailsSalon(id)?.membres.some((m) => m.userId === userId));
  }
  const client = getMatrixClient();
  if (!client) return false;
  for (const roomId of publicRoomIds) {
    const room = client.getRoom(roomId);
    if (room?.getMember(userId)?.membership === "join") return true;
  }
  return false;
}

/** Count users that need admin attention. A user is "pending" if either:
 *  - they're suspended (legacy registration with `suspend_on_register`), OR
 *  - they're isolated: in zero public rooms (token registration bypasses
 *    the suspend gate, so the only signal that a token-user hasn't been
 *    integrated yet is that they haven't been force-joined anywhere). */
async function countPending(userIds: Set<string>): Promise<number> {
  const publicRoomIds = getPublicRoomIds();
  let count = 0;
  for (const userId of userIds) {
    let suspended = false;
    try {
      const result = await checkUserSuspended(userId);
      // Deactivated (= refused) or deleted accounts are not pending — skip.
      if (result.deactivated) continue;
      suspended = result.suspended;
    } catch { /* ignore — fall through to isolation check */ }
    if (suspended || !isInAnyPublicRoom(userId, publicRoomIds)) count++;
  }
  return count;
}

export const usePendingUsersStore = create<PendingUsersState>((set, get) => ({
  pendingCount: 0,
  initialized: false,
  _knownUserIds: new Set(),

  refresh: async () => {
    // Check suspension for all cached known users (fast, API REST only)
    const known = get()._knownUserIds;
    if (known.size > 0) {
      const count = await countPending(known);
      set({ pendingCount: count });
    }
  },

  fullDiscover: async () => {
    const salonAdmin = findAdminRoom();
    if (salonAdmin) {
      void import("../services/pushService")
        .then(({ couperPushSalonAdmin }) => couperPushSalonAdmin(salonAdmin))
        .catch((err) => console.warn("[Sion] Salon d'administration : push non coupé :", err));
    }
    const localUsers = discoverLocalUsers();
    try {
      const response = await sendAdminCommand("!admin users list-users");
      for (const uid of parseUserList(response)) {
        localUsers.add(uid);
      }
    } catch (err) {
      // Room members remain as fallback, but users who registered without
      // joining any room are invisible without list-users — make the
      // failure diagnosable (e.g. admin bot not responding).
      console.warn("[Sion] Admin list-users failed, pending users may be incomplete:", err);
    }

    const count = await countPending(localUsers);
    set({ _knownUserIds: localUsers, pendingCount: count, initialized: true });
  },

  startListening: () => {
    if (pollingInterval) return;

    // Initial full discovery
    get().fullDiscover();

    pollingInterval = setInterval(() => get().refresh(), REFRESH_INTERVAL_MS);
    fullDiscoverInterval = setInterval(() => get().fullDiscover(), FULL_DISCOVER_INTERVAL_MS);
    // Un compte qui s'inscrit est annoncé par le serveur dans le salon
    // d'administration : découverte complète aussitôt (regroupée si
    // plusieurs avis arrivent ensemble).
    const surAvis = () => {
      if (avisEnAttente) clearTimeout(avisEnAttente);
      avisEnAttente = setTimeout(() => {
        avisEnAttente = null;
        void get().fullDiscover();
      }, 2000);
    };
    void suivreAvisInscription(surAvis).then((arreter) => {
      if (pollingInterval) arreterAvis = arreter;
      else arreter();
    });
  },

  stopListening: () => {
    if (pollingInterval) {
      clearInterval(pollingInterval);
      pollingInterval = null;
    }
    if (fullDiscoverInterval) {
      clearInterval(fullDiscoverInterval);
      fullDiscoverInterval = null;
    }
    if (avisEnAttente) {
      clearTimeout(avisEnAttente);
      avisEnAttente = null;
    }
    arreterAvis?.();
    arreterAvis = null;
  },
}));

/** Appelle `rappel` à chaque avis d'inscription posté dans le salon
 *  d'administration après le début du suivi. Rend de quoi arrêter. */
async function suivreAvisInscription(rappel: () => void): Promise<() => void> {
  const depuis = Date.now();
  if (moteurRust()) {
    // Le cœur republie tout le fil à chaque changement : on ne retient que
    // les avis récents, une fois chacun.
    const vus = new Set<string | number>();
    const { surMessages } = await import("../services/matrixCore");
    return surMessages((fil) => {
      if (fil.salon !== findAdminRoom()) return;
      for (const m of fil.messages) {
        if ((m.ts ?? 0) < depuis || vus.has(m.id)) continue;
        if (compteAnnonceInscrit(m.text ?? "", m.senderId)) {
          vus.add(m.id);
          rappel();
        }
      }
    });
  }
  const client = getMatrixClient();
  if (!client) return () => {};
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const surEvenement = (event: any, room: any, versLeDebut?: boolean) => {
    if (versLeDebut || !room || room.roomId !== findAdminRoom()) return;
    if ((event.getTs?.() ?? 0) < depuis) return;
    if (compteAnnonceInscrit(event.getContent?.()?.body ?? "", event.getSender?.())) rappel();
  };
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const cl = client as any;
  cl.on("Room.timeline", surEvenement);
  return () => cl.off("Room.timeline", surEvenement);
}
