import i18n from "../i18n";
import { formatBytes } from "../utils/formatBytes";
import { getSharedAudioContext } from "./audioContext";
import { playNativePcm, playNativeTone } from "./nativeAudioPlayback";
import { audioBufferToNativePcm } from "./nativeAudioPcm";
import { findSoundboardRoom } from "./matrixService";
import * as core from "./matrixCore";
import { voiceNativePublishData, extendVoiceNativeSoundboardBadge, bytesToB64 } from "./voiceNativeService";
import { useAppStore } from "../stores/useAppStore";

export interface SoundEntry {
  eventId: string;
  mxcUrl: string;
  label: string;
  category: string;
  emoji: string | null;
  body: string;
  mimetype: string;
  size: number;
  duration: number | null;
  senderId: string;
  timestamp: number;
  /** Per-sound gain multiplier (1.0 = original level, 2.0 = +6 dB, etc.).
   *  Stored in the Matrix metadata so every viewer applies the same boost.
   *  Defaults to 1.0 for sounds uploaded before this field existed. */
  gain: number;
  /**
   * Reference voice: exact transcription of the excerpt. The models that
   * require it find it there without the user typing it again.
   */
  refText: string | null;
  /** Reference voice: portrait (mxc) shown in the gallery. */
  avatarUrl: string | null;
  /**
   * "voice" = reference excerpt for the synthesis, never listed among the
   * playable sounds. The name of the category cannot serve as a marker: the
   * user can change it freely.
   */
  kind: "sound" | "voice";
  /**
   * Associated audio.cpp model: the one chosen for a reference voice, the one
   * that made the clip for a generated sound. For information only, the
   * generation may use another one. Null for everything published before the
   * field existed.
   */
  ttsModel: string | null;
}

export const SOUNDBOARD_MAX_FILE_SIZE = 1024 * 1024; // 1 MB
export const SOUNDBOARD_MAX_DURATION_MS = 20_000; // 20s
const AFK_LIKE_TOPIC = "sion-soundboard"; // data-channel topic for broadcasts

// Custom field namespace in m.audio content

/**
 * Returns all sound entries from the soundboard room.
 */
export async function listSounds(): Promise<SoundEntry[]> {
  const salon = await findSoundboardRoom("vocal");
  return salon ? core.sons(salon) : [];
}

export async function getSoundboardRoomId(): Promise<string | null> {
  return findSoundboardRoom("vocal");
}

/**
 * Uploads a sound file + sends the m.audio message with custom soundboard
 * metadata. Returns the Matrix event id of the sent message.
 */
export async function uploadSound(
  file: File,
  label: string,
  category: string,
  emoji: string | null,
  gain: number = 1.0,
  /**
   * Filled in for a TTS reference excerpt: marks the sound as a voice and
   * carries its own metadata.
   */
  voice?: { refText?: string; avatar?: string },
  /**
   * audio.cpp model to remember, for a voice as well as for a generated sound.
   */
  ttsModel?: string,
): Promise<{ eventId: string; mxcUrl: string; duration: number | null }> {
  const bibliotheque = await bibliothequeRequise();
  if (file.size > SOUNDBOARD_MAX_FILE_SIZE) {
    throw new Error(i18n.t("soundboard.fileTooLarge", { size: formatBytes(SOUNDBOARD_MAX_FILE_SIZE) }));
  }
  if (!file.type.startsWith("audio/")) throw new Error(i18n.t("soundboard.errorNotAudio"));
  const duree = await probeDuration(file).catch(() => null);
  if (duree !== null && duree > SOUNDBOARD_MAX_DURATION_MS) {
    throw new Error(i18n.t("soundboard.tooLong", { seconds: Math.round(SOUNDBOARD_MAX_DURATION_MS / 1000) }));
  }
  return core.ajouterSon(file, label, category, emoji, gain, voice, ttsModel, duree, bibliotheque);
}

function probeDuration(file: File): Promise<number> {
  return new Promise((resolve, reject) => {
    const url = URL.createObjectURL(file);
    const audio = new Audio();
    audio.preload = "metadata";
    audio.onloadedmetadata = () => {
      URL.revokeObjectURL(url);
      // Matrix requires an integer for info.duration (js_int::Int). Float
      // durations (2384.5ms) get rejected with M_BAD_JSON.
      resolve(Math.round(audio.duration * 1000));
    };
    audio.onerror = () => {
      URL.revokeObjectURL(url);
      reject(new Error("Could not probe audio"));
    };
    audio.src = url;
  });
}

// ---- Playback ----

const blobCache = new Map<string, string>(); // mxc → blob URL (bounded LRU)
const blobRequests = new Map<string, Promise<string>>();

/**
 * Limit of the sound cache. Each entry holds the BYTES of the file (not only a
 * URL): a soundboard of 200 sounds listened to would keep hundreds of megabytes
 * for nothing. Beyond it, the oldest entry is revoked: a sound played again is
 * downloaded again, at a negligible cost.
 */
const BLOB_CACHE_MAX = 24;

export async function resolveBlobUrl(mxcUrl: string): Promise<string> {
  const cached = blobCache.get(mxcUrl);
  if (cached) {
    // LRU refresh: the entry becomes the most recent again.
    blobCache.delete(mxcUrl);
    blobCache.set(mxcUrl, cached);
    return cached;
  }
  const pending = blobRequests.get(mxcUrl);
  if (pending) return pending;
  const request = downloadBlobUrl(mxcUrl).finally(() => blobRequests.delete(mxcUrl));
  blobRequests.set(mxcUrl, request);
  return request;
}

async function downloadBlobUrl(mxcUrl: string): Promise<string> {
  // The core downloads (with authentication) and serves the sound through
  // sion-media.
  const url = await core.urlMedia(mxcUrl);
  if (!url) throw new Error("Cannot resolve mxc URL");
  const res = await fetch(url);
  if (!res.ok) throw new Error(`Fetch failed: ${res.status}`);
  return garderEnCache(mxcUrl, URL.createObjectURL(await res.blob()));
}

/** Caches a sound; LRU eviction: the oldest leaves, its URL is revoked. */
function garderEnCache(mxcUrl: string, blobUrl: string): string {
  const previous = blobCache.get(mxcUrl);
  if (previous && previous !== blobUrl) URL.revokeObjectURL(previous);
  blobCache.set(mxcUrl, blobUrl);
  while (blobCache.size > BLOB_CACHE_MAX) {
    const oldest = blobCache.keys().next().value;
    if (oldest === undefined || oldest === mxcUrl) break;
    const old = blobCache.get(oldest);
    blobCache.delete(oldest);
    if (old) URL.revokeObjectURL(old);
  }
  return blobUrl;
}

export function invalidateSoundCache(mxcUrl: string): void {
  const cached = blobCache.get(mxcUrl);
  if (cached) {
    URL.revokeObjectURL(cached);
    blobCache.delete(mxcUrl);
  }
}

/**
 * Edits a sound's metadata (label/category/emoji) by sending an m.replace
 * event. The original event id is preserved so hotkey bindings remain valid.
 */
export async function editSound(
  original: SoundEntry,
  label: string,
  category: string,
  emoji: string | null,
  gain: number = original.gain,
  /**
   * Fields specific to the reference voices. Leaving out a key keeps it
   * unchanged; passing null erases it.
   */
  voice?: { refText?: string | null; avatar?: string | null },
): Promise<void> {
  return core.modifierSon(original.eventId, label, category, emoji, gain, voice ?? {}, await bibliothequeRequise());
}

export async function deleteSound(eventId: string): Promise<void> {
  return core.supprimerDuSoundboard(eventId, await bibliothequeRequise());
}

let playbackVolume = 0.2;
export function setPlaybackVolume(v: number) {
  playbackVolume = Math.max(0, Math.min(1, v));
}

/** Allowed range for the per-sound gain multiplier. 0–3 covers "mute" up to
 *  +9.5 dB, which is enough headroom for very quiet uploads while staying
 *  safe with the limiter behind it. */
export const SOUND_GAIN_MIN = 0;
export const SOUND_GAIN_MAX = 3;
export const SOUND_GAIN_DEFAULT = 1;
function clampGain(v: number): number {
  if (!Number.isFinite(v)) return SOUND_GAIN_DEFAULT;
  return Math.max(SOUND_GAIN_MIN, Math.min(SOUND_GAIN_MAX, v));
}

/**
 * PCM 48 kHz mono decoding for the native path, converted once and for all to
 * the playback format. The linear resampling is enough: the clips are limited
 * to 20 s and WebRTC receives the final PCM without a real-time IPC stream.
 * Also returns the duration really decoded (ms), the only truth available when
 * the Matrix metadata of the sound is missing or wrong. Exported so that the
 * feedback cues (microphone) take the same path as the soundboard during a
 * call.
 */
export async function decodeNativeSoundboardPcm(url: string): Promise<{ pcmB64: string; durationMs: number | null }> {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`Sound decode failed: ${response.status}`);
  const encoded = await response.arrayBuffer();
  const decoded = await getSharedAudioContext().decodeAudioData(encoded);
  return {
    pcmB64: bytesToB64(audioBufferToNativePcm(decoded)),
    durationMs: Number.isFinite(decoded.duration) ? Math.round(decoded.duration * 1000) : null,
  };
}

async function playSoundNative(url: string, gain: number): Promise<number | null> {
  const { pcmB64, durationMs } = await decodeNativeSoundboardPcm(url);
  await playNativePcm(pcmB64, { gain: playbackVolume * clampGain(gain) }).ready;
  return durationMs;
}

/**
 * Plays the sound locally with the per-sound gain applied. Used both for
 * user-initiated plays and for handling remote broadcasts.
 *
 * Returns the duration really played (ms), or `null` when it cannot be measured:
 * the callers use it to broadcast an honest payload and to set the deadline of
 * the badge on the playback, not on the arrival of the packet.
 */
export async function playSoundLocal(mxcUrl: string, gain: number = 1.0): Promise<number | null> {
  // Respect the deafen state — if the user is sourdine, they don't want to
  // hear anything, including their own soundboard triggers. Broadcast still
  // happens independently so other participants hear it.
  if (useAppStore.getState().isDeafened) return null;

  const url = await resolveBlobUrl(mxcUrl);
  return playSoundNative(url, gain);
}

const afkEncoder = new TextEncoder();
const afkDecoder = new TextDecoder();

/**
 * Fallback when the duration of the sound is not known (failed upload probe,
 * missing metadata): mirror of `BADGE_DEFAULT_MS` in Rust.
 */
export const SOUNDBOARD_BADGE_DEFAULT_MS = 3_000;
/**
 * Safety limit: an absurd duration must not freeze a ring for the session.
 * Mirror of `BADGE_MAX_MS` in Rust.
 */
export const SOUNDBOARD_BADGE_MAX_MS = 60_000;

/**
 * Normalises the duration announced in a badge payload: 0/missing → fallback,
 * beyond the limit → limit. JS mirror of `sane_badge_ms` (voice_native.rs).
 */
export function resolveBadgeDurationMs(durationMs: number | null | undefined): number {
  if (typeof durationMs !== "number" || !Number.isFinite(durationMs) || durationMs <= 0) {
    return SOUNDBOARD_BADGE_DEFAULT_MS;
  }
  return Math.min(Math.round(durationMs), SOUNDBOARD_BADGE_MAX_MS);
}

/**
 * Broadcasts a play command to all participants in the currently connected
 * LiveKit voice channel. Does nothing if not connected. Remote peers decide
 * whether to play based on their own settings.
 *
 * The payload carries the emoji (fallback "🔊") and duration so receivers can
 * render a "now playing" badge on the sender's avatar without having to resolve
 * the sound from their local soundboard cache first.
 *
 * `durationMs` must be the duration **really played** (`playSoundLocal` returns
 * it): the Matrix metadata may be missing or wrong, and it decides when the
 * ring ends for everyone.
 */
export function broadcastSound(mxcUrl: string, emoji: string | null, durationMs: number | null, gain: number = 1.0): void {
  const resolvedEmoji = emoji || "🔊";
  const resolvedDuration = resolveBadgeDurationMs(durationMs);
  const payload = afkEncoder.encode(JSON.stringify({
    mxc: mxcUrl,
    emoji: resolvedEmoji,
    duration: resolvedDuration,
    // Sender ships the gain so receivers don't need to look up the sound
    // metadata locally (avoids a race where the receiver hasn't synced
    // the latest m.replace edit yet). Defaults sender-side to the
    // SoundEntry.gain for the played sound.
    gain,
  }));
  // The local badge is set in Rust (the data channel does not come back to the
  // sender).
  voiceNativePublishData(AFK_LIKE_TOPIC, bytesToB64(payload)).catch((err) => {
    console.warn("[Sion] soundboard broadcast natif failed:", err);
  });
}

export const SOUNDBOARD_TOPIC = AFK_LIKE_TOPIC;

/**
 * Handles a data-channel payload for the soundboard topic. Called by the native
 * data-channel relay (`useLiveKit` → `voice-native-data`).
 *
 * Rust sets the badge when the packet arrives, so **before** this client has
 * downloaded, decoded and queued the clip: the deadline is pushed back to the
 * duration really measured when the playback starts, so that the ring ends with
 * the sound and not with the startup latency.
 */
export async function handleRemoteBroadcast(payload: Uint8Array, senderIdentity: string): Promise<void> {
  try {
    const data = JSON.parse(afkDecoder.decode(payload)) as { mxc?: string; emoji?: string; duration?: number; gain?: number };
    if (!data.mxc) return;
    // The "now playing" badge is set by the Rust engine on reception.
    const { useSettingsStore } = await import("../stores/useSettingsStore");
    if (!useSettingsStore.getState().soundboardEnabled) return;
    // Older senders may not include `gain` — default to 1.0 (no boost).
    const measuredMs = await playSoundLocal(data.mxc, typeof data.gain === "number" ? data.gain : 1.0);
    if (senderIdentity) {
      await extendVoiceNativeSoundboardBadge(
        senderIdentity,
        resolveBadgeDurationMs(measuredMs ?? data.duration),
        data.emoji || "🔊",
      ).catch(() => { /* best-effort badge: the playback itself succeeded */ });
    }
  } catch (err) {
    console.warn("[Sion] soundboard remote play failed:", err);
  }
}

/**
 * Plays a short error buzzer (used when a sound has been redacted).
 */
export function playErrorBuzzer(): void {
  if (useAppStore.getState().isDeafened) return;
  playNativeTone([{ freq: 220, endFreq: 80, start: 0, dur: 0.4 }], "sawtooth", 0.15);
}

async function bibliothequeRequise(): Promise<string> {
  const id = await findSoundboardRoom("vocal");
  if (!id) throw new Error("spaces.noLibrary");
  return id;
}
