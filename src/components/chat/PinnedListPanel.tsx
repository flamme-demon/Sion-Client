import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useAppStore } from "../../stores/useAppStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import * as matrixService from "../../services/matrixService";
import { plainPreview } from "../../utils/plainPreview";
import { allerAuMessage } from "../../services/allerAuMessage";
import type { PinnedSummary } from "../../services/matrixService";
import { useCompteurPanneau } from "../layout/panneauxCompteurs";
import "./TextPanel.css";

/**
 * Liste complète des messages épinglés d'un salon.
 *
 * La barre des épinglés fait défiler les pins un par un, et seulement ceux dont
 * le message est déjà chargé : un épinglé de plusieurs mois en disparaissait.
 * Ce panneau les montre tous, en allant chercher sur le serveur ceux que le fil
 * local ne contient pas, et permet d'en rejoindre un directement.
 *
 * **Panneau ancrable, et non bulle flottante.** La première version s'ancrait
 * sous son bandeau en `position: absolute`. Or la vidéo d'un partage n'est pas
 * un élément de la page mais une fenêtre NATIVE posée par-dessus — sous-surface
 * Wayland, fenêtre enfant Win32 — qu'aucun `z-index` ne peut franchir : la
 * liste passait dessous dès qu'un partage était affiché (18/09). En panneau,
 * elle se déplace hors de la zone vidéo, comme la soundboard.
 */
export function PinnedListPanel() {
  const { t } = useTranslation();
  const activeChannel = useAppStore((s) => s.activeChannel);
  // Re-lire quand les épingles changent pendant que le panneau est ouvert.
  const pinnedVersion = useMatrixStore((s) => s.pinnedVersion);
  const [pins, setPins] = useState<PinnedSummary[] | null>(null);
  useCompteurPanneau("pinned", pins?.length ?? null);

  useEffect(() => {
    if (!activeChannel) return;
    let annule = false;
    setPins(null);
    void matrixService.getPinnedSummaries(activeChannel)
      .then((liste) => { if (!annule) setPins(liste); })
      .catch(() => { if (!annule) setPins([]); });
    return () => { annule = true; };
  }, [activeChannel, pinnedVersion]);

  const dateCourte = (ts: number) => ts
    ? new Date(ts).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" })
    : "";

  return (
    <div className="sion-epingles">
      <div className="sion-epingles-liste" onWheel={(e) => {
        if (getComputedStyle(e.currentTarget).overflowY === "hidden") e.currentTarget.scrollLeft += e.deltaY;
      }}>
        {pins === null && (
          <div style={{ padding: '10px 8px', fontSize: 12, color: 'var(--color-outline)' }}>
            {t("chat.loading")}
          </div>
        )}

        {pins?.length === 0 && (
          <div style={{ padding: '10px 8px', fontSize: 12, color: 'var(--color-outline)' }}>
            {t("chat.pinnedNone", { defaultValue: "Aucun message épinglé" })}
          </div>
        )}

        {pins?.map((pin) => (
          <button
            key={pin.eventId}
            type="button"
            onClick={() => allerAuMessage(pin.eventId)}
            className="sion-epingle"
            title={plainPreview(pin.text) || t("chat.attachedFile", { defaultValue: "Fichier joint" })}
          >
            {/* Vignette du média : une image et une vidéo se reconnaissent d'un
                coup d'œil, là où le libellé « Fichier joint » ne disait rien de
                leur nature. */}
            {pin.mediaUrl && pin.media === "image" && (
              <img
                src={pin.mediaUrl}
                alt=""
                loading="lazy"
                className="sion-epingle-media"
              />
            )}
            {pin.mediaUrl && pin.media === "video" && (
              <AfficheVideo pin={pin} />
            )}

            <div style={{ minWidth: 0, flex: '1 1 auto' }}>
              <div className="sion-epingle-auteur">
                <span title={pin.sender} style={{ fontSize: 11, fontWeight: 600, color: 'var(--color-primary)' }}>
                  {pin.sender}
                </span>
                <span style={{ fontSize: 10, color: 'var(--color-outline)' }}>
                  {dateCourte(pin.ts)}
                </span>
              </div>
              <div className="sion-epingle-texte">
                {plainPreview(pin.text) || t("chat.attachedFile", { defaultValue: "Fichier joint" })}
              </div>
            </div>
          </button>
        ))}
      </div>
    </div>
  );
}

/**
 * Affiche d'une vidéo épinglée : la vignette du serveur quand il en a une
 * (`mediaUrl` la désigne alors), sinon un simple cadre marqué ▶.
 */
function AfficheVideo({ pin }: { pin: PinnedSummary }) {
  const image = pin.mediaUrl && pin.mediaUrl !== pin.sourceUrl ? pin.mediaUrl : null;
  return (
    <div className="sion-epingle-media" style={{ position: 'relative', overflow: 'hidden' }}>
      {image && (
        <img src={image} alt="" loading="lazy" style={{ width: '100%', height: '100%', objectFit: 'cover', display: 'block' }} />
      )}
      {/* Le triangle distingue une vidéo d'une image au premier regard. */}
      <span aria-hidden style={{
        position: 'absolute', inset: 0, display: 'flex', alignItems: 'center', justifyContent: 'center',
        color: 'var(--color-on-surface)', fontSize: 16, textShadow: '0 1px 3px var(--color-surface)',
      }}>
        ▶
      </span>
    </div>
  );
}
