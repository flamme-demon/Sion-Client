import { useCallback, useRef } from "react";
import { useLiveKitStore } from "../stores/useLiveKitStore";
import { connectNativeSession, disconnectNativeSession } from "../services/nativeVoiceSession";
import { useSettingsStore } from "../stores/useSettingsStore";
import { setNativeCursorDisplayName } from "../services/cursorService";
import { onParticipantJoined, onParticipantLeft, noteConnectionLost, resetVoiceCues, primeActionCues } from "../services/voiceChannelSounds";
import type { ParticipantInfo } from "../types/livekit";
import { getVoiceNativeStatus } from "../services/voiceNativeService";
import type { VoiceNativeData, VoiceNativeE2eeState } from "../services/voiceNativeService";
import { estCetAppareil } from "../utils/identiteVocale";

/**
 * Native LiveKit voice session (Rust engine). The webview creates no `Room`: it
 * follows the `voice-native-*` events and publishes its data channel packets
 * through `voice_native_publish_data`.
 */
export function useLiveKit() {
  // The session commands are also used by App. Do not subscribe the whole
  // window there to the audio levels received several times per second: the
  // components that show the participants select their own state.
  const setParticipants = useLiveKitStore((s) => s.setParticipants);
  const storeDisconnect = useLiveKitStore((s) => s.disconnect);
  const throttleRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const pendingUpdate = useRef<ParticipantInfo[] | null>(null);
  const nativeAfkHeartbeat = useRef<ReturnType<typeof setInterval> | null>(null);
  /** Identities already seen (to send AFK again to the newcomers). */
  const knownNativeIdentities = useRef<Set<string> | null>(null);
  /**
   * Last known quality per identity: a departure preceded by `lost` plays the
   * "timeout" cue rather than "leave".
   */
  const lastQualities = useRef<Map<string, ParticipantInfo["connectionQuality"]>>(new Map());
  const firstSnapshot = useRef(true);

  const pushThrottled = useCallback((updatedParticipants: ParticipantInfo[]) => {
    // Throttle store updates to max ~4 per second to avoid choking React renders
    pendingUpdate.current = updatedParticipants;
    if (!throttleRef.current) {
      throttleRef.current = setTimeout(() => {
        throttleRef.current = null;
        if (pendingUpdate.current) {
          setParticipants(pendingUpdate.current);
          pendingUpdate.current = null;
        }
      }, 250);
    }
  }, [setParticipants]);

  const clearNativeResources = useCallback(async () => {
    if (nativeAfkHeartbeat.current) clearInterval(nativeAfkHeartbeat.current);
    nativeAfkHeartbeat.current = null;
    if (throttleRef.current) clearTimeout(throttleRef.current);
    throttleRef.current = null;
    pendingUpdate.current = null;
    knownNativeIdentities.current = null;
    lastQualities.current = new Map();
    firstSnapshot.current = true;
    resetVoiceCues();
    setNativeCursorDisplayName(null);
  }, []);

  /**
   * The engine lives in Rust: the store receives `ParticipantInfo` through
   * `voice-native-participants`.
   */
  const connectNative = useCallback(async (url: string, token: string, room: string, displayName: string, encrypted = false, onDisconnected: (reprendre: boolean) => Promise<void> = async () => {}) => {
    console.info(`[Sion][voix-native] join natif ${room} (moteur Rust)`);
    const native = await import("../services/voiceNativeService");
    await disconnectNativeSession();
    let closed = false;
    setNativeCursorDisplayName(displayName);
    knownNativeIdentities.current = new Set();
    const { useAuthStore } = await import("../stores/useAuthStore");
    const localUserId = useAuthStore.getState().credentials?.userId;
    const localDeviceId = useAuthStore.getState().credentials?.deviceId;
    // This device only: the user's phone joining is a participant like any
    // other (cues, quality, AFK).
    const isLocalIdentity = (id: string) => estCetAppareil(id, localUserId, localDeviceId);
    const onParticipants = (updatedParticipants: ParticipantInfo[], isCurrent: () => boolean) => {
      // TeamSpeak-like join/leave/timeout cues: the Rust engine does not emit
      // them, they come from the differences between lists. The first list
      // (peers already there) triggers nothing, and the user's own identity is
      // ignored.
      if (!firstSnapshot.current) {
        for (const p of updatedParticipants) {
          if (!isLocalIdentity(p.identity) && !lastQualities.current.has(p.identity)) onParticipantJoined(p.identity);
        }
        for (const [id, quality] of lastQualities.current) {
          if (updatedParticipants.some((p) => p.identity === id)) continue;
          if (quality === "lost") noteConnectionLost(id, true);
          onParticipantLeft(id);
        }
      }
      for (const p of updatedParticipants) {
        if (isLocalIdentity(p.identity)) continue;
        const was = lastQualities.current.get(p.identity);
        if (p.connectionQuality === "lost" && was !== "lost") noteConnectionLost(p.identity, true);
        else if (p.connectionQuality !== "lost" && was === "lost") noteConnectionLost(p.identity, false);
      }
      lastQualities.current = new Map(updatedParticipants.map((p) => [p.identity, p.connectionQuality]));
      firstSnapshot.current = false;
      // AFK sent again to the newcomers: a peer who joins while the user is
      // deafened must learn it.
      const known = knownNativeIdentities.current;
      if (known) {
        const fresh = updatedParticipants.some((p) => !known.has(p.identity));
        knownNativeIdentities.current = new Set(updatedParticipants.map((p) => p.identity));
        if (fresh) {
          import("../stores/useAppStore").then(({ useAppStore }) => {
            if (!isCurrent()) return;
            if (!useAppStore.getState().isDeafened) return;
            import("../services/voiceNativeService").then((svc) => {
              if (!isCurrent()) return;
              const payload = new TextEncoder().encode(JSON.stringify({ deafened: true }));
              svc.voiceNativePublishData("sion-afk", svc.bytesToB64(payload)).catch(() => {});
            }).catch(() => {});
          }).catch(() => {});
        }
        // Peers armed for the transcription: purge of those who left.
        import("../services/transcriptionService").then(({ syncArmedTranscribers }) => {
          if (!isCurrent()) return;
          syncArmedTranscribers(updatedParticipants.map((p) => p.identity));
        }).catch(() => {});
      }
      // Matrix voice state (`sion_muted` / `sion_deafened` of the call.member
      // events): persistent and free of races, it makes up for the missed
      // LiveKit broadcasts (see `overlayMatrixVoiceState`). Raw fallback when
      // the store cannot be reached.
      import("../stores/useMatrixStore").then(({ useMatrixStore }) => {
        if (!isCurrent()) return;
        const voiceUsers =
          useMatrixStore.getState().channels.find((c) => c.id === room)?.voiceUsers ?? [];
        pushThrottled(native.overlayMatrixVoiceState(updatedParticipants, voiceUsers));
      }).catch(() => { if (isCurrent()) pushThrottled(updatedParticipants); });
    };
    // Relais data-channel natif → handlers existants (soundboard, curseurs…).
    const onData = (ev: VoiceNativeData, isCurrent: () => boolean) => {
      if (!ev.topic || !ev.sender) return;
      const sender = ev.sender;
      import("../services/soundboardService").then(({ SOUNDBOARD_TOPIC, handleRemoteBroadcast }) => {
        if (!isCurrent()) return;
        if (ev.topic !== SOUNDBOARD_TOPIC || !ev.sender) return;
        handleRemoteBroadcast(native.b64ToBytes(ev.payload_b64), ev.sender);
      }).catch(() => {});
      import("../services/memeboardService").then(({ MEMEBOARD_TOPIC, recevoirMeme }) => {
        if (!isCurrent() || ev.topic !== MEMEBOARD_TOPIC) return;
        const nom = native.resolveNativeDisplayName(sender, room);
        void recevoirMeme(native.b64ToBytes(ev.payload_b64), sender, nom)
          .catch((err) => console.warn("[Sion][meme] réception impossible", err));
      }).catch(() => {});
      import("../services/cursorService").then(({ CURSOR_TOPIC, CURSOR_CLICK_TOPIC, handleNativeCursorData }) => {
        if (!isCurrent()) return;
        if ((ev.topic !== CURSOR_TOPIC && ev.topic !== CURSOR_CLICK_TOPIC) || !sender) return;
        const name = native.resolveNativeDisplayName(sender, room);
        handleNativeCursorData(ev.topic, sender, name, native.b64ToBytes(ev.payload_b64));
      }).catch(() => {});
      import("../services/transcriptionService").then(({ TRANSCRIBE_ARM_TOPIC, handleArmData }) => {
        if (!isCurrent()) return;
        if (ev.topic !== TRANSCRIBE_ARM_TOPIC || !sender) return;
        handleArmData(sender, native.b64ToBytes(ev.payload_b64));
      }).catch(() => {});
      // Rust sends these same packets directly to the overlay of the sharer.
      // This JS relay only keeps the local display of the other viewers,
      // through `handleNativeCursorData` above.
    };
    // Relay of the native E2EE state to the console (diagnostics of an
    // encrypted room: Ok / MissingKey / DecryptionFailed per participant, see
    // `E2eeStateChanged`).
    const onE2ee = (ev: VoiceNativeE2eeState) => {
      console.info(`[Sion][voix-native][E2EE] état ${ev.identity} : ${ev.state}`);
    };
    const settings = useSettingsStore.getState();
    await connectNativeSession({
      url, token, room, displayName, encrypted,
      devices: { inputDevice: settings.nativeAudioInputDevice, outputDevice: settings.nativeAudioOutputDevice },
      processing: { echoCancellation: settings.echoCancellation, autoGainControl: settings.autoGainControl,
        noiseSuppression: settings.aiNoiseSuppression, mix: settings.aiNoiseSuppressionMix },
      audioQuality: settings.audioQuality,
      onParticipants, onData, onE2ee,
      onClosed: async () => { closed = true; await clearNativeResources(); }, onDisconnected,
    });
    if (closed) return;
    // Page reloaded in the middle of a call: the engine stayed in the call,
    // with ITS microphone off and ITS deafened state, and the page starts from
    // scratch. It would show "neither deafened nor muted" over a deafened
    // engine, and the buttons would act the wrong way round. Take the state of
    // the engine BEFORE any microphone setting at the entry (`joinMuted`).
    const enCours = await getVoiceNativeStatus().catch(() => null);
    if (closed) return;
    if (enCours) {
      const { useAppStore } = await import("../stores/useAppStore");
      if (closed) return;
      const app = useAppStore.getState();
      if (enCours.deafened !== app.isDeafened || enCours.muted !== app.isMuted) {
        const message = `[Sion][voix] état du moteur repris : micro coupé=${enCours.muted}, sourdine=${enCours.deafened}`;
        console.info(message);
        void import("@tauri-apps/plugin-log").then(({ info }) => info(message)).catch(() => {});
        useAppStore.setState({ isMuted: enCours.muted, isDeafened: enCours.deafened });
        const { publishLocalVoiceState } = await import("../services/matrixService");
        publishLocalVoiceState({ muted: enCours.muted, deafened: enCours.deafened });
      }
    }
    // The cues are decoded as soon as a voice room is entered: otherwise the
    // very first unmute waited about two seconds for the file, while the engine
    // only needed 91 ms.
    void primeActionCues();
    // Native AFK heartbeat: any state missed or stale at the peers is repaired
    // within 30 s.
    if (closed) return;
    if (nativeAfkHeartbeat.current) clearInterval(nativeAfkHeartbeat.current);
    nativeAfkHeartbeat.current = setInterval(() => {
      import("../stores/useAppStore").then(({ useAppStore }) => {
        if (closed) return;
        const deafened = useAppStore.getState().isDeafened;
        import("../services/voiceNativeService").then((svc) => {
          if (closed) return;
          console.log(`[Sion][deafen] AFK tx natif deafened=${deafened}`);
          const payload = new TextEncoder().encode(JSON.stringify({ deafened }));
          svc.voiceNativePublishData("sion-afk", svc.bytesToB64(payload)).catch(() => {});
        }).catch(() => {});
      }).catch(() => {});
    }, 30_000);
  }, [clearNativeResources, pushThrottled]);

  const disconnectNative = useCallback(async () => {
    await disconnectNativeSession();
    storeDisconnect();
  }, [storeDisconnect]);

  return {
    connectNative,
    disconnectNative,
  };
}
