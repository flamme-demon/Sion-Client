import { useState } from "react";
import { useTranslation } from "react-i18next";
import i18n from "../../i18n";
import { useAuthStore } from "../../stores/useAuthStore";
import { Attente, CadreEntree, type Aide } from "./pieces";

/**
 * Account suspended at sign-up: an admin must accept it. `App` checks again by
 * itself every 30 s and when coming back to the application.
 */
export function AttenteValidation() {
  const { t } = useTranslation();
  const compte = useAuthStore((s) => s.credentials?.userId ?? "");
  const cree = useAuthStore((s) => s.compteCree);
  const [occupe, setOccupe] = useState(false);
  const [note, setNote] = useState<Aide>();
  const verifier = async () => {
    setOccupe(true);
    try {
      await useAuthStore.getState().checkSuspendedStatus();
      setNote({ texte: t("entry.approvalChecked", { time: new Date().toLocaleTimeString(i18n.language, { hour: "2-digit", minute: "2-digit" }) }) });
    } catch (e) {
      setNote({ texte: t("entry.approvalFailed", { error: e instanceof Error ? e.message : String(e) }), ton: "erreur" });
    }
    setOccupe(false);
  };
  return (
    <CadreEntree>
      <Attente
        icone="sablier"
        titre={cree ? t("entry.approvalNewTitle") : t("entry.approvalTitle")}
        texte={t("entry.approvalText", { address: compte })}
        note={note}
        action={{ nom: occupe ? t("common.checking") : t("entry.approvalCheck"), faire: () => void verifier(), actif: !occupe }}
        autre={{ nom: t("entry.signOut"), faire: () => useAuthStore.getState().logout() }}
      />
    </CadreEntree>
  );
}
