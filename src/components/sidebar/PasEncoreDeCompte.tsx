import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import i18n from "../../i18n";
import { creerInvitation } from "../../services/invitationsEmises";
import { demanderInvitation, lireInvitation } from "../../services/matrixCore";
import { lienPret, maDemande, nomLocal, useDemandesStore } from "../../services/demandesInvitation";
import { useAdminStore } from "../../stores/useAdminStore";
import { useAuthStore } from "../../stores/useAuthStore";
import { CarteLien } from "../admin/InviterQuelquun";
import { boutonInvitation, type LienCree } from "../admin/invitationStyle";

/**
 * Fenêtre d'un espace › Membres : « Pas encore de compte ? ». Un admin du
 * serveur crée un lien qui mène à cet espace ; un membre le demande aux
 * admins publiés par le serveur, et le lien revient ici.
 */
export function PasEncoreDeCompte({ espaceId, espaceNom }: { espaceId: string; espaceNom: string }) {
  const { t } = useTranslation();
  const moi = useAuthStore((s) => s.credentials?.userId ?? "");
  const nomAffiche = useAuthStore((s) => s.credentials?.displayName);
  const admin = useAdminStore((s) => s.isAdmin) === true;
  const { demandes, contacts, chargement, charger, ecartees, ecarter } = useDemandesStore();
  const serveur = moi.slice(moi.indexOf(":") + 1);
  const [cree, setCree] = useState<LienCree | null>(null);
  const [occupe, setOccupe] = useState(false);
  const [erreur, setErreur] = useState<string | null>(null);
  const [note, setNote] = useState("");
  const [lienRecu, setLienRecu] = useState<LienCree | null>(null);
  // Heure de la dernière lecture : un lien revenu échu ne se présente plus.
  const [maintenant, setMaintenant] = useState(() => Math.floor(Date.now() / 1000));

  useEffect(() => {
    if (!admin) void charger().then(() => setMaintenant(Math.floor(Date.now() / 1000)));
  }, [admin, charger, espaceId]);

  const demande = demandes ? maDemande(demandes, moi, espaceId) : undefined;
  const affichee = demande && !ecartees.includes(demande.event_id) ? demande : undefined;
  const pret = affichee ? lienPret(affichee, maintenant) : null;

  // Le lien revenu : son serveur et son échéance viennent du lien lui-même.
  useEffect(() => {
    let actif = true;
    if (!pret) {
      queueMicrotask(() => { if (actif) setLienRecu(null); });
      return () => { actif = false; };
    }
    void lireInvitation(pret.lien).then((invitation) => {
      if (actif && invitation) setLienRecu({ lien: pret.lien, serveur: invitation.serveur, expire: invitation.expire ?? pret.expire ?? 0 });
    });
    return () => { actif = false; };
  }, [pret?.lien, pret?.expire]); // eslint-disable-line react-hooks/exhaustive-deps

  const creer = async () => {
    setOccupe(true);
    setErreur(null);
    try {
      const resultat = await creerInvitation(moi, "week", espaceId);
      if (!resultat) throw new Error(t("admin.invite.failed"));
      setCree(resultat);
    } catch (e) {
      setErreur(e instanceof Error ? e.message : String(e));
    } finally {
      setOccupe(false);
    }
  };

  const envoyer = async () => {
    setOccupe(true);
    setErreur(null);
    try {
      const nom = nomAffiche?.trim() || nomLocal(moi);
      await demanderInvitation(
        t("spaces.newcomer.body", { name: nom, space: espaceNom }),
        t("spaces.newcomer.roomName", { name: nom }),
        espaceId,
        espaceNom,
        note.trim() || undefined,
      );
      setNote("");
      await charger();
    } catch (e) {
      setErreur(e instanceof Error ? e.message : String(e));
    } finally {
      setOccupe(false);
    }
  };

  const texte: React.CSSProperties = { fontSize: 12, lineHeight: 1.45, color: "var(--color-on-surface-variant)" };
  let contenu: React.ReactNode;
  if (admin) {
    contenu = cree ? (
      <CarteLien creee={cree} titre={t("spaces.newcomer.spaceReady")} onAutre={() => setCree(null)} />
    ) : (
      <>
        <div style={texte}>{t("spaces.newcomer.adminHint")}</div>
        {erreur && <div style={{ fontSize: 12, color: "var(--color-error)" }}>{erreur}</div>}
        <button type="button" disabled={occupe} onClick={() => void creer()} style={{ ...boutonInvitation(true), opacity: occupe ? 0.6 : 1 }}>
          {occupe ? t("admin.invite.creating") : t("spaces.newcomer.adminCreate")}
        </button>
      </>
    );
  } else if (affichee && !affichee.reponse) {
    const jour = new Date(affichee.ts).toLocaleDateString(i18n.language, { day: "numeric", month: "long" });
    contenu = <div role="status" style={{ fontSize: 13 }}>{t("spaces.newcomer.pending", { date: jour })}</div>;
  } else if (affichee && pret) {
    contenu = lienRecu ? (
      <CarteLien creee={lienRecu} titre={t("spaces.newcomer.ready")} pied={t("spaces.newcomer.readyBy", { name: nomLocal(affichee.reponse!.par) })} />
    ) : null;
  } else if (affichee?.reponse) {
    const par = nomLocal(affichee.reponse.par);
    const message = affichee.reponse.lien
      ? t("spaces.newcomer.expired")
      : affichee.reponse.note
        ? t("spaces.newcomer.refusedNote", { name: par, note: affichee.reponse.note })
        : t("spaces.newcomer.refused", { name: par });
    contenu = (
      <>
        <div role="status" style={{ fontSize: 13 }}>{message}</div>
        <button type="button" onClick={() => ecarter([affichee.event_id])} style={boutonInvitation(false)}>{t("spaces.newcomer.again")}</button>
      </>
    );
  } else if (demandes !== null && !contacts.length) {
    contenu = <div style={texte}>{t("spaces.newcomer.noContacts")}</div>;
  } else {
    contenu = (
      <>
        <div style={texte}>{t("spaces.newcomer.memberHint")}</div>
        <input
          value={note}
          maxLength={500}
          onChange={(e) => setNote(e.target.value)}
          placeholder={t("spaces.newcomer.note")}
          aria-label={t("spaces.newcomer.note")}
          style={{ minHeight: 40, borderRadius: 10, border: "1px solid var(--color-outline-variant)", background: "var(--color-surface)", color: "var(--color-on-surface)", padding: "0 10px", fontFamily: "inherit", fontSize: 13 }}
        />
        {erreur && <div style={{ fontSize: 12, color: "var(--color-error)" }}>{erreur}</div>}
        <button type="button" disabled={occupe || demandes === null || chargement} onClick={() => void envoyer()} style={{ ...boutonInvitation(true), opacity: occupe ? 0.6 : 1 }}>
          {occupe ? t("spaces.newcomer.sending") : t("spaces.newcomer.send")}
        </button>
      </>
    );
  }

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 10, marginTop: 14, padding: "12px 14px", borderRadius: 14, background: "var(--color-surface-container-high)" }}>
      <div style={{ fontSize: 13, fontWeight: 600 }}>{t("spaces.newcomer.title", { server: serveur })}</div>
      {contenu}
    </div>
  );
}
