// Memeboard: short videos that pop up for the whole voice room.
//
// Built like the soundboard, whose Matrix room it shares: the memes are
// `m.video` messages (or `m.image` for a GIF) marked `com.sion.meme`, which the
// soundboard, reading only `m.audio`, ignores. Same invitations, same
// moderation, no extra room to create.
//
// They are triggered through the data channel of the voice, like the
// soundboard. The meme shows inside Sion, in the foreground only
// (`useMemePopStore`); the import (cut, re-encoding) is done in the desktop
// client (GPUI).
import { findSoundboardRoom } from "./matrixService";
import * as core from "./matrixCore";
import { urlMeme } from "./memeCache";
import {
  bytesToB64,
  extendVoiceNativeSoundboardBadge,
  voiceNativePublishData,
} from "./voiceNativeService";
import { useAppStore } from "../stores/useAppStore";
import { useAuthStore } from "../stores/useAuthStore";
import { useMatrixStore } from "../stores/useMatrixStore";
import { useSettingsStore } from "../stores/useSettingsStore";
import { normaliserCategorie } from "../utils/categories";

export const MEMEBOARD_TOPIC = "sion-memeboard";

/** Longest duration of a meme: the same limit Rust imposes on the display. */
export const MEME_DUREE_MAX_MS = 10_000;

/**
 * Shortest delay between two memes of the same person. Applied when sending AND
 * when receiving: a modified client cannot flood the others.
 */
export const MEME_DELAI_MS = 5_000;

export interface MemeEntry {
  eventId: string;
  mxcUrl: string;
  /** Animated preview (WebP) for the grid; still picture otherwise. */
  apercuMxc: string | null;
  label: string;
  category: string;
  emoji: string | null;
  /** Volume multiplier of the meme itself, 1 = original level. */
  gain: number;
  durationMs: number | null;
  largeur: number | null;
  hauteur: number | null;
  senderId: string;
  timestamp: number;
}

/** All the memes of the room, newest first. */
export async function listMemes(): Promise<MemeEntry[]> {
  const salon = await findSoundboardRoom("vocal");
  if (!salon) return [];
  return (await core.memes(salon)).map((m) => ({ ...m, category: normaliserCategorie(m.category) }));
}

/** URL of a media; an mxc is resolved by the player itself. */
export function urlMedia(mxc: string): string | null {
  return mxc;
}

async function jouerLocalement(source: string, gain: number, emetteur: string | null): Promise<void> {
  // The meme shows inside Sion, in the foreground only. From memory (blob), the
  // video starts in ~60 ms instead of 240 to 390 ms through the media address
  // (`memeCache`).
  const url = source.startsWith("mxc://") ? await urlMeme(source) : source;
  if (!url) return;
  const { useMemePopStore } = await import("../stores/useMemePopStore");
  useMemePopStore.getState().montrer({ url, volume: gain * useSettingsStore.getState().memeboardVolume, emetteur });
}

/** Last meme of each person, for the flood delay. */
const derniers = new Map<string, number>();

function tropTot(qui: string, maintenant = Date.now()): boolean {
  const avant = derniers.get(qui);
  if (avant !== undefined && maintenant - avant < MEME_DELAI_MS) return true;
  derniers.set(qui, maintenant);
  return false;
}

/** Time left before the user can start a meme again, in ms. */
export function delaiRestantMs(maintenant = Date.now()): number {
  const moi = useMatrixStore.getState().currentUserId || "moi";
  const avant = derniers.get(moi);
  return avant === undefined ? 0 : Math.max(0, MEME_DELAI_MS - (maintenant - avant));
}

const encodeur = new TextEncoder();
const decodeur = new TextDecoder();

/**
 * Triggers a meme: for oneself, and for the whole voice room.
 *
 * Returns false when the flood delay has not elapsed: the panel says so rather
 * than suggesting a failure.
 */
export async function declencherMeme(meme: MemeEntry): Promise<boolean> {
  const moi = useMatrixStore.getState().currentUserId || "moi";
  if (tropTot(moi)) return false;
  const source = urlMedia(meme.mxcUrl);
  if (!source) throw new Error("URL du meme introuvable");
  const nom = useAuthStore.getState().credentials?.displayName || moi;
  // One's own display first: the network must not delay the person who presses.
  // Nothing is shown when deafened.
  await jouerLocalement(source, meme.gain, nom);
  if (useAppStore.getState().connectedVoiceChannel) {
    // `emoji` and a duration always as a number: Rust derives from them the 🎬
    // badge that the sender sets on itself, the peers setting it on their side.
    const paquet = encodeur.encode(JSON.stringify({
      mxc: meme.mxcUrl,
      emoji: "🎬",
      gain: meme.gain,
      duration: Math.min(meme.durationMs ?? MEME_DUREE_MAX_MS, MEME_DUREE_MAX_MS),
    }));
    await voiceNativePublishData(MEMEBOARD_TOPIC, bytesToB64(paquet));
  }
  return true;
}

/**
 * Meme received from a peer through the data channel.
 *
 * Deafened, nothing at all, neither picture nor sound: no need to fetch the
 * video for nothing.
 */
export async function recevoirMeme(payload: Uint8Array, emetteur: string, nom: string): Promise<void> {
  const reglages = useSettingsStore.getState();
  if (!reglages.memeboardEnabled || useAppStore.getState().isDeafened) return;
  if (tropTot(emetteur)) return;
  let donnees: { mxc?: string; gain?: number; duration?: number | null };
  try {
    donnees = JSON.parse(decodeur.decode(payload));
  } catch {
    return;
  }
  if (!donnees.mxc?.startsWith("mxc://")) return;
  const source = urlMedia(donnees.mxc);
  if (!source) return;
  const gain = typeof donnees.gain === "number" && Number.isFinite(donnees.gain)
    ? Math.max(0, Math.min(3, donnees.gain))
    : 1;
  await jouerLocalement(source, gain, nom);
  // The ring of the sender is animated in the list of the room, as for a sound.
  const duree = typeof donnees.duration === "number" ? donnees.duration : MEME_DUREE_MAX_MS;
  void extendVoiceNativeSoundboardBadge(emetteur, Math.min(duree, MEME_DUREE_MAX_MS), "🎬")
    .catch(() => { /* badge accessoire */ });
}

/** Renames a meme or changes its emoji. */
export async function modifierMeme(eventId: string, label: string, emoji: string | null, categorie?: string): Promise<void> {
  return core.modifierMeme(eventId, label, emoji, categorie === undefined ? undefined : normaliserCategorie(categorie), await bibliothequeRequise());
}

/** Deletes a meme (Matrix redaction): the author, or a moderator. */
export async function supprimerMeme(eventId: string): Promise<void> {
  return core.supprimerDuSoundboard(eventId, await bibliothequeRequise());
}

/**
 * Removes all the memes from the screen: the memeboard has just been turned
 * off.
 */
export async function arreterMemes(): Promise<void> {
  const { useMemePopStore } = await import("../stores/useMemePopStore");
  useMemePopStore.getState().vider();
}

/** For the tests only: forgets the flood delays. */
export function __reinitialiserDelais(): void {
  derniers.clear();
}

async function bibliothequeRequise(): Promise<string> {
  const id = await findSoundboardRoom("vocal");
  if (!id) throw new Error("spaces.noLibrary");
  return id;
}
