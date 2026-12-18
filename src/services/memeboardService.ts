// Memeboard — de courtes vidéos qui surgissent par-dessus l'écran de tout le
// salon vocal, jeux compris.
//
// Calquée sur la soundboard, dont elle partage le salon Matrix : les memes y
// sont des messages `m.video` (ou `m.image` pour un GIF) marqués
// `com.sion.meme`, que la soundboard — qui ne lit que les `m.audio` — ignore.
// Mêmes invitations, même modération, aucun salon de plus à créer.
//
// Le déclenchement passe par le canal de données de la voix, comme la
// soundboard. Le meme s'affiche dans Sion, au premier plan seulement
// (`useMemePopStore`) ; l'import (découpe, réencodage) se fait dans le client
// bureau (GPUI).
import { findSoundboardRoom, getMatrixClient, mxcToHttp } from "./matrixService";
import * as core from "./matrixCore";
import { moteurRust } from "./moteur";
import { urlMeme } from "./memeCache";
import { fetchSoundboardMessages } from "./soundboardService";
import {
  bytesToB64,
  extendVoiceNativeSoundboardBadge,
  voiceNativePublishData,
} from "./voiceNativeService";
import { useAppStore } from "../stores/useAppStore";
import { useSettingsStore } from "../stores/useSettingsStore";
import { normaliserCategorie } from "../utils/categories";

export const MEMEBOARD_TOPIC = "sion-memeboard";
const NAMESPACE = "com.sion.meme";

/** Durée maximale d'un meme — la même borne qu'impose Rust à l'affichage. */
export const MEME_DUREE_MAX_MS = 10_000;

/** Délai minimal entre deux memes d'une même personne. Appliqué à l'envoi ET
 *  à la réception : un client modifié ne peut pas inonder les autres. */
export const MEME_DELAI_MS = 5_000;

export interface MemeEntry {
  eventId: string;
  mxcUrl: string;
  /** Aperçu animé (WebP) pour la grille ; image fixe à défaut. */
  apercuMxc: string | null;
  label: string;
  category: string;
  emoji: string | null;
  /** Multiplicateur de volume propre au meme, 1 = niveau d'origine. */
  gain: number;
  durationMs: number | null;
  largeur: number | null;
  hauteur: number | null;
  senderId: string;
  timestamp: number;
}

interface ContenuMeme {
  msgtype?: string;
  body?: string;
  url?: string;
  info?: {
    duration?: number;
    w?: number;
    h?: number;
    thumbnail_url?: string;
  };
  [NAMESPACE]?: {
    label?: string;
    category?: string;
    emoji?: string | null;
    gain_pct?: number;
  };
  "m.relates_to"?: { rel_type?: string };
}

function lireMeme(ev: {
  getId: () => string | undefined;
  getContent: () => ContenuMeme;
  getSender: () => string | null;
  getTs: () => number;
}): MemeEntry | null {
  const id = ev.getId();
  if (!id) return null;
  const contenu = ev.getContent();
  const meta = contenu[NAMESPACE];
  if (!meta || !contenu.url?.startsWith("mxc://")) return null;
  if (contenu["m.relates_to"]?.rel_type === "m.replace") return null;
  const gain = typeof meta.gain_pct === "number" && Number.isFinite(meta.gain_pct)
    ? Math.max(0, Math.min(3, meta.gain_pct / 100))
    : 1;
  return {
    eventId: id,
    mxcUrl: contenu.url,
    apercuMxc: contenu.info?.thumbnail_url ?? null,
    label: meta.label || contenu.body || "meme",
    category: normaliserCategorie(meta.category),
    emoji: meta.emoji || null,
    gain,
    durationMs: contenu.info?.duration ?? null,
    largeur: contenu.info?.w ?? null,
    hauteur: contenu.info?.h ?? null,
    senderId: ev.getSender() || "",
    timestamp: ev.getTs() || 0,
  };
}

/** Tous les memes du salon, du plus récent au plus ancien. */
export async function listMemes(): Promise<MemeEntry[]> {
  if (moteurRust()) {
    const salon = await findSoundboardRoom("vocal");
    if (!salon) return [];
    return (await core.memes(salon)).map((m) => ({ ...m, category: normaliserCategorie(m.category) }));
  }
  const client = getMatrixClient();
  if (!client) return [];
  const roomId = await findSoundboardRoom("vocal");
  if (!roomId) return [];
  const room = client.getRoom(roomId);
  if (!room) return [];
  const evenements = await fetchSoundboardMessages(client, room);
  const memes: MemeEntry[] = [];
  for (const ev of evenements) {
    const meme = lireMeme(ev as never);
    if (meme) memes.push(meme);
  }
  return memes.sort((a, b) => b.timestamp - a.timestamp);
}

/** URL que Rust rapatrie puis donne à ffmpeg — jamais passée à ffmpeg telle
 *  quelle, voir `lecteur_video::ramener_en_local`. */
export function urlMedia(mxc: string): string | null {
  if (moteurRust()) {
    // Le lecteur natif résout lui-même un mxc par le cœur.
    return mxc;
  }
  return mxcToHttp(mxc);
}

async function jouerLocalement(source: string, gain: number, emetteur: string | null): Promise<void> {
  // Pas de fenêtre système par-dessus les autres applis : le meme s'affiche
  // dans Sion, au premier plan seulement. Depuis la mémoire (blob), la vidéo
  // démarre en ~60 ms au lieu de 240 à 390 ms par l'adresse média (`memeCache`).
  const url = source.startsWith("mxc://") ? await urlMeme(source) : source;
  if (!url) return;
  const { useMemePopStore } = await import("../stores/useMemePopStore");
  useMemePopStore.getState().montrer({ url, volume: gain * useSettingsStore.getState().memeboardVolume, emetteur });
}

/** Dernier meme de chaque personne, pour le délai anti-rafale. */
const derniers = new Map<string, number>();

function tropTot(qui: string, maintenant = Date.now()): boolean {
  const avant = derniers.get(qui);
  if (avant !== undefined && maintenant - avant < MEME_DELAI_MS) return true;
  derniers.set(qui, maintenant);
  return false;
}

/** Temps restant avant de pouvoir relancer un meme soi-même, en ms. */
export function delaiRestantMs(maintenant = Date.now()): number {
  const moi = getMatrixClient()?.getUserId() || "moi";
  const avant = derniers.get(moi);
  return avant === undefined ? 0 : Math.max(0, MEME_DELAI_MS - (maintenant - avant));
}

const encodeur = new TextEncoder();
const decodeur = new TextDecoder();

/**
 * Déclenche un meme : chez soi, et chez tout le salon vocal.
 *
 * Rend faux quand le délai anti-rafale n'est pas écoulé — le panneau le dit
 * plutôt que de laisser croire à une panne.
 */
export async function declencherMeme(meme: MemeEntry): Promise<boolean> {
  const client = getMatrixClient();
  const moi = client?.getUserId() || "moi";
  if (tropTot(moi)) return false;
  const source = urlMedia(meme.mxcUrl);
  if (!source) throw new Error("URL du meme introuvable");
  const nom = client?.getUser(moi)?.displayName || moi;
  // Sa propre fenêtre d'abord : le réseau ne doit pas retarder celui qui
  // appuie. Rust ignore la demande en sourdine.
  await jouerLocalement(source, meme.gain, nom);
  if (useAppStore.getState().connectedVoiceChannel) {
    // `emoji` et une durée toujours chiffrée : Rust en tire le badge 🎬 que
    // l'émetteur se pose à lui-même, les pairs le posant de leur côté.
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
 * Meme reçu d'un pair par le canal de données.
 *
 * En sourdine, rien du tout — ni image ni son : Rust le vérifie aussi, mais
 * inutile de rapatrier la vidéo pour rien.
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
  // Le rond de l'expéditeur s'anime dans la liste du salon, comme pour un son.
  const duree = typeof donnees.duration === "number" ? donnees.duration : MEME_DUREE_MAX_MS;
  void extendVoiceNativeSoundboardBadge(emetteur, Math.min(duree, MEME_DUREE_MAX_MS), "🎬")
    .catch(() => { /* badge accessoire */ });
}

/** Renomme un meme ou change son emoji — cœur Rust seulement. */
export async function modifierMeme(eventId: string, label: string, emoji: string | null, categorie?: string): Promise<void> {
  if (!moteurRust()) throw new Error("Édition des memes réservée au moteur Rust");
  return core.modifierMeme(eventId, label, emoji, categorie === undefined ? undefined : normaliserCategorie(categorie), await bibliothequeRequise());
}

/** Supprime un meme (rédaction Matrix) — l'auteur, ou un modérateur. */
export async function supprimerMeme(eventId: string): Promise<void> {
  if (moteurRust()) {
    return core.supprimerDuSoundboard(eventId, await bibliothequeRequise());
  }
  const client = getMatrixClient();
  if (!client) throw new Error("Matrix client not initialized");
  const roomId = await findSoundboardRoom("vocal");
  if (!roomId) throw new Error("Soundboard room not created");
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  await (client as any).redactEvent(roomId, eventId);
}

/** Retire tous les memes à l'écran — la memeboard vient d'être coupée. */
export async function arreterMemes(): Promise<void> {
  const { useMemePopStore } = await import("../stores/useMemePopStore");
  useMemePopStore.getState().vider();
}

/** Réservé aux tests : oublie les délais anti-rafale. */
export function __reinitialiserDelais(): void {
  derniers.clear();
}

async function bibliothequeRequise(): Promise<string> {
  const id = await findSoundboardRoom("vocal");
  if (!id) throw new Error("spaces.noLibrary");
  return id;
}
