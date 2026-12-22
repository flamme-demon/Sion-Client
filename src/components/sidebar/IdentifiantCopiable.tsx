import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Icone } from "../entree/pieces";
import "./AccountPopover.css";

/** Identifiant Matrix : un toucher le copie. */
export function IdentifiantCopiable({ id }: { id: string }) {
  const { t } = useTranslation();
  const [copie, setCopie] = useState(false);
  const copier = () => navigator.clipboard.writeText(id).then(() => {
    setCopie(true);
    setTimeout(() => setCopie(false), 1500);
  }).catch(() => {});
  return (
    <button type="button" className="sion-compte-id" data-copie={copie || undefined} aria-label={copie ? t("account.idCopied") : t("account.copyId")} aria-live="polite" onClick={() => void copier()}>
      <span>{id}</span>
      <Icone nom={copie ? "coche" : "copier"} taille={14} />
    </button>
  );
}
