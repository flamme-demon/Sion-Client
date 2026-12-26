import i18n from "../i18n";
import { useCallback } from "react";
import { useLiveKit } from "./useLiveKit";
import { useAppStore } from "../stores/useAppStore";
import { useAuthStore } from "../stores/useAuthStore";
import { useMatrixStore } from "../stores/useMatrixStore";
import { useSettingsStore } from "../stores/useSettingsStore";
import { joinRoom, sendCallMemberEvent, removeCallMemberEvent, republishCallMember } from "../services/matrixService";
import { autoriserMicro, startVoiceService, stopVoiceService } from "../services/androidVoiceService";
import { isVoiceNativeAvailable } from "../services/voiceNativeService";
import { disconnectNativeSession, waitForNativeSessionCleanup } from "../services/nativeVoiceSession";
import { arreterReconnexion, demarrerReconnexion, salonRejointALaMain } from "../services/reconnexionVocale";

// Outlives the components. Room of the call held by the core (membership and
// keys live there).
let activeRustRoomId: string | null = null;

/** Departure from the call, published by the core. */
async function quitterAppelRust(): Promise<void> {
  if (!activeRustRoomId) return;
  removeCallMemberEvent(activeRustRoomId);
  activeRustRoomId = null;
  const { quitterVoix } = await import("../services/matrixCore");
  await quitterVoix().catch((err) => console.warn("[Sion] départ de l'appel (moteur Rust) :", err));
}

// In-flight join tracking for the double-click guard. These are set ONLY when
// joinVoiceChannel actually starts a join, and always together — so the age is
// never Infinity. We deliberately do NOT key the guard off the store's
// `connectingVoiceChannel`: the auto-join path (useMatrixStore) sets that as a
// UI pre-marker before any real join, and keying off it made the genuine
// pending join look like a stuck duplicate (logged as "stale … Infinityms").
// `connectingRoomId` = the room a join is currently in flight for (null = none).
let connectingRoomId: string | null = null;
let connectingStartedAt = 0;
/** Window during which a duplicate join attempt is swallowed. Longer than a
 *  legitimate join takes end-to-end (~3–8 s on a cold path with Matrix
 *  device-key fetch + LiveKit connect + E2EE ratchet), short enough that a
 *  user re-clicking after a real stall doesn't have to reload the app. */
const CONNECTING_STALE_AFTER_MS = 15_000;

// Best-effort cleanup on page unload (reload, close, OS shutdown). The Rust
// engine is asked to close the LiveKit session so that the SFU cleans up on the
// server side. Without this call, the SFU only notices the departure at the
// timeout of the socket (~30 s): the peers would still see the user as
// published.
//
// Both `pagehide` and `beforeunload` are wired:
// - `beforeunload` fires on a reload and on closing (most cases)
// - `pagehide` fires on bfcache and where beforeunload is unreliable
// Calling disconnect() on both is harmless (idempotent after the first call).
function gracefulVoiceShutdown(_reason: string) {
  // The Rust engine never receives the disconnect of the browser: without this
  // call, the SFU keeps a ghost for ~30 s (+ microphone/ADM alive until the
  // process dies).
  import("../services/voiceNativeService").then(({ voiceNativeDisconnect }) => {
    voiceNativeDisconnect().catch(() => {});
  }).catch(() => {});
  void quitterAppelRust();
}

// This module is only loaded in the main window: the closing hooks are safe.
window.addEventListener("beforeunload", () => gracefulVoiceShutdown("beforeunload"));
window.addEventListener("pagehide", () => gracefulVoiceShutdown("pagehide"));

/**
 * Full voice cleanup for kick: LiveKit disconnect + MatrixRTC leave + state reset.
 * Exported for use outside React components (e.g. store listeners).
 */
export async function cleanupVoiceOnKick() {
  await quitterAppelRust();
  await disconnectNativeSession();
  useAppStore.getState().disconnectVoice();
}

/**
 * Manual recovery for "a peer can't hear me": re-publishes our presence in the
 * current voice call WITHOUT leaving/rejoining. Two sender-side steps, both
 * safe under the v0.9.6 model (which only forbids *receiver-side* leave/rejoin
 * recovery loops):
 *   1. Re-write our `call.member` so peers re-evaluate us as a live membership
 *      (fixes the "No matching RTC membership, delaying key addition" stall,
 *      e.g. after dev reloads left zombie memberships from dead devices).
 *   2. Re-emit our encryption keys so peers that just (re)matched our
 *      membership immediately get the key.
 * No-op (returns false) when we're not in a voice call.
 */
export async function republishVoicePresence(): Promise<boolean> {
  let rooms = 0;
  try {
    rooms = await republishCallMember();
  } catch (err) {
    console.warn("[Sion] republishVoicePresence: call.member rewrite failed:", err);
  }
  return rooms > 0;
}

async function onNativeSessionDisconnected(reprendre: boolean) {
  // Read BEFORE `disconnectVoice`, which resets the microphone and the deafened
  // state.
  const { connectedVoiceChannel: salon, isMuted, isDeafened } = useAppStore.getState();
  try {
    await quitterAppelRust();
  } finally {
    stopVoiceService();
    useAppStore.getState().disconnectVoice();
    if (reprendre && salon) demarrerReconnexion(salon, isMuted, isDeafened);
  }
}

// The joins are serialised: a double click or an auto-join + click must never
// open two sessions in parallel (ghost microphone on the native side; the
// connection is idempotent in Rust, this avoids the race itself).
let joinChain: Promise<void> = Promise.resolve();

/**
 * Leaving a room must wait until a voice connection already started has ended,
 * then hang up before leaving the Matrix membership.
 */
export async function attendreConnexionsVocales(): Promise<void> {
  await joinChain;
}

export function useVoiceChannel() {
  // Joining is a command: the buttons that start the call need no subscription
  // to the messages or to the rooms.
  const { connectNative, disconnectNative } = useLiveKit();
  const setConnectedVoice = useAppStore((s) => s.setConnectedVoice);
  const disconnectVoice = useAppStore((s) => s.disconnectVoice);
  const credentials = useAuthStore((s) => s.credentials);
  const joinMuted = useSettingsStore((s) => s.joinMuted);

  // Always true: MatrixRTC is tried first, then the manual credentials
  const hasLiveKitConfig = true;

  const leaveCurrentVoiceChannel = useCallback(async () => {
    const currentChannel = useAppStore.getState().connectedVoiceChannel;
    if (!currentChannel) return;

    await quitterAppelRust();
    await disconnectNative();
    disconnectVoice();
  }, [disconnectNative, disconnectVoice]);

  const joinVoiceChannelInner = useCallback(
    async (matrixRoomId: string) => {
      await waitForNativeSessionCleanup();
      // Disconnect the active voice room before joining another one
      const currentChannel = useAppStore.getState().connectedVoiceChannel;
      if (currentChannel) {
        if (currentChannel === matrixRoomId) {
          return;
        }
        await leaveCurrentVoiceChannel();
      }

      // Double-click / rapid reconnection guard: if a join is already in
      // flight for this room, drop the duplicate call — avoids two concurrent
      // joinRoomSession() publications and their ghost membership.
      //
      // The guard is AGE-BOUNDED: if the "connecting" state is older than
      // CONNECTING_STALE_AFTER_MS the flight most likely hung inside an
      // unresolved await (leaveRoomSession from a dead peer, LK connect
      // with SFU still holding the previous session open post-reload, etc.).
      // Refusing forever would mean the user has to reload to ever rejoin;
      // instead we force-clear and proceed so the retry can succeed.
      // Duplicate-join guard keyed on a REAL in-flight join (not the store's
      // UI marker). connectingRoomId/connectingStartedAt are always set
      // together, so `age` is a real number — never Infinity.
      if (connectingRoomId === matrixRoomId) {
        const age = performance.now() - connectingStartedAt;
        if (age < CONNECTING_STALE_AFTER_MS) {
          console.warn(`[Sion] joinVoiceChannel called while already connecting (${Math.round(age)}ms ago) — ignoring duplicate`);
          return;
        }
        console.warn(`[Sion] stale in-flight join for ${Math.round(age)}ms — treating as failed and retrying`);
        connectingRoomId = null;
        connectingStartedAt = 0;
      }

      // Systematic cleanup of any lingering session (e.g. a previous join
      // that failed between the published membership and `connect()`). Without this, the new join stacks
      // on top of an orphan and we re-create a second membership event in
      // the same room, leaving peers with a double-reference participant.
      if (activeRustRoomId) {
        console.warn("[Sion] joinVoiceChannel found a lingering call — cleaning up before new join");
        await quitterAppelRust();
      }

      useAppStore.getState().setConnectingVoice(matrixRoomId);
      connectingRoomId = matrixRoomId;
      connectingStartedAt = performance.now();
      try {

      // The core finds the service, gets the token, publishes the membership
      // and exchanges the keys, which it hands to the native voice engine
      // itself. Android: without the microphone, WebRTC does not start its
      // capture, and the call service ("microphone" type) would be refused by
      // the system. The duration of each step goes to the log: a delay between
      // the published presence (the others see the user in the room) and
      // LiveKit connected (they hear the user) then shows.
      const t0 = performance.now();
      const etape = (quoi: string) => {
        const ms = Math.round(performance.now() - t0);
        void import("@tauri-apps/plugin-log").then(({ info }) => info(`[Sion][voix] entrée : ${quoi} +${ms} ms`)).catch(() => {});
      };
      if (!(await autoriserMicro())) {
        throw new Error(i18n.t("controls.micPermissionDenied"));
      }
      const core = await import("../services/matrixCore");
      const connexion = await core.rejoindreVoix(matrixRoomId);
      etape("jeton LiveKit obtenu, présence publiée");
      activeRustRoomId = matrixRoomId;
      // Target of the mute / deafened rewrites (`publishLocalVoiceState`).
      sendCallMemberEvent(matrixRoomId);
      await joinRoom(matrixRoomId);
      etape("salon rejoint");
      if (!(await isVoiceNativeAvailable())) {
        throw new Error(i18n.t("voice.engineUnavailable"));
      }
      const displayName = credentials?.displayName || credentials?.userId || useMatrixStore.getState().currentUserId || "";
      await connectNative(connexion.url, connexion.jeton, matrixRoomId, displayName, connexion.chiffre, onNativeSessionDisconnected);
      etape("LiveKit connecté, micro publié");
      if (connexion.chiffre) {
        // Keys that arrived before the connection: refused by a missing engine.
        const n = await core.rejouerClesVoix();
        console.info(`[Sion][voix-native][E2EE] ${n} clé(s) du cœur remise(s) après connect (${connexion.identite})`);
      }
      setConnectedVoice(matrixRoomId);
      useAppStore.getState().setConnectingVoice(null);
      connectingStartedAt = 0;
      connectingRoomId = null;
      const nomSalon = useMatrixStore.getState().channels.find((c) => c.id === matrixRoomId)?.name || "Voice";
      startVoiceService(nomSalon, false, false);
      const mobile = /Android|iPhone|iPad|iPod/i.test(navigator.userAgent);
      if (joinMuted || mobile) {
        await new Promise((r) => setTimeout(r, 500));
        if (!useAppStore.getState().isMuted) useAppStore.getState().toggleMute();
      }
      return;
      } catch (err) {
        await disconnectNativeSession().catch((cleanupError) => {
          console.warn("[Sion] native cleanup after join failure:", cleanupError);
        });
        // If something threw after `rejoindreVoix` (joinRoom / LiveKit
        // connect / ...), our membership is already published on the server. Without this
        // cleanup, the other participants keep seeing us as a ghost member
        // for the full TTL (currently 1 h) — they open peer connections,
        // push to-device E2EE keys to a dead device, and show a phantom
        // participant in the member list.
        if (activeRustRoomId) {
          try {
            await quitterAppelRust();
          } catch (cleanupErr) {
            console.warn("[Sion] call cleanup after join failure also failed:", cleanupErr);
          }
        }
        useAppStore.getState().setConnectingVoice(null);
        connectingStartedAt = 0;
        connectingRoomId = null;
        throw err;
      }
    },
    [connectNative, setConnectedVoice, credentials, joinMuted, leaveCurrentVoiceChannel],
  );

  const joinVoiceChannel = useCallback((matrixRoomId: string) => {
    salonRejointALaMain(matrixRoomId);
    const run = joinChain.catch(() => {}).then(() => joinVoiceChannelInner(matrixRoomId));
    joinChain = run.catch(() => {});
    return run;
  }, [joinVoiceChannelInner]);

  const leaveVoiceChannel = useCallback(
    async (_matrixRoomId: string) => {
      arreterReconnexion();
      stopVoiceService();
      await quitterAppelRust();
      await disconnectNative();
      disconnectVoice();
    },
    [disconnectNative, disconnectVoice],
  );

  return {
    joinVoiceChannel,
    leaveVoiceChannel,
    hasLiveKitConfig,
  };
}
