/**
 * What the interface reads SYNCHRONOUSLY, during the render (`getRoomMembers`,
 * `getUserPowerLevel`, `getPinnedEventIds`…), while the Rust core only answers
 * through IPC. Each reading returns the last known value and, when it is
 * missing or old, starts a request in the background; the arrival of an answer
 * notifies the store (`surChangement`), which triggers a redraw.
 */
import type { DetailsSalon } from "./matrixCore";
import type { Channel } from "../types/matrix";
import type { SionMemberVersion } from "./matrixService";

/** Beyond this, a value is asked for again at the next reading. */
const FRAICHEUR_MS = 30_000;

type Entree<T> = { valeur: T; date: number };

const details = new Map<string, Entree<DetailsSalon>>();
const versions = new Map<string, Entree<SionMemberVersion[]>>();
const epingles = new Map<string, string[]>();
let salons = new Map<string, Channel>();
let salonAdminConnu: Entree<string | null> | null = null;
const enCours = new Map<string, symbol>();
let generation = 0;
const SALONS_MAX = 128;

let prevenir: () => void = () => {};

/** The store subscribes to it to redraw when a value arrives. */
export function surChangement(rappel: () => void): void {
  prevenir = rappel;
}

export function vider(): void {
  generation++;
  enCours.clear();
  details.clear();
  versions.clear();
  epingles.clear();
  salons = new Map();
  salonAdminConnu = null;
}

function perimee<T>(e: Entree<T> | null | undefined): boolean {
  return !e || Date.now() - e.date > FRAICHEUR_MS;
}

/**
 * Starts a request, one at a time per key. `requete` returns true when the
 * value has changed: only then is the interface notified. Each notification
 * redraws ALL the messages (`pinnedVersion` counter, read by each of them); the
 * periodic reading of the members, versions or admins, nearly always identical,
 * would otherwise freeze the interface 200 to 400 ms every 30 s.
 */
function demander(cle: string, requete: (actuelle: () => boolean) => Promise<boolean>): void {
  if (enCours.has(cle)) return;
  const session = generation;
  const demande = Symbol(cle);
  enCours.set(cle, demande);
  const actuelle = () => generation === session && enCours.get(cle) === demande;
  requete(actuelle)
    .then((change) => {
      if (actuelle() && change) prevenir();
    })
    .catch((e) => console.warn(`[Sion][rust] ${cle} :`, e))
    .finally(() => { if (enCours.get(cle) === demande) enCours.delete(cle); });
}

/** Stores a value; true when it differs from the previous one. */
function ranger<T>(carte: Map<string, Entree<T>>, cle: string, valeur: T): boolean {
  const avant = carte.get(cle);
  carte.delete(cle);
  carte.set(cle, { valeur, date: Date.now() });
  while (carte.size > SALONS_MAX) carte.delete(carte.keys().next().value!);
  return !avant || JSON.stringify(avant.valeur) !== JSON.stringify(valeur);
}

/** Members and levels of a room, last known value. */
export function detailsSalon(salon: string): DetailsSalon | undefined {
  const e = details.get(salon);
  if (perimee(e)) {
    demander(`details:${salon}`, async (actuelle) => {
      const { detailsSalon: lire } = await import("./matrixCore");
      const valeur = await lire(salon);
      return actuelle() ? ranger(details, salon, valeur) : false;
    });
  }
  return e?.valeur;
}

/**
 * To call after an action that changes the members or the levels. The value is
 * read again but kept, for comparison: erasing it made each reading pass for a
 * change, and the panel of the members, which reads every 15 s, redrew all the
 * messages each time.
 */
export function oublierDetails(salon: string): void {
  const e = details.get(salon);
  if (e) e.date = 0;
  detailsSalon(salon);
}

export function versionsSalon(salon: string): SionMemberVersion[] {
  const e = versions.get(salon);
  if (perimee(e)) {
    demander(`versions:${salon}`, async (actuelle) => {
      const { versionsSalon: lire } = await import("./matrixCore");
      const valeur = await lire(salon);
      return actuelle() ? ranger(versions, salon, valeur) : false;
    });
  }
  return e?.valeur ?? [];
}

/** Pinned messages, kept up to date by the threads the core publishes. */
export function definirEpingles(salon: string, ids: string[]): boolean {
  const avant = epingles.get(salon);
  if (avant && avant.length === ids.length && avant.every((id, i) => id === ids[i])) return false;
  epingles.set(salon, ids);
  return true;
}

export function epinglesSalon(salon: string): string[] {
  return epingles.get(salon) ?? [];
}

/** List of the rooms published by the core. */
export function definirSalons(liste: Channel[]): void {
  salons = new Map(liste.map((c) => [c.id, c]));
}

/** Administration room (`findAdminRoom`), last known value. */
export function salonAdmin(): string | null {
  if (perimee(salonAdminConnu)) {
    demander("salon-admin", async (actuelle) => {
      const { salonAdmin: lire } = await import("./matrixCore");
      const valeur = await lire();
      if (!actuelle()) return false;
      const change = !salonAdminConnu || salonAdminConnu.valeur !== valeur;
      salonAdminConnu = { valeur, date: Date.now() };
      return change;
    });
  }
  return salonAdminConnu?.valeur ?? null;
}

/** Known joined rooms (id → room). */
export function salonsConnus(): Channel[] {
  return [...salons.values()];
}

/** Members and levels of a room, FRESH (waits for the answer of the core). */
export async function detailsFrais(salon: string): Promise<DetailsSalon> {
  const session = generation;
  const { detailsSalon: lire } = await import("./matrixCore");
  const valeur = await lire(salon);
  if (session === generation) ranger(details, salon, valeur);
  return valeur;
}
