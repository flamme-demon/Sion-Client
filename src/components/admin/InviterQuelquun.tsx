import { useState } from "react";
import { useTranslation } from "react-i18next";
import i18n from "../../i18n";
import { creerInvitation, type DureeInvitation } from "../../services/invitationsEmises";
import { useAuthStore } from "../../stores/useAuthStore";
import { QrImage } from "../qr/QrImage";
import { boutonInvitation, type LienCree } from "./invitationStyle";

type Duree = DureeInvitation;


/** Lien prêt : QR code, échéance, Partager (menu d'Android) et Copier. */
export function CarteLien({ creee, titre, pied, onAutre }: { creee: LienCree; titre: string; pied?: string; onAutre?: () => void }) {
  const { t } = useTranslation();
  const [copie, setCopie] = useState(false);
  const titrePartage = t("admin.invite.shareTitle", { server: creee.serveur });
  const copier = async () => {
    await navigator.clipboard.writeText(creee.lien).then(() => setCopie(true), () => {});
  };
  const partager = async () => {
    // Appelé depuis le clic : le menu Partager d'Android garde l'activation.
    if (window.__SION_PARTAGE__?.partagerLien(titrePartage, creee.lien)) return;
    if (navigator.share) {
      await navigator.share({ title: titrePartage, url: creee.lien }).catch(() => {});
      return;
    }
    await copier();
  };
  const date = new Date(creee.expire * 1000).toLocaleDateString(i18n.language, { day: "numeric", month: "long" });
  return (
    <>
      <div style={{ display: "flex", justifyContent: "center" }}>
        <QrImage texte={creee.lien} taille={200} alt={t("admin.invite.qrAlt")} />
      </div>
      <div style={{ fontSize: 13, fontWeight: 600, color: "var(--color-primary)", textAlign: "center" }}>{titre}</div>
      <div style={{ fontSize: 12, color: "var(--color-on-surface-variant)", textAlign: "center" }}>{t("admin.invite.validUntil", { date })}</div>
      <div style={{ display: "flex", gap: 8 }}>
        <button type="button" onClick={() => void partager()} style={boutonInvitation(true)}>{t("admin.invite.share")}</button>
        <button type="button" onClick={() => void copier()} style={boutonInvitation(false)}>
          {copie ? t("admin.invite.copied") : t("admin.invite.copy")}
        </button>
      </div>
      <div style={{ fontSize: 11, lineHeight: 1.45, color: "var(--color-outline)" }}>{pied ?? t("admin.invite.scanHint")}</div>
      {onAutre && <button type="button" onClick={onAutre} style={boutonInvitation(false)}>{t("admin.invite.another")}</button>}
    </>
  );
}

/**
 * « Inviter quelqu'un » (Administration, Android) : un token à usage unique
 * dans un lien de la page Sion et un QR code. Le lien part par le menu
 * Partager d'Android ; le QR code se scanne depuis l'écran d'inscription de
 * Sion sur un autre téléphone.
 */
export function InviterQuelquun({ onCree }: { onCree?: () => void }) {
  const { t } = useTranslation();
  const [ouvert, setOuvert] = useState(false);
  const [duree, setDuree] = useState<Duree>("week");
  const [occupe, setOccupe] = useState(false);
  const [erreur, setErreur] = useState<string | null>(null);
  const [creee, setCreee] = useState<LienCree | null>(null);

  const creer = async () => {
    setOccupe(true);
    setErreur(null);
    try {
      const cree = await creerInvitation(useAuthStore.getState().credentials?.userId ?? "", duree);
      if (!cree) throw new Error(t("admin.invite.failed"));
      setCreee(cree);
      onCree?.();
    } catch (e) {
      setErreur(e instanceof Error ? e.message : String(e));
    } finally {
      setOccupe(false);
    }
  };

  const bouton = boutonInvitation;

  return (
    <div style={{ background: "var(--color-surface-container)", borderRadius: 16, padding: "14px 16px", display: "flex", flexDirection: "column", gap: 10 }}>
      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
        <div style={{ fontSize: 11, fontWeight: 600, textTransform: "uppercase", letterSpacing: "0.06em", color: "var(--color-on-surface-variant)" }}>
          {t("admin.invite.title")}
        </div>
        <button
          type="button"
          onClick={() => { setOuvert(!ouvert); setCreee(null); setErreur(null); }}
          style={{ ...bouton(!ouvert), flex: "none", minHeight: 32, fontSize: 12 }}
        >
          {ouvert ? t("admin.invite.close") : t("admin.invite.open")}
        </button>
      </div>
      {!ouvert && <div style={{ fontSize: 12, lineHeight: 1.45, color: "var(--color-on-surface-variant)" }}>{t("admin.invite.explanation")}</div>}
      {ouvert && !creee && (
        <>
          <div style={{ fontSize: 12, color: "var(--color-on-surface-variant)" }}>{t("admin.invite.duration")}</div>
          <div style={{ display: "flex", gap: 4, padding: 3, borderRadius: 12, background: "var(--color-surface-container-high)" }}>
            {(["day", "week", "month"] as const).map((d) => (
              <button
                key={d}
                type="button"
                onClick={() => setDuree(d)}
                style={{
                  flex: 1, minHeight: 34, border: "none", borderRadius: 9, fontFamily: "inherit", fontSize: 12, fontWeight: 600, cursor: "pointer",
                  background: duree === d ? "var(--color-primary)" : "transparent",
                  color: duree === d ? "var(--color-on-primary)" : "var(--color-on-surface-variant)",
                }}
              >
                {t(`admin.invite.${d}`)}
              </button>
            ))}
          </div>
          <div style={{ fontSize: 11, lineHeight: 1.45, color: "var(--color-outline)" }}>{t("admin.invite.onceHelp")}</div>
          {erreur && <div style={{ fontSize: 12, color: "var(--color-error)" }}>{erreur}</div>}
          <button type="button" disabled={occupe} onClick={() => void creer()} style={{ ...bouton(true), opacity: occupe ? 0.6 : 1 }}>
            {occupe ? t("admin.invite.creating") : t("admin.invite.create")}
          </button>
        </>
      )}
      {ouvert && creee && <CarteLien creee={creee} titre={t("admin.invite.ready")} onAutre={() => setCreee(null)} />}
    </div>
  );
}
