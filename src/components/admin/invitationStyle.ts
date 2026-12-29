/** Button of the invitation cards (Administration, window of a space). */
export const boutonInvitation = (accent: boolean): React.CSSProperties => ({
  flex: 1, minHeight: 40, padding: "0 14px", borderRadius: 20, border: accent ? "none" : "1px solid var(--color-outline-variant)",
  background: accent ? "var(--color-primary)" : "transparent", color: accent ? "var(--color-on-primary)" : "var(--color-on-surface)",
  fontFamily: "inherit", fontSize: 13, fontWeight: 600, cursor: "pointer",
});

/** Invitation link ready to share. */
export interface LienCree {
  lien: string;
  serveur: string;
  expire: number;
}
