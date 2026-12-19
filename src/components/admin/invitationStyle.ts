/** Bouton des cartes d'invitation (Administration, fenêtre d'un espace). */
export const boutonInvitation = (accent: boolean): React.CSSProperties => ({
  flex: 1, minHeight: 40, padding: "0 14px", borderRadius: 20, border: accent ? "none" : "1px solid var(--color-outline-variant)",
  background: accent ? "var(--color-primary)" : "transparent", color: accent ? "var(--color-on-primary)" : "var(--color-on-surface)",
  fontFamily: "inherit", fontSize: 13, fontWeight: 600, cursor: "pointer",
});

/** Lien d'invitation prêt à partager. */
export interface LienCree {
  lien: string;
  serveur: string;
  expire: number;
}
