/**
 * Connexion et inscription : ce qu'un serveur propose, et les règles de
 * saisie. Mêmes règles que `sion-matrix/src/entree.rs`, qui interroge le
 * serveur et mène l'entrée ; elles sont reprises ici pour répondre à chaque
 * frappe sans aller-retour.
 */
import i18n from "../i18n";
import { sonderEntrees } from "./matrixCore";
import { moteurRust } from "./moteur";
import { getRegistrationFlows } from "./matrixService";

export type GenrePorte = "invitation" | "libre" | "courriel" | "captcha" | "navigateur" | "fournisseur";

/** Une façon de créer un compte, et ce qu'elle demande en plus de
 *  l'identifiant et du mot de passe. */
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

/** Un document à accepter, dans les langues où le serveur le publie. */
export interface DocumentServeur {
  langues: Record<string, { nom: string; url: string }>;
}

export interface Entrees {
  joignable: boolean;
  logiciel: string | null;
  connexion: { motDePasse: boolean; navigateur: boolean; fournisseurs: { id?: string; nom?: string }[] };
  portes: Porte[];
  /** Renseigné seulement sans aucune porte. */
  refus: "fermee" | "etapeInconnue" | null;
  /** Domaine de la page de connexion du serveur. */
  page: string | null;
  politique: PolitiqueMotDePasse;
  conditions: DocumentServeur[];
}

/** Où en est l'entrée quand elle attend la personne. */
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

/** Demande au serveur comment on y entre ; un silence le dit injoignable. */
export async function lireEntrees(serveur: string): Promise<Entrees> {
  try {
    return moteurRust() ? await sonderEntrees(serveur) : await entreesMoteurJs(serveur);
  } catch {
    return INJOIGNABLE;
  }
}

/** Moteur JS (développement dans un navigateur) : mot de passe, et
 *  inscription libre ou par token. Le reste passe par le cœur Rust. */
async function entreesMoteurJs(serveur: string): Promise<Entrees> {
  await fetch(`${serveur}/_matrix/client/versions`).then((r) => { if (!r.ok) throw new Error(String(r.status)); });
  const { flows, disabled } = await getRegistrationFlows(serveur);
  const base: Entrees = { ...INJOIGNABLE, joignable: true, connexion: { ...INJOIGNABLE.connexion, motDePasse: true } };
  if (disabled || !flows.length) return { ...base, refus: "fermee" };
  const menees = flows.filter((f) => f.stages.every((e) => e === "m.login.dummy" || e === "m.login.registration_token"));
  if (!menees.length) return { ...base, refus: "etapeInconnue" };
  const jeton = menees.every((f) => f.stages.includes("m.login.registration_token"));
  return { ...base, portes: [{ genre: jeton ? "invitation" : "libre", jeton, courriel: false, captcha: false, conditions: false }] };
}

/** `https://Sionchat.fr/` → `sionchat.fr` : le nom que l'on montre. */
export const nomServeur = (adresse: string) => adresse.trim().replace(/^https?:\/\//i, "").replace(/\/+$/, "").toLowerCase();

/** Adresse donnée au moteur ; vide si rien n'est saisi. `http://` reste
 *  possible pour un serveur local. */
export function adresseServeur(saisie: string): string {
  const nom = nomServeur(saisie);
  if (!nom) return "";
  return `${/^\s*http:\/\//i.test(saisie) ? "http" : "https"}://${nom}`;
}

/** « @Neo:serveur » → « neo », ce que le serveur enregistrera. */
export const nomInscription = (saisie: string) => (saisie.trim().replace(/^@+/, "").split(":")[0] ?? "").toLowerCase();

/** Caractères refusés dans un nouvel identifiant, une fois chacun. */
export const caracteresRefuses = (nom: string) => [...new Set([...nom].filter((c) => !/^[a-z0-9._=\-/+]$/.test(c)))];

/** Une adresse e-mail a l'air complète. Volontairement large : c'est le lien
 *  reçu qui la vérifie. */
export function courrielComplet(saisie: string): boolean {
  const adresse = saisie.trim();
  const at = adresse.indexOf("@");
  if (at < 1 || /\s/.test(adresse)) return false;
  const domaine = adresse.slice(at + 1);
  const morceaux = domaine.split(".");
  return !domaine.includes("@") && morceaux.length >= 2 && morceaux.every(Boolean);
}

/** Chaque règle en vigueur, en clair, et si ce mot de passe la respecte. */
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

/** Version d'un document dans la langue demandée, sinon en anglais. */
export const documentPour = (document: DocumentServeur, langue: string) =>
  document.langues[langue] ?? document.langues.en ?? Object.values(document.langues)[0];

/** Code Matrix d'une erreur, qu'elle vienne du cœur Rust (texte) ou du
 *  moteur JS (objet). */
export function codeErreur(err: unknown): string | undefined {
  const e = err as { errcode?: string; data?: { errcode?: string } } | null;
  return e?.errcode ?? e?.data?.errcode ?? String(err).match(/\bM_[A-Z_]+/)?.[0];
}

/** Refus du serveur ou du navigateur en une phrase ; `null` si rien n'est à
 *  dire de plus que le message reçu. */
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
