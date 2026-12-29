/**
 * Phone: the videos of the memes kept in memory (blob).
 *
 * Read through its `sion-media` address, a video goes through the request
 * interception of the WebView at each playback: 240 to 390 ms before the first
 * picture, against ~60 ms from a blob (measured on a phone, for a 738 kB meme).
 * A meme played once therefore stays in memory, and those of the room are
 * preloaded when entering a voice room, on Wi-Fi only: on mobile data, they are
 * only loaded on demand.
 */
import * as core from "./matrixCore";
import { useAppStore } from "../stores/useAppStore";

/** Beyond this, the memes played least recently leave the cache. */
const OCTETS_MAX = 25 * 1024 * 1024;

const cache = new Map<string, { url: string; octets: number }>();
const enCours = new Map<string, Promise<string | null>>();
let total = 0;

async function adresse(mxc: string): Promise<string | null> {
  return core.urlMedia(mxc);
}

function ranger(mxc: string, blob: Blob): string {
  const url = URL.createObjectURL(blob);
  cache.set(mxc, { url, octets: blob.size });
  total += blob.size;
  // Map: insertion order = from the oldest to the most recent.
  for (const [cle, entree] of cache) {
    if (total <= OCTETS_MAX || cle === mxc) break;
    URL.revokeObjectURL(entree.url);
    cache.delete(cle);
    total -= entree.octets;
  }
  return url;
}

/** `blob:` URL of the meme, downloaded when needed (only once at a time). */
export async function urlMeme(mxc: string): Promise<string | null> {
  const deja = cache.get(mxc);
  if (deja) {
    // Moved to the front: it is the most recently played.
    cache.delete(mxc);
    cache.set(mxc, deja);
    return deja.url;
  }
  const attente = enCours.get(mxc);
  if (attente) return attente;
  const promesse = (async () => {
    const source = await adresse(mxc);
    if (!source) return null;
    const reponse = await fetch(source);
    if (!reponse.ok) return null;
    return ranger(mxc, await reponse.blob());
  })()
    .catch(() => null)
    .finally(() => enCours.delete(mxc));
  enCours.set(mxc, promesse);
  return promesse;
}

/** Mobile data (4G/5G) rather than Wi-Fi: Chromium tells it on Android. */
function surReseauMobile(): boolean {
  const connexion = (navigator as Navigator & { connection?: { type?: string } }).connection;
  return connexion?.type === "cellular";
}

async function precharger(): Promise<void> {
  if (surReseauMobile()) return;
  const { listMemes } = await import("./memeboardService");
  const memes = await listMemes().catch(() => []);
  let octets = 0;
  // One at a time: the preloading must not disturb the voice.
  for (const meme of memes) {
    if (!useAppStore.getState().connectedVoiceChannel) return;
    const url = await urlMeme(meme.mxcUrl);
    octets += url ? cache.get(meme.mxcUrl)?.octets ?? 0 : 0;
    if (octets >= OCTETS_MAX * 0.8) return;
  }
}

useAppStore.subscribe((etat, avant) => {
  if (etat.connectedVoiceChannel && !avant.connectedVoiceChannel) void precharger();
});
