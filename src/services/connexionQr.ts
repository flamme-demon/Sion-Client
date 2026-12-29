/**
 * Sign-in of a phone with a QR code.
 *
 * The computer, already signed in, gets from the server a single-use sign-in
 * token (`m.login.token`, ~2 min, after confirming the password) and shows it
 * as a QR code with the address of the server; the phone scans it and signs in
 * without typing anything. The verification of the device follows, through the
 * standard Matrix verification QR code (or the emojis, or the recovery key).
 *
 * The token is worth a password during its short life: the QR code is only for
 * oneself.
 */

const PREFIXE = "sion://connexion?";

export interface ConnexionQr {
  /** Address of the Matrix server (`https://…`). */
  serveur: string;
  /** Account concerned, to show it before signing in. */
  utilisateur: string;
  jeton: string;
}

/**
 * `null` when it is not a Sion sign-in QR code (or one of a future version).
 */
export function lireConnexionQr(texte: string): ConnexionQr | null {
  if (!texte.startsWith(PREFIXE)) return null;
  const p = new URLSearchParams(texte.slice(PREFIXE.length));
  const serveur = p.get("s") ?? "";
  const utilisateur = p.get("u") ?? "";
  const jeton = p.get("t") ?? "";
  if (p.get("v") !== "1" || !jeton || !/^https?:\/\/[^\s/]+/.test(serveur)) return null;
  return { serveur, utilisateur, jeton };
}
