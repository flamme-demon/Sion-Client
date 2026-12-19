import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import i18n from "../../i18n";
import { creerInvitation } from "../../services/invitationsEmises";
import { repondreDemande, type DemandeInvitation } from "../../services/matrixCore";
import { nomLocal, useDemandesStore } from "../../services/demandesInvitation";
import { useAuthStore } from "../../stores/useAuthStore";
import { boutonInvitation } from "./invitationStyle";

const date = (ms: number) => new Date(ms).toLocaleDateString(i18n.language, { day: "numeric", month: "short" });

/**
 * Administration › demandes d'invitation des membres : « Créer le lien »
 * (token à usage unique, valable 7 jours, qui mène à l'espace demandé) ou
 * « Refuser », avec un mot facultatif. La réponse part dans le salon de
 * demandes du membre.
 */
export function DemandesInvitation({ onCree }: { onCree?: () => void }) {
  const { t } = useTranslation();
  const { demandes, chargement, erreur, charger } = useDemandesStore();
  const moi = useAuthStore((s) => s.credentials?.userId ?? "");
  const [occupe, setOccupe] = useState<string | null>(null);
  const [echec, setEchec] = useState<{ id: string; message: string } | null>(null);
  const [refus, setRefus] = useState<{ id: string; note: string } | null>(null);

  useEffect(() => {
    void charger();
  }, [charger]);

  const autres = (demandes ?? []).filter((d) => d.auteur !== moi);
  const ouvertes = autres.filter((d) => !d.reponse);
  const visibles = [...ouvertes, ...autres.filter((d) => d.reponse).slice(0, 5)];

  const repondre = async (demande: DemandeInvitation, lien: boolean, note = "") => {
    setOccupe(demande.event_id);
    setEchec(null);
    try {
      if (lien) {
        const cree = await creerInvitation(moi, "week", demande.espace);
        if (!cree) throw new Error(t("admin.invite.failed"));
        const jour = new Date(cree.expire * 1000).toLocaleDateString(i18n.language, { day: "numeric", month: "long" });
        await repondreDemande(demande.salon, demande.event_id, t("admin.asks.replyBody", { link: cree.lien, date: jour }), cree.lien, cree.expire);
        onCree?.();
      } else {
        const corps = note ? t("admin.asks.refusedBodyNote", { note }) : t("admin.asks.refusedBody");
        await repondreDemande(demande.salon, demande.event_id, corps, undefined, undefined, note || undefined);
        setRefus(null);
      }
      await charger();
    } catch (e) {
      setEchec({ id: demande.event_id, message: e instanceof Error ? e.message : String(e) });
    } finally {
      setOccupe(null);
    }
  };

  const petit = (accent: boolean, danger = false): React.CSSProperties => ({
    ...boutonInvitation(accent), flex: "none", minHeight: 32, fontSize: 12,
    ...(danger ? { color: "var(--color-error)", borderColor: "var(--color-error)" } : {}),
  });

  return (
    <div style={{ background: "var(--color-surface-container)", borderRadius: 16, padding: "14px 16px", display: "flex", flexDirection: "column", gap: 10 }}>
      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
        <div style={{ fontSize: 11, fontWeight: 600, textTransform: "uppercase", letterSpacing: "0.06em", color: "var(--color-on-surface-variant)" }}>
          {t("admin.asks.title")} · {ouvertes.length}
        </div>
        <button type="button" onClick={() => void charger()} disabled={chargement} style={{ ...petit(false), opacity: chargement ? 0.6 : 1 }}>
          {t("admin.asks.refresh")}
        </button>
      </div>
      {erreur && <div style={{ fontSize: 12, color: "var(--color-error)" }}>{erreur}</div>}
      {!visibles.length && (
        <div style={{ fontSize: 12, lineHeight: 1.45, color: "var(--color-on-surface-variant)" }}>
          {demandes === null && chargement ? t("admin.asks.loading") : t("admin.asks.none")}
        </div>
      )}
      {visibles.map((d) => (
        <div key={d.event_id} style={{ display: "flex", flexDirection: "column", gap: 6, padding: "10px 0", borderTop: "1px solid var(--color-outline-variant)" }}>
          <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
            <span style={{ fontSize: 14, fontWeight: 600 }}>{nomLocal(d.auteur)}</span>
            <span style={{ fontSize: 11, padding: "1px 8px", borderRadius: 8, background: "var(--color-secondary-container)", color: "var(--color-on-secondary-container)" }}>
              {d.espace_nom ? t("admin.asks.forSpace", { space: d.espace_nom }) : t("admin.asks.noSpace")}
            </span>
          </div>
          <div style={{ fontSize: 11, color: "var(--color-outline)" }}>{d.auteur} · {date(d.ts)}</div>
          {d.note && <div style={{ fontSize: 13 }}>« {d.note} »</div>}
          {d.reponse && (
            <div style={{ fontSize: 12, color: d.reponse.lien ? "var(--color-primary)" : "var(--color-on-surface-variant)" }}>
              {t(d.reponse.lien ? "admin.asks.linkSentBy" : "admin.asks.refusedBy", { name: nomLocal(d.reponse.par) })}
            </div>
          )}
          {echec?.id === d.event_id && <div style={{ fontSize: 12, color: "var(--color-error)" }}>{echec.message}</div>}
          {!d.reponse && refus?.id === d.event_id && (
            <input
              autoFocus
              value={refus.note}
              maxLength={500}
              onChange={(e) => setRefus({ id: d.event_id, note: e.target.value })}
              placeholder={t("admin.asks.refuseNote", { name: nomLocal(d.auteur) })}
              aria-label={t("admin.asks.refuseNote", { name: nomLocal(d.auteur) })}
              style={{ minHeight: 38, borderRadius: 10, border: "1px solid var(--color-outline-variant)", background: "var(--color-surface)", color: "var(--color-on-surface)", padding: "0 10px", fontFamily: "inherit", fontSize: 13 }}
            />
          )}
          {!d.reponse && (
            <div style={{ display: "flex", gap: 8, justifyContent: "flex-end" }}>
              {refus?.id === d.event_id ? (
                <>
                  <button type="button" onClick={() => setRefus(null)} style={petit(false)}>{t("admin.asks.cancel")}</button>
                  <button type="button" disabled={occupe !== null} onClick={() => void repondre(d, false, refus.note.trim())} style={petit(false, true)}>
                    {t("admin.asks.refuseConfirm")}
                  </button>
                </>
              ) : (
                <>
                  <button type="button" disabled={occupe !== null} onClick={() => setRefus({ id: d.event_id, note: "" })} style={petit(false, true)}>
                    {t("admin.asks.refuse")}
                  </button>
                  <button type="button" disabled={occupe !== null} onClick={() => void repondre(d, true)} style={{ ...petit(true), opacity: occupe ? 0.6 : 1 }}>
                    {occupe === d.event_id ? t("admin.invite.creating") : t("admin.asks.createLink")}
                  </button>
                </>
              )}
            </div>
          )}
        </div>
      ))}
      {ouvertes.length > 0 && <div style={{ fontSize: 11, lineHeight: 1.45, color: "var(--color-outline)" }}>{t("admin.asks.validity")}</div>}
    </div>
  );
}
