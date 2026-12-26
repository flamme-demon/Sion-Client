import i18n from "../i18n";
import { useEspacesStore } from "../stores/useEspacesStore";
import type { MatrixPresence } from "../types/matrix";
import * as core from "./matrixCore";
import * as cacheRust from "./cacheRust";
import { contexteBibliotheque } from "../utils/bibliotheque";

/** Name of this session in the lists of devices, here and in other clients. */
const DEVICE_NAME = `Sion Client ${__APP_VERSION__} — Mobile (Android)`;

/** Type of the state event that carries the client version of a member. */
export const SION_VERSION_EVENT = "com.sion.client_version";

export interface SionMemberVersion {
  userId: string;
  version: string;
  os: string;
  /**
   * Timestamp of the last announcement, to tell an active client from a version
   * left by a session that ended months ago.
   */
  ts: number;
}

/**
 * Announces the version of this client in the joined rooms.
 *
 * Why a state event rather than the device name: this server exposes no
 * administration API that reads the devices of another user (the
 * Synapse-compatible routes answer 404, and the administration bot has no
 * command to list them). The room state is standard Matrix: any member can read
 * it.
 *
 * Only written when the version has changed: an identical state event would be
 * accepted by the server but would pollute the history at each start.
 */
export async function publishClientVersion(): Promise<void> {
  await core.publierVersion(__APP_VERSION__, "Android").catch(() => 0);
}

/**
 * Opens the writing of {@link SION_VERSION_EVENT} to all the members of the
 * rooms already created.
 *
 * The older rooms require `state_default` (50) for any state event: only the
 * moderators announced their version there. The threshold is therefore lowered
 * to 0 for this single event type. There is no risk: the state key is the
 * identifier of the author, nobody can write someone else's line.
 *
 * Does nothing when the threshold is already right, or without the rank to
 * change the power levels: the migration then happens at the next start of an
 * administrator.
 */
export async function ouvrirDroitAnnonceVersion(): Promise<void> {
  await core.ouvrirDroitVersion().catch(() => 0);
}

/**
 * Versions announced by the members of a room, newest first. The members who
 * announced nothing are missing from the list: an old client, or another Matrix
 * client, does not write this event.
 */
export function getRoomClientVersions(roomId: string): SionMemberVersion[] {
  return cacheRust.versionsSalon(roomId);
}

/**
 * Updates the device name of the current session.
 *
 * `initial_device_display_name` is only set at SIGN-IN: a session opened before
 * an update would keep the old version for ever. It is therefore refreshed at
 * each start, and only when it has changed.
 */
export async function refreshDeviceVersionLabel(): Promise<void> {
  await core.rafraichirNomAppareil(DEVICE_NAME).catch(() => false);
}

/** Check if the current user account is suspended */
export async function checkSuspended(): Promise<boolean> {
  return core.estSuspendu();
}

export async function getAvatarUrl(userId: string): Promise<string | null> {
  return core.avatarUtilisateur(userId).catch(() => null);
}

export async function checkDeviceVerified(): Promise<boolean> {
  return core.appareilVerifie().catch(() => false);
}

export async function restoreKeyBackup(recoveryKey: string): Promise<number> {
  return core.restaurerParCle(recoveryKey);
}

/**
 * Try to restore key backup using secrets already received via cross-device verification
 * (secret gossiping). No recovery key needed if verification was successful.
 *
 * After cross-device verification, the other device sends the backup decryption key
 * via to-device messages (m.secret.send). The SDK stores it in the crypto store.
 * checkKeyBackupAndEnable() picks it up and enables automatic backup restore.
 */
export async function tryAutoRestoreKeyBackup(): Promise<number> {
  return core.restaurerAutomatiquement();
}

export async function setDisplayName(name: string): Promise<void> {
  return core.changerNom(name);
}

export async function setAvatar(file: File): Promise<string> {
  return (await core.changerAvatar(file)) ?? "";
}

export async function changePassword(oldPassword: string, newPassword: string): Promise<void> {
  return core.changerMotDePasse(oldPassword, newPassword);
}

/**
 * Matrix directory, completed with the accounts already discovered by the
 * admin. Continuwuity hides the accounts without a public or shared room: they
 * must still be searchable to invite them into their first space. The existing
 * discovery is reused, without an admin command at each keystroke.
 */
export async function rechercherUtilisateurs(terme: string): Promise<core.ResultatAnnuaire> {
  const recherche = terme.trim();
  if (!recherche) return { utilisateurs: [], limite: false };
  let resultat: core.ResultatAnnuaire;
  resultat = await core.rechercherUtilisateurs(recherche);
  const { useMatrixStore } = await import("../stores/useMatrixStore");
  const moi = useMatrixStore.getState().currentUserId;
  if (!moi) return resultat;
  const domaine = moi.slice(moi.indexOf(":") + 1);
  const profils = new Map(resultat.utilisateurs.map((u) => [u.userId, u]));
  const termeMinuscule = recherche.toLowerCase();
  const admins = await core.adminsServeur();
  if (admins.includes(moi)) {
    const { usePendingUsersStore } = await import("../stores/usePendingUsersStore");
    const connus = [...usePendingUsersStore.getState()._knownUserIds].filter((id) =>
      id.endsWith(`:${domaine}`) && id.toLowerCase().includes(termeMinuscule) && !profils.has(id)
      && !/^@(conduit|conduwuit|continuwuity|server):/i.test(id));
    // At most ten more profiles: enough for the visible list, even when the
    // server holds thousands of accounts.
    const ajoutes = await Promise.all(connus.slice(0, 10).map(async (userId) => {
      const [nom, avatarUrl] = await Promise.all([fetchDisplayName(userId), getAvatarUrl(userId)]);
      return { userId, displayName: nom?.trim() || userId.slice(1).split(":")[0], avatarUrl };
    }));
    for (const u of ajoutes) profils.set(u.userId, u);
    resultat = { utilisateurs: [...profils.values()], limite: resultat.limite || connus.length > 10 };
  }
  // A space manager can also find an isolated account by its exact name. Its
  // profile is checked before the identifier is offered.
  if (profils.size === 0 && /^@?[a-z0-9._=/-]+$/i.test(recherche)) {
    const userId = `@${recherche.replace(/^@/, "").toLowerCase()}:${domaine}`;
    const nom = await fetchDisplayName(userId);
    if (nom?.trim()) {
      resultat = { ...resultat, utilisateurs: [{ userId, displayName: nom.trim(), avatarUrl: await getAvatarUrl(userId) }] };
    }
  }
  // A search started before a sign-out does not return the accounts of the
  // previous session to the new interface.
  return useMatrixStore.getState().currentUserId === moi ? resultat : { utilisateurs: [], limite: false };
}

export async function fetchDisplayName(userId: string): Promise<string | null> {
  return core.nomUtilisateur(userId).catch(() => null);
}

export async function joinRoom(roomId: string) {
  return core.rejoindre(roomId);
}

export async function leaveRoom(roomId: string) {
  return core.quitter(roomId);
}

// Voice rooms whose call.member state event follows our mute/deafen state.
// Sion joins one voice room at a time; a Set stays correct if that changes.
const salonsEnAppel = new Set<string>();

// Local mute/deafen snapshot, embedded into every call.member write so
// other clients (including ours, in different rooms) can display it in
// their sidebar without a LiveKit data-channel connection to us. This is
// the cross-channel visibility path — the LK data-channel path still
// exists and remains canonical for peers inside the same voice room.
let localVoiceState: { muted: boolean; deafened: boolean } = { muted: false, deafened: false };

// Debounce the state-event rewrite so a user mashing M doesn't get
// rate-limited by the homeserver. Synapse/Continuwuity's per-room state
// event write cap is low (a few per minute) — 400 ms absorbs any human
// burst while keeping the UI feel responsive.
const PUBLISH_DEBOUNCE_MS = 400;
let publishTimer: ReturnType<typeof setTimeout> | null = null;

/** Register a voice room, so later mute/deafen changes reach its members. */
export function sendCallMemberEvent(roomId: string): void {
  salonsEnAppel.add(roomId);
}

/** Forget a voice room and reset the local mute/deafen snapshot. */
export function removeCallMemberEvent(roomId: string): void {
  salonsEnAppel.delete(roomId);
  localVoiceState = { muted: false, deafened: false };
}

/**
 * Publish a change to the local user's mute/deafen state so clients in
 * *other* voice channels (or none at all) can still show the correct
 * indicator in their sidebar. Debounced to avoid state-event rate limits
 * on rapid toggles. No-op when we're not currently in a voice call.
 */
export function publishLocalVoiceState(state: { muted?: boolean; deafened?: boolean }): void {
  let changed = false;
  if (state.muted !== undefined && state.muted !== localVoiceState.muted) {
    localVoiceState.muted = state.muted;
    changed = true;
  }
  if (state.deafened !== undefined && state.deafened !== localVoiceState.deafened) {
    localVoiceState.deafened = state.deafened;
    changed = true;
  }
  if (!changed) return;
  if (publishTimer) clearTimeout(publishTimer);
  publishTimer = setTimeout(() => {
    publishTimer = null;
    if (!salonsEnAppel.size) return;
    // The core rewrites the membership itself (same content, joining date kept).
    core.etatVoix(localVoiceState.muted, localVoiceState.deafened).catch((err) => {
      console.warn("[Sion] publishLocalVoiceState failed:", err);
    });
  }, PUBLISH_DEBOUNCE_MS);
}

/**
 * Force an immediate re-write of our `call.member` state event for every
 * registered voice room, bypassing the debounce. This refreshes the
 * membership's `origin_server_ts`, so peers that had us marked expired or
 * never received our (live) membership re-evaluate us as a current member —
 * the prerequisite for them to accept our E2EE key. Used by the manual
 * "republish voice presence" recovery action when a peer can't hear us.
 * Returns the number of rooms re-written (0 = not in a voice call).
 */
export async function republishCallMember(): Promise<number> {
  if (publishTimer) { clearTimeout(publishTimer); publishTimer = null; }
  // Membership published again AND key renewed for everyone, by the core.
  return (await core.republierVoix()) ? 1 : 0;
}

export async function sendTextMessage(roomId: string, body: string, transaction?: string) {
  return { event_id: await core.envoyerTexte(roomId, body, transaction) };
}

const DEFAULT_MAX_UPLOAD = 100 * 1024 * 1024;

export async function getMaxUploadSize(): Promise<number> {
  return core.tailleMaxEnvoi().catch(() => DEFAULT_MAX_UPLOAD);
}

export async function redactMessage(roomId: string, eventId: string) {
  return core.supprimer(roomId, eventId);
}

export async function sendFileMessage(roomId: string, file: File, legende?: string) {
  // A video leaves as it is: the APK does not re-encode it (the desktop client
  // does).
  return { event_id: await core.envoyerFichier(roomId, file, { legende }) };
}

export async function sendPoke(roomId: string): Promise<void> {
  await core.poker(roomId);
}

export async function sendImageUrl(roomId: string, imageUrl: string): Promise<void> {
  await core.envoyerImageUrl(roomId, imageUrl);
}

export async function createOrGetDMRoom(userId: string): Promise<string> {
  return core.mpAvec(userId);
}

export async function editMessage(roomId: string, originalEventId: string, newText: string) {
  await core.editer(roomId, originalEventId, newText);
}

export function getUserPowerLevel(roomId: string): number {
  return cacheRust.detailsSalon(roomId)?.moi ?? 0;
}

export function getStatePowerLevel(roomId: string): number {
  return cacheRust.detailsSalon(roomId)?.niveauEtat ?? 50;
}

/** Power level required to invite a new user. Matrix default is 0. */
export function getInvitePowerLevel(roomId: string): number {
  return cacheRust.detailsSalon(roomId)?.niveauInvitation ?? 0;
}

/**
 * Matrix `redact` does not depend on the level required to change the state.
 */
export function getRedactPowerLevel(roomId: string): number {
  return cacheRust.detailsSalon(roomId)?.niveauSuppression ?? 50;
}

export function getRoomMembers(roomId: string): { userId: string; displayName: string; avatarUrl: string | null; presence?: MatrixPresence; powerLevel?: number }[] {
  return (cacheRust.detailsSalon(roomId)?.membres ?? []).map((m) => ({ userId: m.userId, displayName: m.displayName, avatarUrl: m.avatarUrl, presence: m.presence, powerLevel: m.powerLevel }));
}

/** Resolve a single room member's display name + (small) avatar URL. Falls back
 *  to the raw user id when the member isn't known locally. Synchronous — reads
 *  the in-memory room state, safe to call during render. */
export function getRoomMemberInfo(roomId: string, userId: string): { displayName: string; avatarUrl: string | null } {
  const m = cacheRust.detailsSalon(roomId)?.membres.find((x) => x.userId === userId);
  return { displayName: m?.displayName ?? userId, avatarUrl: m?.avatarUrl ?? null };
}

export async function createChannel(name: string, isVoice: boolean, isPublic = true, encrypted = false): Promise<string> {
  const espace = useEspacesStore.getState().espaceActif;
  if (espace) return (await import("./espacesService")).creerSalonDansEspace(espace, name, isVoice, isPublic, encrypted);
  const { useMatrixStore } = await import("../stores/useMatrixStore");
  if (useMatrixStore.getState().channels.some((c) => c.isSpace)) throw new Error(i18n.t("admin.actions.createNeedsSpace"));
  return core.creerSalon(name, isVoice, isPublic, encrypted);
}

export async function setRoomJoinRule(roomId: string, joinRule: "public" | "invite"): Promise<void> {
  const { useMatrixStore } = await import("../stores/useMatrixStore");
  const parents = useMatrixStore.getState().channels.filter((c) => c.isSpace && c.spaceChildren?.includes(roomId));
  if (parents.length) {
    const espace = parents.find((c) => c.id === useEspacesStore.getState().espaceActif) ?? parents[0];
    const service = await import("./espacesService");
    await service.verifierResponsable(espace.id);
    const precedente = await service.lireEtat(roomId, "m.room.join_rules");
    const allow = Array.isArray(precedente?.allow) ? precedente.allow.filter((a) => !(a?.type === "m.room_membership" && a.room_id === espace.id)) : [];
    await service.envoyerEtat(roomId, "m.room.join_rules", joinRule === "public"
      ? { join_rule: "restricted", allow: [...allow, { type: "m.room_membership", room_id: espace.id }] }
      : { join_rule: "invite" });
    await service.envoyerEtat(espace.id, "m.space.child", { via: service.serveursVia(roomId), suggested: joinRule === "public" }, roomId);
    if (joinRule === "public") await service.inviterMembresEspace(espace.id, roomId);
    cacheRust.oublierDetails(roomId);
    return;
  }
  await core.changerRegleAcces(roomId, joinRule === "public");
  cacheRust.oublierDetails(roomId);
}

export async function inviteUser(roomId: string, userId: string): Promise<void> {
  await core.inviter(roomId, userId);
  cacheRust.oublierDetails(roomId);
}

export async function kickUser(roomId: string, userId: string, reason?: string): Promise<void> {
  await core.expulser(roomId, userId, reason);
  cacheRust.oublierDetails(roomId);
}

export async function banUser(roomId: string, userId: string, reason?: string): Promise<void> {
  await core.bannir(roomId, userId, reason);
  cacheRust.oublierDetails(roomId);
}

export async function unbanUser(roomId: string, userId: string): Promise<void> {
  await core.debannir(roomId, userId);
  cacheRust.oublierDetails(roomId);
}

export async function setUserPowerLevel(roomId: string, userId: string, level: number): Promise<void> {
  await core.changerNiveau(roomId, userId, level);
  cacheRust.oublierDetails(roomId);
}

/**
 * Library of the space being viewed for the administration; the modules use
 * "vocal" to follow the space of the call while navigating. Without a space,
 * keeps the historical resolution by homeserver alias.
 */
export async function findSoundboardRoom(usage: "espace" | "vocal" = "espace"): Promise<string | null> {
  let espace = useEspacesStore.getState().espaceActif;
  let bibliothequeConservee: string | undefined;
  if (usage === "vocal") {
    const [{ useAppStore }, { useMatrixStore }] = await Promise.all([
      import("../stores/useAppStore"), import("../stores/useMatrixStore"),
    ]);
    const { hierarchies, espaceVocalConserve } = useEspacesStore.getState();
    const contexte = contexteBibliotheque(useMatrixStore.getState().channels, espace,
      useAppStore.getState().connectedVoiceChannel, hierarchies, espaceVocalConserve);
    if (contexte.indisponible) return null;
    espace = contexte.espaceId;
    if (espaceVocalConserve?.espace.id === espace) bibliothequeConservee = espaceVocalConserve.espace.boardRoomId;
  }
  if (espace) {
    const { espaceSelectionne, lireEtat } = await import("./espacesService");
    return espaceSelectionne(espace)?.boardRoomId ?? bibliothequeConservee
      ?? (String((await lireEtat(espace, "com.sion.space"))?.board_room_id ?? "") || null);
  }
  const id = await findLegacySoundboardRoom();
  const { useMatrixStore } = await import("../stores/useMatrixStore");
  return useMatrixStore.getState().channels.some((c) => c.isSpace && c.boardRoomId === id) ? null : id;
}

async function findLegacySoundboardRoom(): Promise<string | null> {
  return core.salonSoundboard().catch(() => null);
}

export function getMemberPowerLevel(roomId: string, userId: string): number {
  return cacheRust.detailsSalon(roomId)?.membres.find((m) => m.userId === userId)?.powerLevel ?? 0;
}

/**
 * Returns true if the current user has enough power level to send a regular
 * message in this room. Reads m.room.power_levels and checks the PL required
 * for `m.room.message` (falls back to events_default if not overridden).
 */
export function canSendMessage(roomId: string): boolean {
  return cacheRust.detailsSalon(roomId)?.peutEcrire ?? true;
}

export async function setRoomName(roomId: string, name: string): Promise<void> {
  return core.renommerSalon(roomId, name);
}

export async function setRoomTopic(roomId: string, topic: string): Promise<void> {
  return core.changerSujet(roomId, topic);
}

export async function setRoomAvatar(roomId: string, file: File): Promise<void> {
  return core.changerAvatarSalon(roomId, file);
}

export function getPinnedEventIds(roomId: string): string[] {
  return cacheRust.epinglesSalon(roomId);
}

/**
 * Summary of a pinned message, including when it is no longer in the loaded
 * part of the thread.
 */
export interface PinnedSummary {
  eventId: string;
  sender: string;
  ts: number;
  text: string;
  /**
   * False when the event had to be fetched from the server: it is not in the
   * loaded thread, so reaching it will take paginations.
   */
  loaded: boolean;
  /**
   * Nature of the attached media, so that the list says more than "Attached
   * file". `null` = text message.
   */
  media: "image" | "video" | "audio" | "file" | null;
  /**
   * http URL of the media, when it can be read without decryption. The
   * encrypted rooms store the file in `content.file`: the thumbnail is left out
   * there rather than bringing the whole decryption into a list.
   */
  mediaUrl: string | null;
  /** http URL of the media itself, never its thumbnail. */
  sourceUrl: string | null;
}

export async function getPinnedSummaries(roomId: string): Promise<PinnedSummary[]> {
  return core.epingles(roomId);
}

export async function pinMessage(roomId: string, eventId: string): Promise<void> {
  return core.epingler(roomId, eventId);
}

export async function sendReaction(roomId: string, eventId: string, emoji: string): Promise<void> {
  await core.reagir(roomId, eventId, emoji);
}

// ---- Polls (MSC3381) ----------------------------------------------------
// Stable event types (Matrix 1.7+); parsing also accepts the unstable
// org.matrix.msc3381.* namespaces for interop with older clients/Element.

export async function createPoll(
  roomId: string,
  question: string,
  options: string[],
  kind: "disclosed" | "undisclosed" = "disclosed",
  maxSelections = 1,
  endsTs?: number,
): Promise<void> {
  await core.creerSondage(roomId, question, options, { secret: kind === "undisclosed", max: maxSelections, fin: endsTs });
}

/** Cast a vote (replaces the voter's previous vote). Empty array = spoil/retract. */
export async function votePoll(roomId: string, pollStartId: string, answerIds: string[]): Promise<void> {
  await core.voter(roomId, pollStartId, answerIds);
}

export async function endPoll(roomId: string, pollStartId: string): Promise<void> {
  await core.cloreSondage(roomId, pollStartId);
}

export async function sendReply(roomId: string, inReplyToEventId: string, body: string, transaction?: string): Promise<{ event_id: string }> {
  return { event_id: await core.repondre(roomId, inReplyToEventId, body, transaction) };
}

/**
 * Check if Secret Storage and cross-signing need to be bootstrapped (first-time setup).
 * Returns true ONLY if no secret storage exists on the server at all (truly first-time).
 * If SSSS exists but cross-signing isn't ready locally, that's a returning user on a new device
 * — they need verification, not a fresh bootstrap (which would overwrite existing keys).
 */
export async function checkNeedsBootstrap(): Promise<boolean> {
  return core.aBesoinAmorcage().catch(() => false);
}

/**
 * Full bootstrap: cross-signing + secret storage + key backup.
 * Returns the encoded recovery key.
 */
export async function bootstrapAll(password?: string): Promise<string> {
  return core.amorcer(password);
}

/**
 * Regenerate recovery key for an already-verified device.
 * Creates new secret storage with a new recovery key.
 */
export async function regenerateRecoveryKey(): Promise<string> {
  return core.nouvelleCleRecuperation();
}

export async function getDevices(): Promise<{ devices: { device_id: string; display_name?: string; last_seen_ts?: number; last_seen_ip?: string }[] }> {
  return core.appareils();
}

export async function deleteDevice(deviceId: string, password: string): Promise<void> {
  return core.supprimerAppareil(deviceId, password);
}

export async function logout() {
  await core.deconnecter().catch((err) => console.warn("[Sion] Déconnexion (moteur Rust) :", err));
  cacheRust.vider();
}
