/**
 * Frontend bridge to the Rust LiveKit voice engine. Exposes voice_native.rs
 * Tauri commands and events with the ParticipantInfo contract used by useLiveKitStore.
 */

import type { ConnectionQuality, ParticipantInfo } from "../types/livekit";
import type { AudioQualityPreset } from "../stores/useSettingsStore";
import { getMatrixClient, getRoomMemberInfo } from "./matrixService";
import { appareilDeIdentite } from "../utils/identiteVocale";

export type VoiceNativeState = "disconnected" | "connecting" | "connected" | "reconnecting";

export interface VoiceNativeStatus {
  android_control?: boolean;
  state: VoiceNativeState;
  room_name: string | null;
  muted: boolean;
  deafened: boolean;
  /** Actual engine microphone publication state; may differ from mute after desynchronization. */
  mic_published: boolean;
  /**
   * Actual screen-share publication state. The engine can keep sharing
   * while frontend memory resets during a webview reload.
   */
  screenshare_published: boolean;
  /** Whether the local share actually publishes audio; restore the indicator after reload. */
  screenshare_audio_published: boolean;
  camera_published?: boolean;
  identity: string | null;
}

/** Tauri event emitted on native state changes. */
export const VOICE_NATIVE_STATUS_EVENT = "voice-native-status";
/** Native participant snapshot matching ParticipantInfo. */
export const VOICE_NATIVE_PARTICIPANTS_EVENT = "voice-native-participants";
/**
 * Raw data-channel relay: topic, payload_b64 and sender, with type=data_received.
 * The frontend dispatches to soundboard, AFK and cursor handlers.
 */
export const VOICE_NATIVE_DATA_EVENT = "voice-native-data";
/** Capture failed after publication; close the overlay and request unpublishing immediately. */
export const VOICE_NATIVE_LOCAL_SHARE_FAILED_EVENT = "voice-native-local-share-failed";

/** Participant E2EE diagnostics: Ok, MissingKey, DecryptionFailed, etc. */
export interface VoiceNativeE2eeState {
  identity: string;
  state: string;
}

export interface VoiceNativeData {
  topic: string | null;
  payload_b64: string;
  sender: string | null;
}

export interface VoiceNativeLocalShareFailed {
  reason: string;
}

/**
 * Auto-join may start only while no session is connected or connecting,
 * so it cannot collide with manual join or replace an active call.
 */
export function shouldAutoJoinVoice(
  targetRoomId: string,
  connectedVoiceChannel: string | null,
  connectingVoiceChannel: string | null,
): boolean {
  if (!targetRoomId) return false;
  if (connectedVoiceChannel) return false;
  if (connectingVoiceChannel) return false;
  return true;
}

/** base64 → Uint8Array (payloads data-channel natifs). */
export function b64ToBytes(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/** Uint8Array → base64 (envoi data-channel natif). */
export function bytesToB64(bytes: Uint8Array): string {
  let bin = "";
  for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
  return btoa(bin);
}

/** Publish session data: lossy delivery for 60 Hz cursors, reliable delivery otherwise. */
export function voiceNativePublishData(topic: string, payloadB64: string, reliable = true): Promise<void> {
  return tauriInvoke<void>("voice_native_publish_data", { topic, payloadB64, reliable });
}

/**
 * Send decoded mono 48 kHz i16 PCM once through IPC.
 * The native WebRTC render callback consumes it in 10 ms blocks.
 */
export function playVoiceNativeSoundboard(
  pcmB64: string,
  gain: number,
  /** Local action feedback plays even while deafened; deafen silences peers. */
  localFeedback = false,
): Promise<void> {
  return tauriInvoke<void>("voice_native_play_soundboard", { pcmB64, gain, localFeedback });
}

/**
 * Extend a sender's badge using measured duration when playback actually starts.
 * Packet receipt precedes downloading and decoding; emoji restores an expired badge.
 * Never shorten expiry, and call only when the sound is played locally.
 */
export function extendVoiceNativeSoundboardBadge(
  sender: string,
  durationMs: number,
  emoji?: string,
): Promise<void> {
  return tauriInvoke<void>("voice_native_extend_soundboard_badge", { sender, durationMs, emoji });
}

/**
 * Toggle a sender's screen-share audio; return true if ScreenshareAudio exists.
 * Local track volume is controlled separately.
 */
export function setVoiceNativeShareAudioMuted(sender: string, muted: boolean): Promise<boolean> {
  return tauriInvoke<boolean>("voice_native_set_screenshare_audio_muted", { sender, muted });
}

/** Read share mute and volume from the engine to restore state after webview reload. */
export function getVoiceNativeShareAudioState(sender: string): Promise<{ muted: boolean; volume: number }> {
  return tauriInvoke<{ muted: boolean; volume: number }>("voice_native_get_screenshare_audio_state", { sender });
}

export function setVoiceNativeShareAudioVolume(sender: string, volume: number): Promise<boolean> {
  return tauriInvoke<boolean>("voice_native_set_screenshare_audio_volume", { sender, volume });
}

/** Toggle native local screen sharing. withAudio=false publishes video only. */
export interface NativeScreenShareResult { audioPublished: boolean }
export function setVoiceNativeScreensharing(
  enabled: boolean,
  options: {
    sourceId?: number;
    withAudio?: boolean;
    resolution?: "720p" | "1080p" | "1440p";
    framerate?: 5 | 15 | 30 | 60;
    /**
     * Published-track codec. Resolve auto before calling through peer negotiation.
     * AV1/H264 request available hardware backends; VP9/VP8 use software.
     */
    videoCodec?: "av1" | "vp9" | "h264" | "vp8";
  } = {},
): Promise<NativeScreenShareResult> {
  return tauriInvoke<NativeScreenShareResult>("voice_native_set_screensharing", {
    enabled,
    sourceId: options.sourceId ?? null,
    withAudio: options.withAudio ?? true,
    resolution: options.resolution ?? "1080p",
    framerate: options.framerate ?? 15,
    videoCodec: options.videoCodec ?? "h264",
  });
}

async function tauriInvoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

export async function isVoiceNativeAvailable(): Promise<boolean> {
  if (!(
    typeof window !== "undefined" &&
    !!(window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__
  )) return false;
  try {
    return await tauriInvoke<boolean>("voice_native_available");
  } catch {
    return false;
  }
}

export interface NativeAudioDevice { id: string; name: string; index: number }
export interface NativeAudioDevices {
  recording: NativeAudioDevice[];
  playout: NativeAudioDevice[];
}

export function getVoiceNativeAudioDevices(): Promise<NativeAudioDevices> {
  return tauriInvoke("voice_native_audio_devices");
}

export interface NativeAudioProcessing {
  echoCancellation: boolean;
  autoGainControl: boolean;
  noiseSuppression: boolean;
  mix: number;
}

export function setVoiceNativeAudioProcessing(processing: NativeAudioProcessing): Promise<void> {
  return tauriInvoke("voice_native_set_audio_processing", { processing });
}

export function switchVoiceNativeAudioDevice(kind: "input" | "output", deviceId: string): Promise<void> {
  return tauriInvoke("voice_native_switch_audio_device", { kind, deviceId });
}

export interface NativeAudioLevel { sequence: number; rms: number }

export function startVoiceNativeMicrophoneTest(deviceId: string, owner: string): Promise<void> {
  return tauriInvoke("voice_native_start_microphone_test", { deviceId, owner });
}

export function stopVoiceNativeAudioTest(owner: string): Promise<void> {
  return tauriInvoke("voice_native_stop_audio_test", { owner });
}

export function getVoiceNativeAudioLevel(): Promise<NativeAudioLevel> {
  return tauriInvoke("voice_native_audio_level");
}

export function testVoiceNativeSpeaker(outputDevice: string): Promise<void> {
  return tauriInvoke("voice_native_test_speaker", { outputDevice });
}

export function setVoiceNativeAudioQuality(quality: AudioQualityPreset): Promise<void> {
  return tauriInvoke("voice_native_set_audio_quality", { quality });
}

export function getVoiceNativeStatus(): Promise<VoiceNativeStatus> {
  return tauriInvoke<VoiceNativeStatus>("voice_native_status");
}

export interface VoiceNativeDebug {
  state: VoiceNativeState;
  room_name: string | null;
  muted: boolean;
  deafened: boolean;
  identity: string | null;
  has_engine: boolean;
  engine_connected: boolean;
  recording_devices: { id: string; name: string; index: number }[];
  playout_devices: { id: string; name: string; index: number }[];
  attached_tracks: number;
  participants: number;
  processing: { instances: number; echo_cancellation: boolean; auto_gain_control: boolean;
    webrtc_noise_suppression: boolean; rnnoise: boolean; mix: number } | null;
}

/** Instant diagnostics, available through getVoiceNativeDebug after importing this service. */
export function getVoiceNativeDebug(): Promise<VoiceNativeDebug> {
  return tauriInvoke<VoiceNativeDebug>("voice_native_debug");
}

export function voiceNativeConnect(
  url: string,
  token: string,
  roomName: string,
  displayName: string,
  encrypted = false,
  devices?: { inputDevice: string; outputDevice: string },
  processing?: NativeAudioProcessing,
  audioQuality?: AudioQualityPreset,
): Promise<VoiceNativeStatus> {
  return tauriInvoke<VoiceNativeStatus>("voice_native_connect", {
    url,
    token,
    roomName,
    displayName,
    encrypted,
    ...devices,
    ...(processing ? { processing } : {}),
    ...(audioQuality ? { audioQuality } : {}),
  });
}

export function voiceNativeDisconnect(): Promise<VoiceNativeStatus> {
  return tauriInvoke<VoiceNativeStatus>("voice_native_disconnect");
}

export function setVoiceNativeMuted(muted: boolean): Promise<VoiceNativeStatus> {
  return tauriInvoke<VoiceNativeStatus>("voice_native_set_muted", { muted });
}

/** Hide or restore received share video; hiding stops server delivery and saves data/power. */
export function setVoiceNativeShareVideoVisible(sender: string, visible: boolean): Promise<boolean> {
  return tauriInvoke<boolean>("voice_native_set_screenshare_video_visible", { sender, visible });
}

/** Push-to-talk keeps capture open while muted so speech begins immediately on keypress. */
export function setVoiceNativeCaptureMaintenue(active: boolean): Promise<void> {
  return tauriInvoke<void>("voice_native_capture_maintenue", { active });
}

export function setVoiceNativeDeafened(deafened: boolean): Promise<VoiceNativeStatus> {
  return tauriInvoke<VoiceNativeStatus>("voice_native_set_deafened", { deafened });
}

/**
 * Import a base64-encoded raw MatrixRTC key of 16 or 32 bytes.
 * See Rust validate_e2ee_key.
 */
export function setVoiceNativeE2EEKey(
  identity: string,
  keyIndex: number,
  keyB64: string,
): Promise<boolean> {
  return tauriInvoke<boolean>("voice_native_set_e2ee_key", {
    identity,
    keyIndex,
    keyB64,
  });
}

export async function onVoiceNativeStatus(
  cb: (status: VoiceNativeStatus) => void,
): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<VoiceNativeStatus>(VOICE_NATIVE_STATUS_EVENT, (e) => cb(e.payload));
}

export async function onVoiceNativeParticipants(
  cb: (participants: ParticipantInfo[]) => void,
): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<ParticipantInfo[]>(VOICE_NATIVE_PARTICIPANTS_EVENT, (e) => cb(e.payload));
}

/**
 * Departure reason emitted before the participant list: perdu=true for loss,
 * false for voluntary departure, or null when the reason is ambiguous.
 */
export interface VoiceNativeParticipantLeft {
  identity: string;
  perdu: boolean | null;
}

export async function onVoiceNativeParticipantLeft(
  cb: (ev: VoiceNativeParticipantLeft) => void,
): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<VoiceNativeParticipantLeft>("voice-native-participant-left", (e) => cb(e.payload));
}

/**
 * Session-loss event emitted before disconnected state. reprendre requests
 * automatic rejoin after network or server loss.
 */
export interface VoiceNativeSessionPerdue { raison: string; reprendre: boolean }
export async function onVoiceNativeSessionPerdue(
  cb: (ev: VoiceNativeSessionPerdue) => void,
): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<VoiceNativeSessionPerdue>("voice-native-session-perdue", (e) => cb(e.payload));
}

export async function onVoiceNativeE2eeState(
  cb: (ev: VoiceNativeE2eeState) => void,
): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<VoiceNativeE2eeState>("voice-native-e2ee-state", (e) => cb(e.payload));
}

export async function onVoiceNativeData(
  cb: (ev: VoiceNativeData) => void,
): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  // Rust serializes the enum with type=data_received and flat fields.
  return listen<VoiceNativeData & { type?: string }>(VOICE_NATIVE_DATA_EVENT, (e) =>
    cb({ topic: e.payload.topic ?? null, payload_b64: e.payload.payload_b64, sender: e.payload.sender ?? null }),
  );
}

export async function onVoiceNativeLocalShareFailed(
  cb: (ev: VoiceNativeLocalShareFailed) => void,
): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<VoiceNativeLocalShareFailed>(VOICE_NATIVE_LOCAL_SHARE_FAILED_EVENT, (e) =>
    cb(e.payload),
  );
}

/** `{ sender }` — fin de partage (unsubscribe, leave, fin de piste). */
export const VOICE_NATIVE_FRAME_STOPPED_EVENT = "voice-native-frame-stopped";

/** Share mute/volume changed in the engine; synchronize the main view and native PIP. */
export const VOICE_NATIVE_SHARE_AUDIO_EVENT = "voice-native-share-audio";

export interface VoiceNativeShareAudio {
  sender: string;
  muted: boolean;
  volume: number;
}

export async function onVoiceNativeShareAudio(
  cb: (ev: VoiceNativeShareAudio) => void,
): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<VoiceNativeShareAudio>(VOICE_NATIVE_SHARE_AUDIO_EVENT, (e) =>
    cb(e.payload),
  );
}

/** Native PIP state follows self-closing controls such as Home, right-click or Escape. */
export interface VoiceNativeFrameStopped {
  sender: string;
}

export interface VoiceNativeBinaryFrame {
  sender: string;
  width: number;
  height: number;
  jpeg: Uint8Array;
  receivedAt: number;
}

export function parseVoiceNativeVideoPacket(data: ArrayBuffer): VoiceNativeBinaryFrame | null {
  if (data.byteLength < 14) return null;
  const bytes = new Uint8Array(data);
  if (bytes[0] !== 0x53 || bytes[1] !== 0x56 || bytes[2] !== 0x46 || bytes[3] !== 0x31) return null;
  const view = new DataView(data);
  const senderLength = view.getUint16(4, true);
  const jpegOffset = 14 + senderLength;
  if (jpegOffset + 4 > data.byteLength) return null;
  const width = view.getUint32(6, true);
  const height = view.getUint32(10, true);
  if (!width || !height) return null;
  const sender = new TextDecoder().decode(bytes.subarray(14, jpegOffset));
  if (!sender) return null;
  // Reject malformed frames before handing them to ImageBitmap. This keeps a
  // bad/partial packet from repeatedly clearing the canvas and makes the
  // black-screen failure mode observable in logs instead of silent.
  const jpeg = bytes.subarray(jpegOffset);
  if (jpeg.length < 4 || jpeg[0] !== 0xff || jpeg[1] !== 0xd8 || jpeg[jpeg.length - 2] !== 0xff || jpeg[jpeg.length - 1] !== 0xd9) return null;
  return {
    sender,
    width,
    height,
    jpeg: jpeg.slice(),
    receivedAt: performance.now(),
  };
}

/**
 * Open binary local JPEG transport without JSON/base64.
 * Reserve Tauri IPC for small control events.
 */
/**
 * On Android, use internal sion-video requests when Chromium blocks
 * the local WebSocket. Each response carries the latest sequence and
 * new frames since the previous request, keeping the latest per sender.
 */
function lireImagesParRequetes(onFrame: (frame: VoiceNativeBinaryFrame) => void): () => void {
  let actif = true;
  let vu = 0;
  let premiere = true;
  const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
  void (async () => {
    while (actif) {
      try {
        const reponse = await fetch(`http://sion-video.localhost/?vu=${vu}`, { cache: "no-store" });
        const octets = await reponse.arrayBuffer();
        if (octets.byteLength < 8) { await pause(500); continue; }
        const vue = new DataView(octets);
        vu = Number(vue.getBigUint64(0, true));
        let position = 8;
        let recues = 0;
        while (position + 4 <= octets.byteLength) {
          const longueur = vue.getUint32(position, true);
          position += 4;
          const frame = parseVoiceNativeVideoPacket(octets.slice(position, position + longueur));
          position += longueur;
          if (!frame) continue;
          recues++;
          if (premiere) {
            premiere = false;
            console.info(`[Sion][partage-natif] première frame reçue (requêtes) ${frame.sender} ${frame.width}x${frame.height}`);
          }
          onFrame(frame);
        }
        // No new frame: wait roughly one source frame interval.
        if (recues === 0) await pause(40);
      } catch {
        await pause(500);
      }
    }
  })();
  return () => { actif = false; };
}

export async function connectVoiceNativeVideoStream(
  onFrame: (frame: VoiceNativeBinaryFrame) => void,
): Promise<() => void> {
  if (/Android/i.test(navigator.userAgent)) return lireImagesParRequetes(onFrame);
  const port = await tauriInvoke<number>("voice_native_video_port");
  if (!port) throw new Error("transport vidéo natif indisponible");
  const socket = new WebSocket(`ws://127.0.0.1:${port}`);
  socket.binaryType = "arraybuffer";
  let loggedFrame = false;
  let invalidPackets = 0;
  socket.onmessage = (event) => {
    // WebKitGTK has shipped versions that return Blob here even after
    // binaryType="arraybuffer". Accept both forms; otherwise Rust sends valid
    // frames but the canvas stays black with no visible error.
    const data = event.data;
    const consume = (bytes: ArrayBuffer) => {
      const frame = parseVoiceNativeVideoPacket(bytes);
      if (frame) {
        if (!loggedFrame) {
          loggedFrame = true;
          console.info(`[Sion][partage-natif] première frame reçue ${frame.sender} ${frame.width}x${frame.height} ${frame.jpeg.byteLength} o`);
        }
        onFrame(frame);
      } else if (invalidPackets++ < 3) {
        console.warn("[Sion][partage-natif] paquet vidéo invalide", bytes.byteLength);
      }
    };
    if (data instanceof ArrayBuffer) {
      consume(data);
    } else if (data && typeof (data as { arrayBuffer?: unknown }).arrayBuffer === "function") {
      // Cross-realm WebKit objects can fail `instanceof Blob`; feature-test
      // arrayBuffer instead so the binary payload is still consumed.
      void (data as Blob).arrayBuffer().then(consume).catch(() => {
        if (invalidPackets++ < 3) console.warn("[Sion][partage-natif] lecture Blob vidéo impossible");
      });
    } else if (invalidPackets++ < 3) {
      console.warn("[Sion][partage-natif] paquet vidéo non-binaire", typeof data);
    }
  };
  return () => {
    socket.onmessage = null;
    socket.close();
  };
}

export async function onVoiceNativeFrameStopped(
  cb: (ev: VoiceNativeFrameStopped) => void,
): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<VoiceNativeFrameStopped>(VOICE_NATIVE_FRAME_STOPPED_EVENT, (e) =>
    cb(e.payload),
  );
}

/** Map native quality strings to the frontend's LiveKit-compatible type. */
export function toConnectionQuality(q: string): ConnectionQuality {
  switch (q) {
    case "excellent":
    case "good":
    case "poor":
    case "lost":
      return q;
    default:
      return "unknown";
  }
}

/** Extract a Matrix user ID from @user:server[:device], matching ChannelItem's filter. */
export function matrixUserIdOf(identity: string): string {
  return identity.match(/^(@[^:]+:[^:]+)/)?.[1] ?? identity;
}

/**
 * Resolve the participant's room display name, then global name, then localpart.
 * Use map reads so every cursor packet can obtain a short name cheaply.
 */
export function resolveNativeDisplayName(identity: string, roomId: string | null): string {
  const userId = matrixUserIdOf(identity);
  try {
    const client = getMatrixClient();
    if (roomId) {
      const memberName = (client
        ? client.getRoom(roomId)?.getMember?.(userId)?.name
        : getRoomMemberInfo(roomId, userId).displayName)?.trim();
      if (memberName && !/^@[^:]+:[^:]+(?::.+)?$/.test(memberName)) return memberName;
    }
    if (client) {
      const globalName = client.getUser(userId)?.displayName;
      if (globalName && !/^@[^:]+:[^:]+(?::.+)?$/.test(globalName)) return globalName;
    }
  } catch { /* ignore — repli localpart ci-dessous */ }
  return userId.replace("@", "").split(":")[0] || identity;
}

export interface MatrixVoiceUserState {
  id: string;
  muted: boolean;
  deafened: boolean;
  /** Per-device state, with one call.member entry per known device. */
  devices?: { id: string; muted: boolean; deafened: boolean }[];
}

/**
 * Merge persistent Matrix call.member mute/deafen state with native participant state.
 * Missed data-channel broadcasts during join must not hide deafen for the whole call.
 * Use logical OR; membership expiry and heartbeats remove stale true values.
 * Return the original list reference when unchanged to avoid unnecessary renders.
 */
export function overlayMatrixVoiceState(
  participants: ParticipantInfo[],
  voiceUsers: MatrixVoiceUserState[],
): ParticipantInfo[] {
  if (voiceUsers.length === 0) return participants;
  const byUser = new Map(voiceUsers.map((u) => [u.id, u]));
  let touched = false;
  const out = participants.map((p) => {
    const u = byUser.get(matrixUserIdOf(p.identity));
    if (!u) return p;
    // Use this device's state: a muted desktop must not override the same
    // account's unmuted phone. Unknown Matrix devices add no state.
    const appareil = appareilDeIdentite(p.identity);
    const etat = u.devices?.length ? u.devices.find((d) => d.id === appareil) : u;
    if (!etat) return p;
    const isMuted = p.isMuted || etat.muted;
    const isDeafened = p.isDeafened || etat.deafened;
    if (isMuted === p.isMuted && isDeafened === p.isDeafened) return p;
    touched = true;
    return { ...p, isMuted, isDeafened };
  });
  return touched ? out : participants;
}
