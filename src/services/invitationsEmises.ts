/**
 * Invitations created by this admin (Administration › Tokens): a single-use
 * token (`!admin token issue --once`) put in a link of the Sion page.
 *
 * Continuwuity only accepts one limit per token (`--once` OR `--max-age`): Sion
 * records the chosen expiry and revokes the expired invitation itself, the next
 * time the list of the tokens is read on this device. Same rule as on the
 * computer (sion-gpui/src/ui/admin_menu/invite.rs).
 *
 * An invitation may lead to a space. The sign-up notice of the server does not
 * say which token was used: an invitation for a space that disappears from the
 * list before its expiry is recorded as "used", and the next account approval
 * offers this space for 30 days.
 */
import { sendAdminCommand } from "./adminCommandService";
import { lienInvitation } from "./matrixCore";

const CLE = "sion_invitations_emises";
const TOKEN = /^[A-Za-z0-9._~-]{1,64}$/;

export interface InvitationEmise {
  token: string;
  /** Expiry, in UNIX seconds. */
  expire: number;
  /** Space the link leads to. */
  espace?: string;
  /** Seen missing from the list before its expiry (UNIX seconds): it was used. */
  utilisee?: number;
  /** Account approved in this space thanks to this invitation. */
  admis?: string;
}

const GARDEE_UTILISEE = 30 * 86_400;

function lire(): InvitationEmise[] {
  try {
    const brut = JSON.parse(localStorage.getItem(CLE) ?? "[]") as unknown;
    return Array.isArray(brut)
      ? brut.filter((e): e is InvitationEmise => !!e && typeof e.token === "string" && TOKEN.test(e.token) && Number.isFinite(e.expire)
        && (e.espace === undefined || typeof e.espace === "string")
        && (e.utilisee === undefined || Number.isFinite(e.utilisee))
        && (e.admis === undefined || typeof e.admis === "string"))
      : [];
  } catch {
    return [];
  }
}

function ecrire(liste: InvitationEmise[]): void {
  if (liste.length) localStorage.setItem(CLE, JSON.stringify(liste));
  else localStorage.removeItem(CLE);
}

function noterInvitation(invitation: InvitationEmise): void {
  ecrire([...lire().filter((e) => e.token !== invitation.token), invitation]);
}

/**
 * Records to keep and tokens to revoke: an expired invitation still listed is
 * due. A record whose token is no longer listed is forgotten, except an
 * invitation for a space that disappeared before its expiry: it was used.
 */
export function trier(liste: InvitationEmise[], listes: string[], maintenant: number) {
  const gardees: InvitationEmise[] = [];
  const dues: string[] = [];
  for (const e of liste) {
    if (!listes.includes(e.token)) {
      if (!e.espace || e.admis) continue;
      if (e.utilisee !== undefined) {
        if (maintenant - e.utilisee <= GARDEE_UTILISEE) gardees.push(e);
      } else if (e.expire > maintenant) {
        gardees.push({ ...e, utilisee: maintenant });
      }
      continue;
    }
    if (e.expire <= maintenant) dues.push(e.token);
    gardees.push(e);
  }
  return { gardees, dues };
}

/**
 * Space to offer at the approval: that of the most recently used invitation,
 * not attributed yet, among the joined spaces.
 */
export function espaceSuggere(rejoints: string[], liste: InvitationEmise[] = lire()): string | null {
  let choisi: InvitationEmise | null = null;
  for (const e of liste) {
    if (e.admis || e.utilisee === undefined || !e.espace || !rejoints.includes(e.espace)) continue;
    if (!choisi || e.utilisee > (choisi.utilisee ?? 0)) choisi = e;
  }
  return choisi?.espace ?? null;
}

/**
 * Account approved in `espace`: the most recent used invitation for this space
 * is attributed to it.
 */
export function attribuer(liste: InvitationEmise[], espace: string, utilisateur: string): InvitationEmise[] | null {
  let index = -1;
  liste.forEach((e, i) => {
    if (e.admis || e.utilisee === undefined || e.espace !== espace) return;
    if (index === -1 || e.utilisee > (liste[index].utilisee ?? 0)) index = i;
  });
  if (index === -1) return null;
  return liste.map((e, i) => (i === index ? { ...e, admis: utilisateur } : e));
}

export function marquerAdmis(espace: string, utilisateur: string): void {
  const liste = attribuer(lire(), espace, utilisateur);
  if (liste) ecrire(liste);
}

const SECONDES_DUREE = { day: 86_400, week: 7 * 86_400, month: 30 * 86_400 } as const;
export type DureeInvitation = keyof typeof SECONDES_DUREE;

/**
 * Creates a single-use invitation (server admin): token, local record and link
 * of the Sion page, which leads to `espace` when given.
 */
export async function creerInvitation(utilisateur: string, duree: DureeInvitation, espace?: string) {
  const serveur = utilisateur.slice(utilisateur.indexOf(":") + 1);
  if (!utilisateur.includes(":") || !serveur) throw new Error("compte invalide");
  const token = tokenEmis(await sendAdminCommand("!admin token issue --once"));
  if (!token) return null;
  const expire = Math.floor(Date.now() / 1000) + SECONDES_DUREE[duree];
  noterInvitation({ token, expire, ...(espace ? { espace } : {}) });
  const lien = await lienInvitation({ serveur, jeton: token, expire, ...(espace ? { espace } : {}) });
  console.info("[Sion][admin] invitation créée pour", serveur);
  return { lien, serveur, expire };
}

/**
 * After reading the list of the tokens: revokes the expired invitations.
 * Returns true when at least one revocation succeeded (the list must be read
 * again).
 */
export async function revoquerInvitationsEchues(listes: string[]): Promise<boolean> {
  const { gardees, dues } = trier(lire(), listes, Date.now() / 1000);
  ecrire(gardees);
  let revoque = false;
  for (const token of dues) {
    try {
      await sendAdminCommand(`!admin token revoke ${token}`);
      revoque = true;
      console.info("[Sion][admin] invitation échue : token révoqué");
    } catch (e) {
      console.warn("[Sion][admin] révocation d'une invitation échue impossible :", e);
    }
  }
  return revoque;
}

/**
 * Token read in the answer of the bot to `!admin token issue`: "New
 * registration token issued: `<token>`. …" (like `extract_issued_token` on the
 * computer). Never a typed value: only the server generates it.
 */
export function tokenEmis(reponse: string): string | null {
  const texte = reponse.replace(/<[^>]+>/g, " ");
  const position = texte.toLowerCase().indexOf("issued:");
  if (position === -1) return null;
  for (const mot of texte.slice(position + "issued:".length).split(/[^A-Za-z0-9._~-]+/)) {
    if (mot.length >= 6 && mot.length <= 64 && /[A-Za-z]/.test(mot)) return mot;
  }
  return null;
}
