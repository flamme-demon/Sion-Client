/**
 * Facade of the Matrix core in Rust (`src-tauri/sion-matrix`, through
 * `src-tauri/src/matrix_pont.rs`).
 *
 * Session, connection state, list of the rooms (`Channel` format), message
 * thread of each room (`ChatMessage` format), sending, members, levels, room
 * management, profile, devices, sign-up, administration (server API through a
 * proxy), verification, key recovery, soundboard and memeboard, `com.sion.*`
 * events and states (relayed live), push notifications, mxc media URLs. The
 * media arrive as `sion-media` URLs, served (and decrypted) by Rust; each
 * sending returns the server identifier of the event, and the message comes
 * back through the thread. The access token never goes through here: it stays
 * in Rust.
 */

import type { Channel, ChatMessage, MatrixPresence } from "../types/matrix";
import type { DemandeCompte, Disponibilite, Entrees, PolitiqueMotDePasse, SuiviEntree } from "./entree";
import type { PinnedSummary, SionMemberVersion } from "./matrixService";
import type { SoundEntry } from "./soundboardService";
import type { MemeEntry } from "./memeboardService";
import { heureMessage } from "../utils/heure";
import { deposer } from "./depot";

export type EtatConnexion =
  | { etat: "deconnecte" }
  | { etat: "connexion" }
  /**
   * `navigateur`: account managed on the page of its server, without a password
   * in Sion.
   */
  | { etat: "connecte"; utilisateur: string; appareil: string; navigateur: boolean }
  | { etat: "erreur"; message: string };

async function invoquer<T>(commande: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(commande, args);
}

export const etatConnexion = () => invoquer<EtatConnexion>("matrix_etat");

export interface UtilisateurAnnuaire {
  userId: string;
  displayName: string;
  avatarUrl: string | null;
}
export interface ResultatAnnuaire {
  utilisateurs: UtilisateurAnnuaire[];
  limite: boolean;
}
/**
 * Matrix directory of the connected server; the token stays in the Rust core.
 */
export const rechercherUtilisateurs = (terme: string) =>
  invoquer<ResultatAnnuaire>("matrix_rechercher_utilisateurs", { terme });

/** Signs in as a NEW device: any previous local state is erased. */
export const connecter = (serveur: string, identifiant: string, motDePasse: string) =>
  invoquer<void>("matrix_connecter", { serveur, identifiant, motDePasse });

/** Resumes the saved session; `false` when there is none (or no longer). */
export const reprendre = () => invoquer<boolean>("matrix_reprendre");

/** Deletes the device on the server, then the session and the local stores. */
export const deconnecter = () => invoquer<void>("matrix_deconnecter");

/** Follows the connection state; returns the function that unsubscribes. */
export async function surEtat(rappel: (etat: EtatConnexion) => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<EtatConnexion>("matrix-etat", (evenement) => rappel(evenement.payload));
}

/** List of the joined rooms, as the core published it last. */
export const salons = () => invoquer<Channel[]>("matrix_salons");

/**
 * Difference between the local clock and the server, in minutes (0 under 5
 * min).
 */
export const ecartHorloge = () => invoquer<number>("matrix_ecart_horloge");

/** Follows the list of the rooms (published again only when it changes). */
export async function surSalons(rappel: (liste: Channel[]) => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<Channel[]>("matrix-salons", (evenement) => rappel(evenement.payload));
}

/** The messages of a room, as the core publishes them. */
export interface FilSalon {
  salon: string;
  messages: ChatMessage[];
  /** Is there more history to load? */
  aPlus: boolean;
  /** Identifiers of the pinned messages (`getPinnedEventIds`). */
  epingles: string[];
}

/**
 * The core does not give `time`: the displayed time is that of THIS machine,
 * computed here.
 */
function avecHeure(fil: Omit<FilSalon, "messages"> & { messages: Omit<ChatMessage, "time">[] }): FilSalon {
  return {
    ...fil,
    messages: fil.messages.map((m) => ({
      ...m,
      time: heureMessage(m.ts ?? 0),
    })),
  };
}

/** Last published version of all the threads. */
export const fils = async () => (await invoquer<FilSalon[]>("matrix_fils")).map(avecHeure);

/** Follows the threads: one call per room whose messages have changed. */
export async function surMessages(rappel: (fil: FilSalon) => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<FilSalon>("matrix-messages", (evenement) => rappel(avecHeure(evenement.payload)));
}

/**
 * Loads ~30 more messages of history (and sends the read receipt); returns
 * whether more remain. The updated thread arrives through `surMessages`.
 */
export const chargerHistorique = (salon: string) => invoquer<boolean>("matrix_charger_historique", { salon });

/**
 * A given message, even outside the loaded thread, asked of the server and
 * decrypted by the core: the preview of a pinned message or of a reply that is
 * too old. `null` when it is unreadable or deleted.
 */
export async function message(salon: string, evenement: string): Promise<ChatMessage | null> {
  const m = await invoquer<Omit<ChatMessage, "time"> | null>("matrix_message", { salon, evenement });
  if (!m) return null;
  return { ...m, time: heureMessage(m.ts ?? 0) };
}

/**
 * Summaries of the pinned messages, newest first (`getPinnedSummaries`): one
 * outside the loaded thread is asked of the server (`loaded: false`).
 */
export const epingles = (salon: string) => invoquer<PinnedSummary[]>("matrix_epingles", { salon });

/**
 * Key: 16 hexadecimal digits (encrypted media) or `m` + base64url of the
 * `mxc://` address (unencrypted media, see `cle` in medias.rs).
 */
const URL_SION_MEDIA = /^(?:sion-media:\/\/localhost|http:\/\/sion-media\.localhost)\/([0-9a-f]{16}|m[A-Za-z0-9_-]+)(?:\?|$)/;

/**
 * URL that an `<audio>` or a `<video>` can read: the media is served by the
 * local media server (`/matrix/<key>`, range requests). Any other URL is
 * returned as it is; `null` when the local server is not available.
 */
export async function urlLecture(url: string): Promise<string | null> {
  const cle = URL_SION_MEDIA.exec(url)?.[1];
  if (!cle) return url;
  const port = await invoquer<number>("media_server_port");
  return port ? `http://127.0.0.1:${port}/matrix/${cle}` : null;
}

export const retenirMediaLecture = (url: string) =>
  invoquer<number | null>("media_cache_retenir", { url });
export const libererMediaLecture = (id: number) =>
  invoquer<void>("media_cache_liberer", { id });

// ── Envoi (T3) ──────────────────────────────────────────────────────────────

/** Text message, `@Name` mentions recognised (`sendTextMessage`). */
export const envoyerTexte = (salon: string, corps: string, transaction?: string) =>
  invoquer<string>("matrix_envoyer_texte", { salon, corps, transaction: transaction ?? null });

export const repondre = (salon: string, cible: string, corps: string, transaction?: string) =>
  invoquer<string>("matrix_repondre", { salon, cible, corps, transaction: transaction ?? null });

/** Edit, encrypted in an encrypted room. */
export const editer = (salon: string, cible: string, texte: string) =>
  invoquer<string>("matrix_editer", { salon, cible, texte });

/** Deletion of a message, of a reaction (its `eventIds[userId]`), of a vote… */
export const supprimer = (salon: string, cible: string) => invoquer<void>("matrix_supprimer", { salon, cible });

export const reagir = (salon: string, cible: string, cle: string) => invoquer<string>("matrix_reagir", { salon, cible, cle });

export const poker = (salon: string) => invoquer<string>("matrix_poker", { salon });

/** Poll; `fin`: Sion deadline in ms since the epoch (`app.sion.poll_ends_ts`). */
export const creerSondage = (
  salon: string,
  question: string,
  options: string[],
  { secret = false, max = 1, fin }: { secret?: boolean; max?: number; fin?: number } = {},
) => invoquer<string>("matrix_creer_sondage", { salon, question, options, secret, max, fin: fin ?? null });

/** Vote; replaces the previous one, `[]` removes it. */
export const voter = (salon: string, sondage: string, reponses: string[]) =>
  invoquer<string>("matrix_voter", { salon, sondage, reponses });

export const cloreSondage = (salon: string, sondage: string) => invoquer<string>("matrix_clore_sondage", { salon, sondage });

/** Pins, or unpins when it was pinned. */
export const epingler = (salon: string, cible: string) => invoquer<void>("matrix_epingler", { salon, cible });

/**
 * File: staged by `stage_media` (`depot.ts`), then sent, encrypted when the
 * room is. Dimensions, duration and thumbnail are optional: the APK sends its
 * videos as they are.
 */
export async function envoyerFichier(
  salon: string,
  fichier: File,
  infos: { largeur?: number; hauteur?: number; dureeMs?: number; legende?: string; miniature?: File } = {},
): Promise<string> {
  const chemin = await deposer(fichier);
  const miniatureChemin = infos.miniature ? await deposer(infos.miniature).catch(() => null) : null;
  return invoquer<string>("matrix_envoyer_fichier", {
    salon,
    chemin,
    nom: fichier.name,
    mime: fichier.type || "application/octet-stream",
    largeur: infos.largeur ?? null,
    hauteur: infos.hauteur ?? null,
    dureeMs: infos.dureeMs ?? null,
    legende: infos.legende ?? null,
    ...(miniatureChemin ? { miniatureChemin } : {}),
  });
}

/** GIF of the picker, downloaded and uploaded by the core (`sendImageUrl`). */
export const envoyerImageUrl = (salon: string, url: string) => invoquer<string>("matrix_envoyer_image_url", { salon, url });

/** Largest upload size announced by the server (`getMaxUploadSize`). */
export const tailleMaxEnvoi = () => invoquer<number>("matrix_taille_max_envoi");

// ── Membres, salons, compte, administration (T4) ────────────────────────────

export interface MembreSalon {
  userId: string;
  displayName: string;
  avatarUrl: string | null;
  powerLevel: number;
  /**
   * Presence received through Matrix; missing when the server does not announce
   * it.
   */
  presence?: MatrixPresence;
}

/**
 * What the management screens read of a room (`getRoomMembers`,
 * `getUserPowerLevel`, `getStatePowerLevel`, `getInvitePowerLevel`,
 * `canSendMessage`, join rule).
 */
export interface DetailsSalon {
  membres: MembreSalon[];
  adhesions?: { stateKey: string; content: Record<string, unknown>; sender?: string }[];
  moi: number;
  niveauEtat: number;
  niveauInvitation: number;
  /** Optional: older cores do not send it. */
  niveauSuppression?: number;
  peutEcrire: boolean;
  regleAcces: string | null;
}

/**
 * The core encodes infinity (creator of a v12 room) as `i64::MAX`; the
 * interface uses `Infinity`.
 */
const niveauJs = (n: number) => (n >= Number.MAX_SAFE_INTEGER ? Infinity : n);

export async function detailsSalon(salon: string, membresComplets = false): Promise<DetailsSalon> {
  const d = await invoquer<DetailsSalon>("matrix_details_salon", { salon, membresComplets });
  return { ...d, moi: niveauJs(d.moi), membres: d.membres.map((m) => ({ ...m, powerLevel: niveauJs(m.powerLevel) })) };
}
export const adminsServeur = () => invoquer<string[]>("matrix_admins_serveur");
export const nomUtilisateur = (utilisateur: string) => invoquer<string | null>("matrix_nom_utilisateur", { utilisateur });
export const avatarUtilisateur = (utilisateur: string) => invoquer<string | null>("matrix_avatar_utilisateur", { utilisateur });

export const inviter = (salon: string, utilisateur: string) => invoquer<void>("matrix_inviter", { salon, utilisateur });
export const expulser = (salon: string, utilisateur: string, raison?: string) =>
  invoquer<void>("matrix_expulser", { salon, utilisateur, raison: raison ?? null });
export const bannir = (salon: string, utilisateur: string, raison?: string) =>
  invoquer<void>("matrix_bannir", { salon, utilisateur, raison: raison ?? null });
export const debannir = (salon: string, utilisateur: string) => invoquer<void>("matrix_debannir", { salon, utilisateur });
export const changerNiveau = (salon: string, utilisateur: string, niveau: number) =>
  invoquer<void>("matrix_changer_niveau", { salon, utilisateur, niveau });

export const rejoindre = (salon: string) => invoquer<void>("matrix_rejoindre", { salon });
export const quitter = (salon: string) => invoquer<void>("matrix_quitter", { salon });
export const renommerSalon = (salon: string, nom: string) => invoquer<void>("matrix_renommer_salon", { salon, nom });
export const changerSujet = (salon: string, sujet: string) => invoquer<void>("matrix_changer_sujet", { salon, sujet });
/** Join rule; a room that becomes public is open to the whole server. */
export const changerRegleAcces = (salon: string, publique: boolean) =>
  invoquer<void>("matrix_changer_regle_acces", { salon, publique });
/** Creation of a room (`createChannel`); public, it is open to the whole server. */
export const creerSalon = (nom: string, vocal: boolean, publique = true, chiffre = false, espace?: string, bibliotheque = false) =>
  invoquer<string>("matrix_creer_salon", { nom, vocal, publique, chiffre, ...(espace ? { espace, bibliotheque } : {}) });
export const creerEspace = (nom: string, sujet: string, publique: boolean) => invoquer<string>("matrix_creer_espace", { nom, sujet, publique });
export const rejoindreEspace = (adresse: string, via: string[]) => invoquer<string>("matrix_rejoindre_espace", { adresse, via });
export const rejoindreAvecVia = (adresse: string, via: string[]) => invoquer<string>("matrix_rejoindre_avec_via", { adresse, via });
export const hierarchieEspace = (espace: string, suivant?: string) => invoquer<{ rooms: import("./espacesService").SalonHierarchie[]; next_batch?: string }>("matrix_hierarchie_espace", { espace, suivant: suivant ?? null });
/** Direct message with a user, reused when it exists (`createOrGetDMRoom`). */
export const mpAvec = (utilisateur: string) => invoquer<string>("matrix_mp_avec", { utilisateur });

export const changerAvatarSalon = async (salon: string, fichier: File) =>
  invoquer<void>("matrix_changer_avatar_salon", { salon, chemin: await deposer(fichier), mime: fichier.type || "application/octet-stream" });
export const changerNom = (nom: string) => invoquer<void>("matrix_changer_nom", { nom });
/** Avatar of the account; returns its http URL. */
export const changerAvatar = async (fichier: File) =>
  invoquer<string | null>("matrix_changer_avatar", { chemin: await deposer(fichier), mime: fichier.type || "application/octet-stream" });
export const changerMotDePasse = (ancien: string, nouveau: string) =>
  invoquer<void>("matrix_changer_mot_de_passe", { ancien, nouveau });

export interface Appareil {
  device_id: string;
  display_name?: string;
  last_seen_ts?: number;
  last_seen_ip?: string;
}
/** Same shape as `getDevices`: `{ devices }`. */
export const appareils = async () => ({ devices: await invoquer<Appareil[]>("matrix_appareils") });
export const supprimerAppareil = (appareil: string, motDePasse: string) =>
  invoquer<void>("matrix_supprimer_appareil", { appareil, motDePasse });
/** Is the account suspended? (without changing the display name). */
export const estSuspendu = () => invoquer<boolean>("matrix_est_suspendu");
/**
 * Added by the bot, invited first when the room is not public, membership checked.
 */
export const forcerEntree = (cible: string, salon: string) => invoquer<void>("matrix_forcer_entree", { cible, salon });
/** Notifies an approved account in its private conversation, like a poke. */
export const annoncerValidation = (cible: string, texte: string) => invoquer<void>("matrix_annoncer_validation", { cible, texte });
export interface EntreeAnnuaire {
  room_id: string;
  name?: string;
  topic?: string;
  num_joined_members?: number;
  room_type?: string;
  join_rule?: string;
  /** Local membership: `join`, `invite`, `knock`… */
  membership?: string;
}
/** Public directory of a server; the user's own without `serveur`. */
export const annuairePublic = (serveur?: string, terme?: string) =>
  invoquer<EntreeAnnuaire[]>("matrix_annuaire_public", { serveur: serveur ?? null, terme: terme ?? null });
export const apercuAcces = (adresse: string, via: string[]) =>
  invoquer<{ id: string; nom: string | null; espace: boolean; regle: string; adhesion: string | null }>("matrix_apercu_acces", { adresse, via });
/** Asks to join; a moderator accepts or refuses. */
export const demanderAcces = (adresse: string, via: string[]) => invoquer<string>("matrix_demander_acces", { adresse, via });
/**
 * PERMANENT deletion of the account; `effacer` also removes its messages. The
 * local session is then forgotten, as when signing out.
 */
export const supprimerCompte = (motDePasse: string, effacer: boolean) =>
  invoquer<void>("matrix_supprimer_compte", { motDePasse, effacer });

// --- Between members: typing, "seen by", reports, ignored users, banner ---

/** A member as the room shows them. */
export interface Personne {
  id: string;
  nom: string;
  avatar?: string;
}
/** Who is typing in a room (except oneself and the ignored users). */
export interface Frappe {
  salon: string;
  personnes: Personne[];
}
/**
 * "Seen by": for each displayed message (by `eventId`), the members whose
 * reading stops there.
 */
export interface LecturesSalon {
  salon: string;
  lectures: Record<string, Personne[]>;
}

/**
 * Typing (or no longer): the core only tells the server on a change, or every 3
 * s at most.
 */
export const ecrire = (salon: string, actif: boolean) => invoquer<void>("matrix_ecrire", { salon, actif });
/**
 * HTTP pusher of this device (Android push through ntfy), event_id_only format.
 */
export const enregistrerPusher = (passerelle: string, cle: string, appId: string, appareil: string) =>
  invoquer<void>("matrix_enregistrer_pusher", { passerelle, cle, appId, appareil });
export const retirerPusher = (cle: string, appId: string) => invoquer<void>("matrix_retirer_pusher", { cle, appId });
export async function surFrappes(rappel: (f: Frappe) => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<Frappe>("matrix-frappe", (e) => rappel(e.payload));
}
export const lectures = () => invoquer<LecturesSalon[]>("matrix_lectures");
export async function surLectures(rappel: (l: LecturesSalon) => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<LecturesSalon>("matrix-lectures", (e) => rappel(e.payload));
}
/** Reports a message to the administrators of the server. */
export const signaler = (salon: string, evenement: string, raison?: string) =>
  invoquer<void>("matrix_signaler", { salon, evenement, raison: raison ?? null });
export const ignorer = (utilisateur: string) => invoquer<void>("matrix_ignorer", { utilisateur });
export const nePlusIgnorer = (utilisateur: string) => invoquer<void>("matrix_ne_plus_ignorer", { utilisateur });
/** Ignored users, read from the server. */
export const ignores = () => invoquer<string[]>("matrix_ignores");
/** Joined rooms where this user is too. */
export const salonsEnCommun = (utilisateur: string) => invoquer<string[]>("matrix_salons_en_commun", { utilisateur });
/** Profile banner (MSC4427), as a `sion-media` URL. */
export const banniere = (utilisateur: string) => invoquer<string | null>("matrix_banniere", { utilisateur });
/**
 * The user's own banner; without a file, it is removed. Returns its new URL.
 */
export const changerBanniere = async (fichier: File | null) =>
  invoquer<string | null>(
    "matrix_changer_banniere",
    fichier ? { chemin: await deposer(fichier), mime: fichier.type || "image/png" } : { chemin: null, mime: null },
  );

/**
 * Everything the server offers to sign in and create an account (same reading
 * as on the computer, sion-matrix/src/entree.rs).
 */
export const sonderEntrees = (serveur: string) => invoquer<Entrees>("matrix_sonder_entrees", { serveur });
/** Is the identifier still free on this server? */
export const verifierNom = (serveur: string, nom: string) => invoquer<Disponibilite>("matrix_verifier_nom", { serveur, nom });
/** Password rules of the server of the session. */
export const politiqueMotDePasse = () => invoquer<PolitiqueMotDePasse>("matrix_politique_mot_de_passe");
/**
 * Follows an entry that waits for the person: page to open, e-mail to confirm.
 */
export async function surEntree(rappel: (suivi: SuiviEntree) => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<SuiviEntree>("matrix-entree", (evenement) => rappel(evenement.payload));
}
/** Enters through the page of the server, or of a provider when given. */
export const entrerParNavigateur = (serveur: string, fournisseur: { id?: string } | null, creer: boolean) =>
  invoquer<void>("matrix_entrer_par_navigateur", { serveur, oauth: !fournisseur, fournisseur: fournisseur?.id ?? null, creer });
/** Link returned by the browser; `false` when no entry is waiting for it. */
export const retourNavigateur = (lien: string) => invoquer<boolean>("matrix_retour_navigateur", { lien });
export const annulerEntree = () => invoquer<void>("matrix_annuler_entree");

/**
 * Where the computer being connected by scanning its QR code stands
 * (sion-matrix/src/connexion_qr.rs).
 */
export type SuiviAutorisation =
  | { type: "repos" }
  | { type: "rencontre" }
  /** Two digits to type on the computer. */
  | { type: "code"; code: string }
  /** Page of the server where to accept the computer. */
  | { type: "page"; url: string }
  | { type: "finalisation" };
export async function surAutorisation(rappel: (suivi: SuiviAutorisation) => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<SuiviAutorisation>("matrix-autorisation", (evenement) => rappel(evenement.payload));
}
/**
 * Returns once the computer has received its session and the keys of the
 * account.
 */
export const autoriserParQr = (octets: number[]) => invoquer<void>("matrix_autoriser_par_qr", { octets });
export const annulerAutorisation = () => invoquer<void>("matrix_annuler_autorisation");
export const renvoyerCourriel = () => invoquer<void>("matrix_renvoyer_courriel");
/**
 * Page of the server where to manage this account; `null` when it has a password in
 * Sion.
 */
export const pageCompte = (action: "profil" | "supprimerAppareil" | "supprimerCompte", appareil?: string) =>
  invoquer<string | null>("matrix_page_compte", { action, appareil: appareil ?? null });
/**
 * Is the token still valid? `null`: cannot be checked, the sign-up will decide.
 */
export const jetonInscriptionValide = (serveur: string, jeton: string) =>
  invoquer<boolean | null>("matrix_jeton_inscription_valide", { serveur, jeton });
/**
 * Invitation to create an account (link of the Sion page, `sion:`, QR code).
 */
export interface Invitation {
  serveur: string;
  jeton: string;
  espace?: string;
  expire?: number;
}
export const lireInvitation = (texte: string) => invoquer<Invitation | null>("matrix_lire_invitation", { texte });
/** Link of the Sion page for an invitation (sion-matrix format). */
export const lienInvitation = (invitation: Invitation) => invoquer<string>("matrix_lien_invitation", { invitation });

/** Answer of an admin to an invitation request: a link, or a refusal. */
export interface ReponseDemande {
  par: string;
  ts: number;
  lien?: string;
  expire?: number;
  note?: string;
}
/** Invitation request of a member (sion-matrix › demandes). */
export interface DemandeInvitation {
  salon: string;
  event_id: string;
  auteur: string;
  ts: number;
  espace?: string;
  espace_nom?: string;
  note?: string;
  reponse?: ReponseDemande;
}
/** Requests of the joined request rooms, and published admin contacts. */
export const demandesInvitation = () =>
  invoquer<{ requests: DemandeInvitation[]; contacts: string[] }>("matrix_demandes_invitation");
/**
 * Sends a request to the published admins; `corps` and `nomSalon` already
 * translated.
 */
export const demanderInvitation = (corps: string, nomSalon: string, espace?: string, espaceNom?: string, note?: string) =>
  invoquer<{ room: string; event: string }>("matrix_demander_invitation", {
    corps, nomSalon, espace: espace ?? null, espaceNom: espaceNom ?? null, note: note ?? null,
  });
/** Answers a request: the created link (and its expiry), or a refusal. */
export const repondreDemande = (salon: string, demande: string, corps: string, lien?: string, expire?: number, note?: string) =>
  invoquer<string>("matrix_repondre_demande", {
    salon, demande, corps, lien: lien ?? null, expire: expire ?? null, note: note ?? null,
  });
/** Sign-up then sign-in as a new device (`registerUser` + `login`). */
export const inscrire = (serveur: string, demande: DemandeCompte) =>
  invoquer<void>("matrix_inscrire", { serveur, ...demande, jeton: demande.jeton ?? null, courriel: demande.courriel ?? null });

/**
 * Same error as `adminService.ts`, so that the administration screens have
 * nothing to change.
 */
export class ErreurApiAdmin extends Error {
  status: number;
  errcode?: string;
  constructor(status: number, errcode?: string) {
    super(`Admin API error: ${status}${errcode ? ` (${errcode})` : ""}`);
    this.status = status;
    this.errcode = errcode;
  }
}

/**
 * Proxy of the administration API of the server (`/_continuwuity/…`, MSC4323
 * suspension): the request leaves from Rust, token included.
 */
export async function requeteAdmin<T>(
  chemin: string,
  { methode = "GET", corps, authentifiee = false }: { methode?: string; corps?: unknown; authentifiee?: boolean } = {},
): Promise<T> {
  const r = await invoquer<{ status: number; corps: unknown }>("matrix_requete_admin", {
    methode, chemin, corps: corps ?? null, authentifiee,
  });
  if (r.status < 200 || r.status >= 300) {
    throw new ErreurApiAdmin(r.status, (r.corps as { errcode?: string } | null)?.errcode);
  }
  return r.corps as T;
}

/** Administration room (`findAdminRoom`). */
export const salonAdmin = () => invoquer<string | null>("matrix_salon_admin");
/**
 * Command to the administration bot; returns its answer (`sendAdminCommand`).
 */
export const commandeAdmin = (commande: string) => invoquer<string>("matrix_commande_admin", { commande });

// --- Encryption and trust ---

/** Steps of the verification, identical to `verificationStep` of the store. */
export type EtapeVerification =
  | "idle" | "requesting" | "waiting" | "pret" | "comparing" | "confirmed"
  | "qr-scanne" | "qr-attente" | "done" | "cancelled" | "error";

export interface EtatVerification {
  etape: EtapeVerification;
  /** The 7 emojis to compare (`EmojiData`: `{ emoji, name }`). */
  emojis: { emoji: string; name: string }[];
  erreur?: string;
  /** `pret` step: verification QR code to show (base64 bytes). */
  qr?: string;
  /** `pret` step: this device can scan the QR code of the other one. */
  scanner?: boolean;
}

export const verification = () => invoquer<EtatVerification>("matrix_verification");

/** Follows the verification (request received from another device included). */
export async function surVerification(rappel: (etat: EtatVerification) => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<EtatVerification>("matrix-verification", (evenement) => rappel(evenement.payload));
}

/** Verify this device with another device of the account (`startCrossDeviceVerification`). */
export const demarrerVerification = () => invoquer<void>("matrix_demarrer_verification");
export const confirmerEmojis = () => invoquer<void>("matrix_confirmer_emojis");
export const refuserEmojis = () => invoquer<void>("matrix_refuser_emojis");
export const annulerVerification = () => invoquer<void>("matrix_annuler_verification");
/** `pret` step: compare emojis rather than the QR code. */
export const verificationParEmojis = () => invoquer<void>("matrix_verification_emojis");
/**
 * `pret` step: bytes of the QR code of the other device, read by the camera.
 */
export const verificationScanner = (octets: number[]) => invoquer<void>("matrix_verification_scanner", { octets });
/** `qr-scanne` step: the other device did scan the QR code of this one. */
export const verificationConfirmerQr = () => invoquer<void>("matrix_verification_confirmer_qr");

/** Sign-in with the token read in the QR code of another device. */
export const connecterJeton = (serveur: string, jeton: string) =>
  invoquer<void>("matrix_connecter_jeton", { serveur, jeton });
/** QR code as SVG, drawn by Sion (no outside service). */
export const qrSvg = (source: { texte: string } | { octetsBase64: string }) =>
  invoquer<string>("qr_svg", { texte: null, octetsBase64: null, ...source });

/** `checkDeviceVerified`. */
export const appareilVerifie = () => invoquer<boolean>("matrix_appareil_verifie");
/**
 * Recovery key → verified device and restored keys; returns the number of
 * restored rooms. The threads are decrypted again by themselves.
 */
export const restaurerParCle = (cle: string) => invoquer<number>("matrix_restaurer_par_cle", { cle });
/** `tryAutoRestoreKeyBackup`, after a verification. */
export const restaurerAutomatiquement = () => invoquer<number>("matrix_restaurer_automatiquement");
/** `checkNeedsBootstrap`. */
export const aBesoinAmorcage = () => invoquer<boolean>("matrix_a_besoin_amorcage");
/**
 * Bootstrap of a new account (`bootstrapAll`); returns the recovery key. Refused by
 * the core when the account already has an identity or a secret storage.
 */
export const amorcer = (motDePasse?: string) => invoquer<string>("matrix_amorcer", { motDePasse: motDePasse ?? null });
/** `regenerateRecoveryKey` (the backup is kept, only the key changes). */
export const nouvelleCleRecuperation = () => invoquer<string>("matrix_nouvelle_cle_recuperation");

// --- Functions specific to Sion ---

/** Soundboard room (`findSoundboardRoom`). */
export const salonSoundboard = () => invoquer<string | null>("matrix_salon_soundboard");
/** `listSounds`, in the `SoundEntry` format. */
export const sons = (salon?: string) => invoquer<SoundEntry[]>("matrix_sons", salon ? { salon } : undefined);
/** `listMemes`, in the `MemeEntry` format. */
export const memes = (salon?: string) => invoquer<MemeEntry[]>("matrix_memes", salon ? { salon } : undefined);

/** `uploadSound`: same checks (audio, 1 MB, 20 s; the duration is measured here). */
export async function ajouterSon(
  fichier: File,
  label: string,
  categorie: string,
  emoji: string | null,
  gain = 1.0,
  voix?: { refText?: string; avatar?: string },
  modele?: string,
  duree?: number | null,
  salon?: string,
): Promise<{ eventId: string; mxcUrl: string; duration: number | null }> {
  const chemin = await deposer(fichier);
  return invoquer("matrix_ajouter_son", {
    ...(salon ? { salon } : {}), chemin, nomFichier: fichier.name, mime: fichier.type, duree: duree ?? null, label, categorie,
    emoji, gain, voix: voix ? { refText: voix.refText ?? null, avatar: voix.avatar ?? null } : null, modele: modele ?? null,
  });
}

/** `editSound`; in `voix`, a missing key leaves the field, `null` erases it. */
export const modifierSon = (
  eventId: string,
  label: string,
  categorie: string,
  emoji: string | null,
  gain: number,
  voix: { refText?: string | null; avatar?: string | null } = {},
  salon?: string,
) => invoquer<void>("matrix_modifier_son", { eventId, label, categorie, emoji, gain, changements: voix, ...(salon ? { salon } : {}) });

/** Name and emoji of a meme (`m.replace` edit); `null` removes the emoji. */
export const modifierMeme = (eventId: string, label: string, emoji: string | null, categorie?: string, salon?: string) =>
  invoquer<void>("matrix_modifier_meme", { eventId, label, emoji, categorie: categorie ?? null, ...(salon ? { salon } : {}) });

/** `deleteSound` / `supprimerMeme`. */
export const supprimerDuSoundboard = (eventId: string, salon?: string) => invoquer<void>("matrix_supprimer_du_soundboard", { eventId, ...(salon ? { salon } : {}) });

/** A `com.sion.*` event of the thread, as the core relays it. */
export interface EvenementSion {
  salon: string;
  eventId: string;
  type: string;
  sender: string;
  ts: number;
  content: Record<string, unknown>;
}

/**
 * Follows the `com.sion.*` events (transcriptions, removal from a voice room…).
 */
export async function surEvenementsSion(rappel: (ev: EvenementSion) => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<EvenementSion>("matrix-evenement-sion", (evenement) => rappel(evenement.payload));
}

/** Any event (`com.sion.transcript`, `com.sion.voice_kick`…). */
export const envoyerEvenement = (salon: string, typeEvenement: string, contenu: Record<string, unknown>) =>
  invoquer<string>("matrix_envoyer_evenement", { salon, typeEvenement, contenu });
export const envoyerEtat = (salon: string, typeEvenement: string, cle: string, contenu: Record<string, unknown>) =>
  invoquer<void>("matrix_envoyer_etat", { salon, typeEvenement, cle, contenu });
export const etats = (salon: string, typeEvenement: string) =>
  invoquer<{ stateKey: string; content: Record<string, unknown>; sender?: string }[]>("matrix_etats", { salon, typeEvenement });
/** History filtered by types, oldest first (transcribed meetings). */
export const historiqueFiltre = (salon: string, types: string[]) => invoquer<EvenementSion[]>("matrix_historique_filtre", { salon, types });

/** `getRoomClientVersions`. */
export const versionsSalon = (salon: string) => invoquer<SionMemberVersion[]>("matrix_versions_salon", { salon });
/**
 * `publishClientVersion`; returns the number of rooms where the version was
 * announced.
 */
export const publierVersion = (version: string, os: string) => invoquer<number>("matrix_publier_version", { version, os, ts: Date.now() });
/** `ouvrirDroitAnnonceVersion`. */
export const ouvrirDroitVersion = () => invoquer<number>("matrix_ouvrir_droit_version");
/** `refreshDeviceVersionLabel`. */
export const rafraichirNomAppareil = (nom: string) => invoquer<boolean>("matrix_rafraichir_nom_appareil", { nom });

/**
 * `sion-media` URL of an mxc (sounds, voices, memes), downloaded with authentication by
 * the core.
 */
export const urlMedia = (mxc: string) => invoquer<string | null>("matrix_url_media", { mxc });

/** `client.addPushRule`: `regle` may be a room identifier. */
export const definirReglePush = (portee: string, genre: string, regle: string, corps: Record<string, unknown>) =>
  invoquer<void>("matrix_definir_regle_push", { portee, genre, regle, corps });

// --- Voice ---
//
// The core holds the membership of the call and the keys of the media, which it
// hands to the native voice engine itself: the interface only sees the address
// and the token of the media server.

export interface ConnexionVoix {
  salon: string;
  /** `wss://…` of the media server. */
  url: string;
  jeton: string;
  /** Encrypted room: media encrypted with the keys of the core. */
  chiffre: boolean;
  /** The user's identity on the media server (`@me:server:DEVICE`). */
  identite: string;
}

/** Joins the call of a room (the previous session is left). */
export const rejoindreVoix = (salon: string) => invoquer<ConnexionVoix>("matrix_rejoindre_voix", { salon });
/** Leaves the call (departure published in the state of the room). */
export const quitterVoix = () => invoquer<void>("matrix_quitter_voix");
/** Mute and deafened announced in the membership; `false` outside a call. */
export const etatVoix = (muet: boolean, sourd: boolean) => invoquer<boolean>("matrix_etat_voix", { muet, sourd });
/** "Nobody hears me": membership published again, key renewed; `false` outside a call. */
export const republierVoix = () => invoquer<boolean>("matrix_republier_voix");
/**
 * Hands all the known keys again to the voice engine that has just connected.
 */
export const rejouerClesVoix = () => invoquer<number>("matrix_rejouer_cles_voix");
