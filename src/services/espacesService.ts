import * as core from "./matrixCore";
import { inviteUser, setRoomAvatar, setRoomName, setRoomTopic } from "./matrixService";
import { useEspacesStore } from "../stores/useEspacesStore";
import { useMatrixStore } from "../stores/useMatrixStore";
import { adresseEspace, salonCommun } from "../utils/espaces";
import type { Channel } from "../types/matrix";

const bibliothequesCreees = new Map<string, string>();
const creationsBibliotheques = new Map<string, Promise<{ roomId: string; alreadyExisted: boolean; invitedCount: number; echecs: string[] }>>();
export const espaceSelectionne = (id = useEspacesStore.getState().espaceActif): Channel | undefined => {
  return useMatrixStore.getState().channels.find((c) => c.isSpace && c.id === id);
};
export async function lireEtat(salon: string, type: string, cle = ""): Promise<Record<string, unknown> | undefined> {
  return (await core.etats(salon, type)).find((e) => e.stateKey === cle)?.content;
}
export async function envoyerEtat(salon: string, type: string, contenu: Record<string, unknown>, cle = "") {
  await core.envoyerEtat(salon, type, cle, contenu);
  if (type === "m.space.child") viderDecouvertesEspaces();
}
export async function responsables(espace: string): Promise<boolean> {
  const d = await core.detailsSalon(espace); return d.moi >= d.niveauEtat;
}
export async function verifierResponsable(espace: string) {
  if (!await responsables(espace)) throw new Error("spaces.permissionDenied");
}
export async function administrateurEspace(espace: string): Promise<boolean> {
  return (await core.detailsSalon(espace)).moi >= 100;
}
export function serveursVia(salon: string): string[] {
  const ch = useMatrixStore.getState().channels.find((c) => c.id === salon);
  const candidats = [useMatrixStore.getState().currentUserId, ...(ch?.voiceUsers ?? []).map((u) => u.id)];
  const domaines = candidats.filter((id): id is string => !!id).map((id) => id.slice(id.indexOf(":") + 1));
  return [...new Set(domaines)].slice(0, 3);
}
export function lienEspace(espace: string, via = serveursVia(espace)) {
  const query = new URLSearchParams(); via.forEach((s) => query.append("via", s));
  return `https://matrix.to/#/${encodeURIComponent(espace)}${query.size ? `?${query}` : ""}`;
}
export interface SalonHierarchie {
  room_id: string; name?: string; topic?: string; avatar_url?: string; room_type?: string;
  join_rule?: string; allowed_room_ids?: string[];
  children_state?: { type: string; state_key: string; content: { via?: string[]; suggested?: boolean } }[];
}
export interface SalonDecouvrable extends SalonHierarchie {
  via: string[];
  suggested: boolean;
  icon?: string;
}
const decouvertes = new Map<string, { date: number; salons: SalonDecouvrable[] }>();
const decouvertesEnCours = new Map<string, Promise<SalonDecouvrable[]>>();
const FRAICHEUR_DECOUVERTE_MS = 60_000;
let generationDecouverte = 0;
let compteDecouverte: string | null = null;

/**
 * Read-only metadata: kept in memory to avoid asking the federation at each
 * return to a subspace.
 */
export function viderDecouvertesEspaces(): void {
  generationDecouverte++;
  decouvertes.clear();
  decouvertesEnCours.clear();
  compteDecouverte = null;
}
const arreterSuiviCompte = useEspacesStore.subscribe((etat, avant) => {
  if (etat.utilisateur !== avant.utilisateur) {
    viderDecouvertesEspaces(); bibliothequesCreees.clear(); creationsBibliotheques.clear();
  }
});
if (import.meta.hot) import.meta.hot.dispose(() => { arreterSuiviCompte(); viderDecouvertesEspaces(); });

/**
 * List that can be read before joining. Old servers may omit join_rule: the
 * join API stays responsible for checking the access.
 */
export async function decouvrirSalonsEspace(espace: string): Promise<SalonDecouvrable[]> {
  const utilisateur = useMatrixStore.getState().currentUserId;
  if (compteDecouverte !== utilisateur) { viderDecouvertesEspaces(); compteDecouverte = utilisateur; }
  const connu = decouvertes.get(espace);
  if (connu && Date.now() - connu.date < FRAICHEUR_DECOUVERTE_MS) return connu.salons;
  const enCours = decouvertesEnCours.get(espace);
  if (enCours) return enCours;
  const generation = generationDecouverte;
  const demande = lireSalonsDecouvrables(espace, utilisateur).then((salons) => {
    if (generation === generationDecouverte && useMatrixStore.getState().currentUserId === utilisateur) {
      decouvertes.delete(espace);
      decouvertes.set(espace, { date: Date.now(), salons });
      while (decouvertes.size > 64) decouvertes.delete(decouvertes.keys().next().value!);
    }
    return salons;
  }).finally(() => {
    if (decouvertesEnCours.get(espace) === demande) decouvertesEnCours.delete(espace);
  });
  decouvertesEnCours.set(espace, demande);
  return demande;
}

async function lireSalonsDecouvrables(espace: string, utilisateur: string | null): Promise<SalonDecouvrable[]> {
  const rooms = await hierarchieEspace(espace);
  const racine = rooms.find((r) => r.room_id === espace);
  const liens = (racine?.children_state ?? []).filter((e) => e.type === "m.space.child" && e.content.via?.length);
  if (useMatrixStore.getState().currentUserId !== utilisateur) return [];
  useEspacesStore.getState().memoriserHierarchie(espace, liens.map((l) => l.state_key));
  const parId = new Map(rooms.map((r) => [r.room_id, r]));
  const liste = await Promise.all(liens.flatMap((lien) => {
    const room = parId.get(lien.state_key);
    if (!room || room.room_id === espace) return [];
    return [(async () => {
      const icon = room.avatar_url?.startsWith("mxc://")
        ? await (core.urlMedia(room.avatar_url)).catch(() => null)
        : null;
      return { ...room, via: lien.content.via!, suggested: lien.content.suggested === true, icon: icon ?? undefined };
    })()];
  }));
  return useMatrixStore.getState().currentUserId === utilisateur ? liste : [];
}
export async function hierarchieEspace(espace: string): Promise<SalonHierarchie[]> {
  const rooms = new Map<string, SalonHierarchie>();
  const pages = new Set<string>();
  let suivant: string | undefined;
  do {
    const r = await core.hierarchieEspace(espace, suivant);
    for (const room of r.rooms) rooms.set(room.room_id, room);
    suivant = r.next_batch;
    if (suivant && pages.has(suivant)) throw new Error("spaces.hierarchyIncomplete");
    if (suivant) pages.add(suivant);
  } while (suivant);
  return [...rooms.values()];
}
export async function rejoindreAvecVia(adresse: string, via: string[]) {
  const utilisateur = useMatrixStore.getState().currentUserId;
  const id = await core.rejoindreAvecVia(adresse, via);
  if (useMatrixStore.getState().currentUserId === utilisateur) useEspacesStore.getState().oublierSalonQuitte(id);
  return id;
}
export async function rejoindreEspace(entree: string) {
  const { adresse, via } = adresseEspace(entree);
  const id = await core.rejoindreEspace(adresse, via);
  useEspacesStore.getState().choisir(id);
  return { id };
}
export async function creerEspace(nom: string, sujet: string, publique: boolean): Promise<string> {
  if (!nom.trim()) throw new Error("spaces.nameRequired");
  const id = await core.creerEspace(nom.trim(), sujet, publique);
  useEspacesStore.getState().choisir(id);
  return id;
}
export async function lierSalon(espace: string, salon: string, commun: boolean) {
  await verifierResponsable(espace);
  let regle = await lireEtat(salon, "m.room.join_rules");
  // A brand new room may come before its state in /sync.
  const debut = Date.now();
  while (!regle && Date.now() - debut < 20000) {
    await new Promise((r) => setTimeout(r, 150));
    regle = await lireEtat(salon, "m.room.join_rules");
  }
  if (commun && !salonCommun(regle, espace)) throw new Error("spaces.privateRoom");
  // A public room attached to a team becomes accessible to its members.
  if (commun && regle?.join_rule === "public") await envoyerEtat(salon, "m.room.join_rules", { join_rule: "restricted", allow: [{ type: "m.room_membership", room_id: espace }] });
  const via = serveursVia(salon);
  await envoyerEtat(salon, "m.space.parent", { via, canonical: true }, espace);
  await envoyerEtat(espace, "m.space.child", { via, suggested: commun }, salon);
}
export async function retirerSalon(espace: string, salon: string) {
  await verifierResponsable(espace);
  const regle = await lireEtat(salon, "m.room.join_rules");
  if (Array.isArray(regle?.allow) && salonCommun(regle, espace) && regle.join_rule !== "public") {
    const allow = regle.allow.filter((a) => !(a?.type === "m.room_membership" && a.room_id === espace));
    await envoyerEtat(salon, "m.room.join_rules", allow.length ? { ...regle, allow } : { join_rule: "invite" });
  }
  await envoyerEtat(salon, "m.space.parent", {}, espace);
  await envoyerEtat(espace, "m.space.child", {}, salon);
}
export async function creerSalonDansEspace(espace: string, nom: string, vocal: boolean, commun: boolean, chiffre = false, bibliotheque = false, inviter = true) {
  await verifierResponsable(espace);
  const id = await core.creerSalon(nom, vocal, commun, chiffre, espace, bibliotheque);
  await lierSalon(espace, id, commun);
  if (commun && inviter) await inviterMembresEspace(espace, id);
  return id;
}
export async function membresEspace(espace: string): Promise<{ userId: string; displayName?: string; powerLevel: number }[]> {
  return (await core.detailsSalon(espace, true)).membres;
}
/** Current invitations of this space: departures and refusals are left out. */
export async function invitationsEspace(espace: string): Promise<core.UtilisateurAnnuaire[]> {
  const etats = await core.etats(espace, "m.room.member");
  const invitations: core.UtilisateurAnnuaire[] = await Promise.all(etats.filter((e) => e.content.membership === "invite").map(async (e) => ({
    userId: e.stateKey,
    displayName: typeof e.content.displayname === "string" && e.content.displayname.trim()
      ? e.content.displayname.trim() : e.stateKey.slice(1).split(":")[0],
    avatarUrl: typeof e.content.avatar_url === "string" && e.content.avatar_url.startsWith("mxc://")
      ? await core.urlMedia(e.content.avatar_url).catch(() => null) : null,
  })));
  return invitations.sort((a, b) => a.displayName.localeCompare(b.displayName, undefined, { sensitivity: "base" }));
}
export async function inviterMembresEspace(espace: string, salon: string): Promise<string[]> {
  const compte = useMatrixStore.getState().currentUserId;
  const echecs: string[] = [];
  for (const m of await membresEspace(espace)) {
    if (useMatrixStore.getState().currentUserId !== compte) throw new Error("spaces.libraryChanged");
    if (m.userId === compte) continue;
    try { await inviteUser(salon, m.userId); } catch (e) {
      if (useMatrixStore.getState().currentUserId !== compte) throw new Error("spaces.libraryChanged", { cause: e });
      // Already a member: a useless invitation does not become a failure.
      const membres = (await core.detailsSalon(salon)).membres;
      if (!membres?.some((u) => u.userId === m.userId)) { console.warn("[Sion][espaces] invitation échouée", e); echecs.push(m.userId); }
    }
  }
  return echecs;
}
export async function rattacherBibliotheque(espace: string, salon: string) {
  if (!await administrateurEspace(espace)) throw new Error("spaces.libraryAdminOnly");
  await lierSalon(espace, salon, true);
  await envoyerEtat(espace, "com.sion.space", { board_room_id: salon });
  await inviterMembresEspace(espace, salon);
}
export async function creerBibliotheque(espace: string) {
  const compte = useMatrixStore.getState().currentUserId;
  const cle = `${compte}:${espace}`;
  const existante = creationsBibliotheques.get(cle);
  if (existante) return existante;
  const creation = creerBibliothequeDuCompte(espace, compte, cle);
  creationsBibliotheques.set(cle, creation);
  try { return await creation; }
  finally { if (creationsBibliotheques.get(cle) === creation) creationsBibliotheques.delete(cle); }
}
async function creerBibliothequeDuCompte(espace: string, compte: string | null, cle: string) {
  const verifierCompte = () => {
    if (!compte || useMatrixStore.getState().currentUserId !== compte) throw new Error("spaces.libraryChanged");
  };
  if (!await administrateurEspace(espace)) throw new Error("spaces.libraryAdminOnly");
  verifierCompte();
  const { inviterBibliothequeEspace } = await import("./bibliothequeEspaceService");
  const ancien = String((await lireEtat(espace, "com.sion.space"))?.board_room_id ?? "");
  verifierCompte();
  if (ancien) {
    bibliothequesCreees.delete(cle);
    return { roomId: ancien, alreadyExisted: true, ...await inviterBibliothequeEspace(espace, ancien) };
  }
  const id = bibliothequesCreees.get(cle) ?? await creerSalonDansEspace(espace, "Soundboard & Memeboard", false, true, false, true, false);
  verifierCompte();
  // Reuse a created room if publishing its designation fails or /sync is late.
  bibliothequesCreees.set(cle, id);
  if (bibliothequesCreees.size > 64) bibliothequesCreees.delete(bibliothequesCreees.keys().next().value!);
  await envoyerEtat(espace, "com.sion.space", { board_room_id: id });
  verifierCompte();
  // A new room has no exclusions; its designation may still be waiting for /sync.
  const membres = await membresEspace(espace);
  verifierCompte();
  const echecs = await inviterMembresEspace(espace, id);
  return { roomId: id, alreadyExisted: false,
    invitedCount: membres.filter((m) => m.userId !== compte).length - echecs.length, echecs };
}
export async function modifierEspace(espace: string, nom: string, sujet: string, image?: File) {
  await verifierResponsable(espace);
  await setRoomName(espace, nom); await setRoomTopic(espace, sujet);
  if (image) await setRoomAvatar(espace, image);
}

/**
 * Matrix does not inherit the roles of the parent: also synchronise the known common rooms.
 */
export async function changerRoleEspace(espace: string, user: string, niveau: number) {
  const { setUserPowerLevel } = await import("./matrixService");
  await verifierResponsable(espace);
  const salles = await hierarchieEspace(espace);
  await setUserPowerLevel(espace, user, niveau);
  const echecs: string[] = [];
  for (const salle of salles) {
    if (salle.room_id === espace || salle.room_type === "m.space") continue;
    if (!(salle.join_rule === "public" || (salle.join_rule === "restricted" && salle.allowed_room_ids?.includes(espace)))) continue;
    try { await setUserPowerLevel(salle.room_id, user, niveau); } catch { echecs.push(salle.room_id); }
  }
  return echecs;
}
