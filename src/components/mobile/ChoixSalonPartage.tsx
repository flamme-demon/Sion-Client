import { useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { deposerPartage, salonsProposables, usePartageRecuStore, type PartageRecu } from "../../services/partageRecu";
import { useAppStore } from "../../stores/useAppStore";
import { useEspacesStore } from "../../stores/useEspacesStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import type { Channel } from "../../types/matrix";
import { CloseIcon } from "../icons";
import { ChannelIcon } from "../sidebar/ChannelIcon";
import "./ChoixSalonPartage.css";

/** « Envoyer dans… » : le salon où déposer ce qu'une autre application partage. */
export function ChoixSalonPartage() {
  const partage = usePartageRecuStore((s) => s.partage);
  // Un nouveau partage repart d'une recherche vide.
  return partage ? <Choix key={partage.fichiers[0]?.id ?? partage.texte} partage={partage} /> : null;
}

function Choix({ partage }: { partage: PartageRecu }) {
  const { t } = useTranslation();
  const salons = useMatrixStore((s) => s.channels);
  const quittes = useEspacesStore((s) => s.salonsQuittes);
  const [recherche, setRecherche] = useState("");
  const [depot, setDepot] = useState<string | null>(null);
  const oublier = usePartageRecuStore((s) => s.oublier);
  const { fichiers, texte, ignores } = partage;
  const proposes = salonsProposables(salons, quittes, recherche);

  const choisir = async (salon: Channel) => {
    if (depot) return;
    setDepot(salon.id);
    const { tropLourds, illisibles } = await deposerPartage(partage, salon);
    // Un autre partage a pu arriver pendant la lecture : il garde l'écran.
    if (usePartageRecuStore.getState().partage === partage) oublier();
    const soucis = [
      tropLourds.length && t("shareIn.tooBig", { names: tropLourds.join(", ") }),
      illisibles.length && t("shareIn.unreadable", { names: illisibles.join(", ") }),
    ].filter(Boolean);
    if (soucis.length) useAppStore.getState().setFileError(soucis.join(" "));
  };

  return createPortal(
    <div className="sion-partage" role="dialog" aria-modal="true" aria-labelledby="titre-partage">
      <header>
        <h2 id="titre-partage">{t("shareIn.title")}</h2>
        <button type="button" onClick={oublier} aria-label={t("chat.close")}><CloseIcon /></button>
      </header>
      <p className="sion-partage-contenu">
        {fichiers.length === 1 ? fichiers[0].nom : fichiers.length > 1 ? t("shareIn.files", { count: fichiers.length }) : texte}
      </p>
      {ignores > 0 && <p className="sion-partage-alerte" role="status">{t("shareIn.skipped", { count: ignores })}</p>}
      <input type="search" value={recherche} onChange={(e) => setRecherche(e.target.value)}
        placeholder={t("shareIn.search")} aria-label={t("shareIn.search")} disabled={!!depot} />
      <div className="sion-partage-liste" aria-busy={!!depot}>
        {proposes.map(({ salon, espaces }) => (
          <button type="button" key={salon.id} disabled={!!depot} onClick={() => void choisir(salon)}>
            <span className="sion-partage-icone" aria-hidden="true"><ChannelIcon channel={salon} /></span>
            <span>
              <strong>{salon.name}</strong>
              {(salon.isDM || espaces.length > 0) && <small>{salon.isDM ? t("shareIn.direct") : espaces.join(", ")}</small>}
            </span>
            {depot === salon.id && <small role="status">{t("shareIn.preparing")}</small>}
          </button>
        ))}
        {!proposes.length && <p>{t(recherche.trim() ? "shareIn.noMatch" : "shareIn.noRooms")}</p>}
      </div>
    </div>,
    document.body,
  );
}
