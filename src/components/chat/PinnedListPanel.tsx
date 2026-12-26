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
 * Complete list of the pinned messages of a room.
 *
 * The bar of the pinned messages goes through the pins one by one, and only
 * those whose message is already loaded: one that is several months old
 * disappears from it. This panel shows them all, fetches from the server those
 * the local thread does not hold, and lets one jump to any of them.
 */
export function PinnedListPanel() {
  const { t } = useTranslation();
  const activeChannel = useAppStore((s) => s.activeChannel);
  // Read again when the pins change while the panel is open.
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
            {t("common.loading")}
          </div>
        )}

        {pins?.length === 0 && (
          <div style={{ padding: '10px 8px', fontSize: 12, color: 'var(--color-outline)' }}>
            {t("chat.pinnedNone")}
          </div>
        )}

        {pins?.map((pin) => (
          <button
            key={pin.eventId}
            type="button"
            onClick={() => allerAuMessage(pin.eventId)}
            className="sion-epingle"
            title={plainPreview(pin.text) || t("chat.attachedFile")}
          >
            {/* Thumbnail of the media: a picture and a video are recognised at
                a glance, where the label "Attached file" said nothing of their
                nature. */}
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
                {plainPreview(pin.text) || t("chat.attachedFile")}
              </div>
            </div>
          </button>
        ))}
      </div>
    </div>
  );
}

/**
 * Poster of a pinned video: the thumbnail of the server when there is one
 * (`mediaUrl` then points to it), otherwise a plain frame marked ▶.
 */
function AfficheVideo({ pin }: { pin: PinnedSummary }) {
  const image = pin.mediaUrl && pin.mediaUrl !== pin.sourceUrl ? pin.mediaUrl : null;
  return (
    <div className="sion-epingle-media" style={{ position: 'relative', overflow: 'hidden' }}>
      {image && (
        <img src={image} alt="" loading="lazy" style={{ width: '100%', height: '100%', objectFit: 'cover', display: 'block' }} />
      )}
      {/* The triangle tells a video from a picture at first sight. */}
      <span aria-hidden style={{
        position: 'absolute', inset: 0, display: 'flex', alignItems: 'center', justifyContent: 'center',
        color: 'var(--color-on-surface)', fontSize: 16, textShadow: '0 1px 3px var(--color-surface)',
      }}>
        ▶
      </span>
    </div>
  );
}
