import { useEspacesStore } from "./useEspacesStore";
import { create } from "zustand";
import { checkUserSuspended } from "../services/adminService";
import { sendAdminCommand, parseUserList, findAdminRoom, compteAnnonceInscrit } from "../services/adminCommandService";
import * as cacheRust from "../services/cacheRust";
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
/**
 * Suspension status of the known accounts (REST API, one request per account):
 * the approval by another admin shows within 2 min.
 */
const REFRESH_INTERVAL_MS = 2 * 60 * 1000;
/**
 * A complete discovery goes through `!admin users list-users`, command AND
 * answer posted in the administration room, for each connected admin: every 5
 * min, ~24 messages per hour would pile up there. The sign-ups arrive through
 * the notice of the server (below); this hourly round is only a safety net when
 * the notices are turned off.
 */
const FULL_DISCOVER_INTERVAL_MS = 60 * 60 * 1000;

/** Discover all local users from rooms + SDK store */
function discoverLocalUsers(): Set<string> {
  // Members already known from the cache (the complete discovery goes through
  // `list-users`, below).
  const domaine = (useMatrixStore.getState().currentUserId ?? "").split(":")[1] ?? "";
  const ids = new Set<string>();
  for (const salon of cacheRust.salonsConnus()) {
    for (const m of cacheRust.detailsSalon(salon.id)?.membres ?? []) {
      if (m.userId.endsWith(`:${domaine}`) && !m.userId.includes("conduit")) ids.add(m.userId);
    }
  }
  return ids;
}

/** Build the list of rooms that count for "is the user integrated yet?".
 *  Mirrors the filter in `PendingUsers.handleApprove` so the validation
 *  decision and the validation action stay aligned: a user is considered
 *  integrated iff they're joined to at least one room that the approve
 *  flow would actually force-join them into. */
/**
 * Admission rooms: the space (the active one by default) and its common rooms,
 * otherwise the public rooms before the first space.
 */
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
  const admin = findAdminRoom();
  return cacheRust
    .salonsConnus()
    .filter((c) => c.id !== admin && !c.isSpace && !c.isDM && cacheRust.detailsSalon(c.id)?.regleAcces === "public")
    .map((c) => c.id);
}

/** True if `userId` is joined to at least one of the public rooms passed
 *  in. Pass the precomputed list from `getPublicRoomIds()` to avoid
 *  re-walking the room graph for every user during a batch check. */
export function isInAnyPublicRoom(userId: string, publicRoomIds: string[]): boolean {
  return publicRoomIds.some((id) => cacheRust.detailsSalon(id)?.membres.some((m) => m.userId === userId));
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
    // An account that signs up is announced by the server in the administration
    // room: complete discovery at once (grouped when several notices arrive
    // together).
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

/**
 * Calls `rappel` at each sign-up notice posted in the administration room after
 * the start. Returns a way to stop.
 */
async function suivreAvisInscription(rappel: () => void): Promise<() => void> {
  const depuis = Date.now();
  // The core publishes the whole thread again at each change: only the recent
  // notices are kept, once each.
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
