/**
 * Invitations créées par cet admin (Administration › Tokens) : un token à
 * usage unique (`!admin token issue --once`) mis dans un lien de la page Sion.
 *
 * Continuwuity n'accepte qu'une limite par token (`--once` OU `--max-age`) :
 * Sion note l'échéance choisie et révoque lui-même l'invitation échue, à la
 * relecture suivante de la liste des tokens sur cet appareil. Même règle que
 * l'ordinateur (sion-gpui/src/ui/admin_menu/invite.rs).
 *
 * Une invitation peut mener à un espace. L'avis d'inscription du serveur ne
 * dit pas quel token a servi : une invitation pour un espace qui disparaît de
 * la liste avant son échéance est notée « utilisée », et la validation du
 * compte suivant propose cet espace pendant 30 jours.
 */
import { sendAdminCommand } from "./adminCommandService";
import { lienInvitation } from "./matrixCore";

const CLE = "sion_invitations_emises";
const TOKEN = /^[A-Za-z0-9._~-]{1,64}$/;

export interface InvitationEmise {
  token: string;
  /** Échéance, en secondes UNIX. */
  expire: number;
  /** Espace où mène le lien. */
  espace?: string;
  /** Vue absente de la liste avant son échéance (secondes UNIX) : elle a servi. */
  utilisee?: number;
  /** Compte validé dans cet espace grâce à cette invitation. */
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

export function noterInvitation(invitation: InvitationEmise): void {
  ecrire([...lire().filter((e) => e.token !== invitation.token), invitation]);
}

/** Fiches à garder et tokens à révoquer : une invitation échue encore listée
 *  est due. Une fiche dont le token n'est plus listé est oubliée, sauf une
 *  invitation pour un espace disparue avant son échéance : elle a servi. */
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

/** Espace à proposer à la validation : celui de l'invitation utilisée le plus
 *  récemment, pas encore attribuée, parmi les espaces rejoints. */
export function espaceSuggere(rejoints: string[], liste: InvitationEmise[] = lire()): string | null {
  let choisi: InvitationEmise | null = null;
  for (const e of liste) {
    if (e.admis || e.utilisee === undefined || !e.espace || !rejoints.includes(e.espace)) continue;
    if (!choisi || e.utilisee > (choisi.utilisee ?? 0)) choisi = e;
  }
  return choisi?.espace ?? null;
}

/** Compte validé dans `espace` : l'invitation utilisée la plus récente pour
 *  cet espace lui est attribuée. */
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

export const SECONDES_DUREE = { day: 86_400, week: 7 * 86_400, month: 30 * 86_400 } as const;
export type DureeInvitation = keyof typeof SECONDES_DUREE;

/** Crée une invitation à usage unique (admin du serveur) : token, fiche
 *  locale et lien de la page Sion, qui mène à `espace` s'il est donné. */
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

/** Après une lecture de la liste des tokens : révoque les invitations échues.
 *  Rend vrai si au moins une révocation a abouti (la liste est à relire). */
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

/** Token lu dans la réponse du robot à `!admin token issue` : « New
 *  registration token issued: `<token>`. … » (comme `extract_issued_token`
 *  de l'ordinateur). Jamais une valeur saisie : seul le serveur le génère. */
export function tokenEmis(reponse: string): string | null {
  const texte = reponse.replace(/<[^>]+>/g, " ");
  const position = texte.toLowerCase().indexOf("issued:");
  if (position === -1) return null;
  for (const mot of texte.slice(position + "issued:".length).split(/[^A-Za-z0-9._~-]+/)) {
    if (mot.length >= 6 && mot.length <= 64 && /[A-Za-z]/.test(mot)) return mot;
  }
  return null;
}
