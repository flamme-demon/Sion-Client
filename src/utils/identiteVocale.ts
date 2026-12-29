/**
 * LiveKit identities of the participants: `@user:server:DEVICE`.
 *
 * One account can be in a call from several devices (computer and phone): "it
 * is me" means "it is THIS device", or the local state (microphone, deafened)
 * would show on both lines.
 */

/** Device of an identity (`@alice:hs:DEVICE` → `DEVICE`). */
export function appareilDeIdentite(identite: string): string | null {
  const m = identite.match(/^@[^:]+:[^:]+:(.+)$/);
  return m ? m[1] : null;
}

/**
 * Is the identity that of this device? Without a known device (old session),
 * falls back to the account.
 */
export function estCetAppareil(
  identite: string,
  moi: string | null | undefined,
  appareil: string | null | undefined,
): boolean {
  if (!moi) return false;
  if (identite === moi) return true;
  if (!appareil) return identite.startsWith(moi + ":");
  return identite === `${moi}:${appareil}`;
}
