/**
 * Sign-in and sign-up: what a server offers, and the typing rules. Same rules
 * as `sion-matrix/src/entree.rs`, which queries the server and leads the entry;
 * they are repeated here to answer each keystroke without a round trip.
 */
import i18n from "../i18n";
import { sonderEntrees } from "./matrixCore";

export type GenrePorte = "invitation" | "libre" | "courriel" | "captcha" | "navigateur" | "fournisseur";

/**
 * A way to create an account, and what it asks besides the identifier and the
 * password.
 */
export interface Porte {
  genre: GenrePorte;
  jeton: boolean;
  courriel: boolean;
  captcha: boolean;
  conditions: boolean;
}

export interface PolitiqueMotDePasse {
  longueur: number;
  chiffre: boolean;
  symbole: boolean;
  minuscule: boolean;
  majuscule: boolean;
}

/** A document to accept, in the languages in which the server publishes it. */
export interface DocumentServeur {
  langues: Record<string, { nom: string; url: string }>;
}

export interface Entrees {
  joignable: boolean;
  logiciel: string | null;
  connexion: { motDePasse: boolean; navigateur: boolean; fournisseurs: { id?: string; nom?: string }[] };
  portes: Porte[];
  /** Only filled in when there is no way in at all. */
  refus: "fermee" | "etapeInconnue" | null;
  /** Domain of the sign-in page of the server. */
  page: string | null;
  politique: PolitiqueMotDePasse;
  conditions: DocumentServeur[];
}

/** Where the entry stands when it waits for the person. */
export type SuiviEntree =
  | { type: "repos" }
  | { type: "page"; url: string; motif: "connexion" | "inscription" | "captcha" }
  | { type: "courriel"; adresse: string; envois: number };

export type Disponibilite = { type: "libre" } | { type: "pris" } | { type: "refuse"; message: string } | { type: "inconnue" };

export interface DemandeCompte {
  identifiant: string;
  motDePasse: string;
  jeton?: string;
  courriel?: string;
  conditions: boolean;
}

export const POLITIQUE_SION: PolitiqueMotDePasse = { longueur: 8, chiffre: false, symbole: false, minuscule: false, majuscule: false };

export const INJOIGNABLE: Entrees = {
  joignable: false,
  logiciel: null,
  connexion: { motDePasse: false, navigateur: false, fournisseurs: [] },
  portes: [],
  refus: null,
  page: null,
  politique: POLITIQUE_SION,
  conditions: [],
};

/** Asks the server how to enter; silence means unreachable. */
export async function lireEntrees(serveur: string): Promise<Entrees> {
  try {
    return await sonderEntrees(serveur);
  } catch {
    return INJOIGNABLE;
  }
}

/** `https://Sionchat.fr/` → `sionchat.fr`: the name that is shown. */
export const nomServeur = (adresse: string) => adresse.trim().replace(/^https?:\/\//i, "").replace(/\/+$/, "").toLowerCase();

/**
 * Address given to the core; empty when nothing is typed. `http://` stays
 * possible for a local server.
 */
export function adresseServeur(saisie: string): string {
  const nom = nomServeur(saisie);
  if (!nom) return "";
  return `${/^\s*http:\/\//i.test(saisie) ? "http" : "https"}://${nom}`;
}

/** "@Neo:server" → "neo", what the server will record. */
export const nomInscription = (saisie: string) => (saisie.trim().replace(/^@+/, "").split(":")[0] ?? "").toLowerCase();

/** Characters refused in a new identifier, once each. */
export const caracteresRefuses = (nom: string) => [...new Set([...nom].filter((c) => !/^[a-z0-9._=\-/+]$/.test(c)))];

/**
 * An e-mail address looks complete. Loose on purpose: the received link is what
 * verifies it.
 */
export function courrielComplet(saisie: string): boolean {
  const adresse = saisie.trim();
  const at = adresse.indexOf("@");
  if (at < 1 || /\s/.test(adresse)) return false;
  const domaine = adresse.slice(at + 1);
  const morceaux = domaine.split(".");
  return !domaine.includes("@") && morceaux.length >= 2 && morceaux.every(Boolean);
}

/** Each rule in force, in plain words, and whether this password follows it. */
export function reglesMotDePasse(politique: PolitiqueMotDePasse, motDePasse: string): { texte: string; ok: boolean }[] {
  const t = i18n.t.bind(i18n);
  const regles = [{ texte: t("entry.ruleLength", { count: politique.longueur }), ok: [...motDePasse].length >= politique.longueur }];
  if (politique.chiffre) regles.push({ texte: t("entry.ruleDigit"), ok: /[0-9]/.test(motDePasse) });
  if (politique.symbole) regles.push({ texte: t("entry.ruleSymbol"), ok: /[^\p{Alphabetic}\p{N}]/u.test(motDePasse) });
  if (politique.minuscule) regles.push({ texte: t("entry.ruleLower"), ok: /\p{Lowercase}/u.test(motDePasse) });
  if (politique.majuscule) regles.push({ texte: t("entry.ruleUpper"), ok: /\p{Uppercase}/u.test(motDePasse) });
  return regles;
}

export const motDePasseAccepte = (politique: PolitiqueMotDePasse, motDePasse: string) =>
  reglesMotDePasse(politique, motDePasse).every((r) => r.ok);

/** Version of a document in the requested language, otherwise in English. */
export const documentPour = (document: DocumentServeur, langue: string) =>
  document.langues[langue] ?? document.langues.en ?? Object.values(document.langues)[0];

/**
 * Matrix code of an error, whether it comes from the Rust core (text) or is an
 * object.
 */
export function codeErreur(err: unknown): string | undefined {
  const e = err as { errcode?: string; data?: { errcode?: string } } | null;
  return e?.errcode ?? e?.data?.errcode ?? String(err).match(/\bM_[A-Z_]+/)?.[0];
}

/**
 * Refusal of the server or of the browser in one sentence; `null` when nothing
 * is to be said beyond the received message.
 */
export function phraseErreur(err: unknown, serveur: string, creer: boolean): string | null {
  const t = i18n.t.bind(i18n);
  const code = codeErreur(err);
  if (code === "M_FORBIDDEN" && creer) return t("entry.error.closed", { server: serveur });
  switch (code) {
    case "M_FORBIDDEN":
    case "M_UNAUTHORIZED": return t("entry.error.credentials");
    case "M_USER_DEACTIVATED": return t("entry.error.deactivated");
    case "M_LIMIT_EXCEEDED": return t("entry.error.rateLimited");
    case "M_USER_IN_USE": return t("entry.error.usernameTaken");
    case "M_INVALID_USERNAME": return t("entry.error.usernameInvalid");
    case "M_EXCLUSIVE": return t("entry.error.usernameReserved");
    case "M_INVALID_TOKEN": return t("entry.tokenInvalid");
    case "M_PASSWORD_TOO_SHORT": return t("entry.error.passwordShort");
    case "M_PASSWORD_NO_DIGIT": return t("entry.error.passwordDigit");
    case "M_PASSWORD_NO_SYMBOL": return t("entry.error.passwordSymbol");
    case "M_PASSWORD_NO_LOWERCASE": return t("entry.error.passwordLower");
    case "M_PASSWORD_NO_UPPERCASE": return t("entry.error.passwordUpper");
    case "M_PASSWORD_IN_DICTIONARY":
    case "M_WEAK_PASSWORD": return t("entry.error.passwordWeak");
    case "M_THREEPID_IN_USE": return t("entry.error.emailUsed");
    case "M_THREEPID_DENIED": return t("entry.error.emailDenied");
    case "M_SION_ETAPES": return t("entry.error.steps");
    case "M_SION_DELAI": return t("entry.error.expired");
    case "M_SION_NAVIGATEUR": return t("entry.error.browser", { detail: String(err).split("M_SION_NAVIGATEUR")[1]?.trim() ?? "" });
    default: return null;
  }
}
