import { useTranslation } from "react-i18next";
import { useBibliothequeActive } from "../../hooks/useBibliothequeActive";

/** A discreet indication of the team whose sounds and memes are in use. */
export function ContexteBoard() {
  const { t } = useTranslation();
  const contexte = useBibliothequeActive();
  if (!contexte.vocalId && !contexte.espaceId) return null;
  const space = contexte.espaceNom ?? contexte.vocalNom ?? t("boards.server");
  const texte = contexte.vocalId
    ? t("boards.voiceContext", { space }) : space;
  const title = contexte.vocalId
    ? t("boards.voiceContextHint", { space, room: contexte.vocalNom ?? space }) : space;
  return <span className="sion-contexte-board" data-contexte-board={contexte.vocalId ? "vocal" : "espace"} title={title}>{texte}</span>;
}
