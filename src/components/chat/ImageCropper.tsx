import { useEffect, useRef, useState, useCallback } from "react";
import { useTranslation } from "react-i18next";
import { SUR_ANDROID } from "../../utils/plateforme";

/** Zone affichée et rendu final, en pixels. 256 suffit pour un médaillon et
 *  reste léger ; la bannière sort en 3:1, comme sur l'ordinateur. */
const FORMATS = {
  portrait: { vue: [260, 260], sortie: [256, 256], nom: "portrait.jpg" },
  banniere: { vue: [282, 94], sortie: [1500, 500], nom: "banniere.jpg" },
} as const;
const MAX_ZOOM = 5;

interface Props {
  file: File;
  /** Recadrage circulaire (avatars) plutôt que carré. */
  round?: boolean;
  format?: keyof typeof FORMATS;
  onCancel: () => void;
  onCropped: (file: File) => void;
}

/**
 * Recadrage d'image avec déplacement et zoom.
 *
 * Sert aux portraits de voix comme aux avatars de compte : une photo contient
 * souvent plusieurs visages, et l'uploader telle quelle donne un médaillon
 * illisible. On produit toujours un carré de taille fixe, ce qui évite d'envoyer
 * une image de plusieurs Mo pour un affichage de 44 px.
 */
export function ImageCropper({ file, round = true, format = "portrait", onCancel, onCropped }: Props) {
  const { vue: [VUE_L, VUE_H], sortie: [SORTIE_L, SORTIE_H], nom } = FORMATS[format];
  const { t } = useTranslation();
  const [img, setImg] = useState<HTMLImageElement | null>(null);
  const [zoom, setZoom] = useState(1);
  const [offset, setOffset] = useState({ x: 0, y: 0 });
  const [busy, setBusy] = useState(false);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  /** Doigts posés, et le cadrage au moment où leur nombre a changé. */
  const doigts = useRef(new Map<number, { x: number; y: number }>());
  const depart = useRef({ zoom: 1, offset: { x: 0, y: 0 }, x: 0, y: 0, ecart: 0 });
  const cadrage = useRef({ zoom: 1, offset: { x: 0, y: 0 } });

  useEffect(() => {
    const url = URL.createObjectURL(file);
    const image = new Image();
    // Révoquer dans le nettoyage annulait un chargement encore en vol, et le
    // navigateur consignait un `net::ERR_FILE_NOT_FOUND` sur l'URL blob. On
    // libère donc une fois l'image décodée — après quoi l'URL ne sert plus —
    // et le nettoyage ne s'en charge que si ce moment n'est jamais venu.
    let released = false;
    const release = () => {
      if (released) return;
      released = true;
      URL.revokeObjectURL(url);
    };
    image.onload = () => { setImg(image); release(); };
    image.onerror = release;
    image.src = url;
    return release;
  }, [file]);

  /** Échelle minimale pour que l'image couvre toute la zone : en-dessous, on
   *  laisserait des bords vides dans le médaillon. */
  const baseScale = img ? Math.max(VUE_L / img.width, VUE_H / img.height) : 1;

  /** Borne le déplacement pour que l'image couvre toujours la zone. */
  const clampOffset = useCallback(
    (o: { x: number; y: number }, s: number) => {
      if (!img) return o;
      const maxX = Math.max(0, (img.width * s - VUE_L) / 2);
      const maxY = Math.max(0, (img.height * s - VUE_H) / 2);
      return {
        x: Math.max(-maxX, Math.min(maxX, o.x)),
        y: Math.max(-maxY, Math.min(maxY, o.y)),
      };
    },
    [img, VUE_L, VUE_H],
  );

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !img) return;
    const c = canvas.getContext("2d");
    if (!c) return;
    const s = baseScale * zoom;
    const w = img.width * s;
    const h = img.height * s;
    c.clearRect(0, 0, VUE_L, VUE_H);
    c.drawImage(img, (VUE_L - w) / 2 + offset.x, (VUE_H - h) / 2 + offset.y, w, h);
  }, [img, zoom, offset, baseScale, VUE_L, VUE_H]);

  /** Pose un zoom et un déplacement bornés. La référence suit tout de suite :
   *  plusieurs gestes peuvent arriver entre deux rendus. */
  const cadrer = (z: number, o: { x: number; y: number }) => {
    const nouveau = Math.max(1, Math.min(MAX_ZOOM, z));
    const place = clampOffset(o, baseScale * nouveau);
    cadrage.current = { zoom: nouveau, offset: place };
    setZoom(nouveau);
    setOffset(place);
  };

  /** Milieu des doigts, depuis le centre de la zone, et leur écart. */
  const mesurer = (zone: Element) => {
    const [a, b = a] = [...doigts.current.values()];
    const r = zone.getBoundingClientRect();
    return {
      x: (a.x + b.x) / 2 - (r.left + r.width / 2),
      y: (a.y + b.y) / 2 - (r.top + r.height / 2),
      ecart: Math.hypot(a.x - b.x, a.y - b.y),
    };
  };
  const repartir = (zone: Element) => {
    if (doigts.current.size) depart.current = { ...cadrage.current, ...mesurer(zone) };
  };

  const onPointerDown = (e: React.PointerEvent) => {
    if (doigts.current.size >= 2) return;
    doigts.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
    e.currentTarget.setPointerCapture(e.pointerId);
    repartir(e.currentTarget);
  };
  const onPointerMove = (e: React.PointerEvent) => {
    if (!doigts.current.has(e.pointerId)) return;
    doigts.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
    const d = depart.current;
    const m = mesurer(e.currentTarget);
    const voulu = d.ecart > 0 ? d.zoom * (m.ecart / d.ecart) : d.zoom;
    const z = Math.max(1, Math.min(MAX_ZOOM, voulu));
    // Le point de l'image pris entre les doigts reste sous eux.
    const k = z / d.zoom;
    cadrer(z, { x: m.x - (d.x - d.offset.x) * k, y: m.y - (d.y - d.offset.y) * k });
  };
  const onPointerUp = (e: React.PointerEvent) => {
    if (doigts.current.delete(e.pointerId)) repartir(e.currentTarget);
  };

  const onWheel = (e: React.WheelEvent) => {
    cadrer(cadrage.current.zoom * (e.deltaY < 0 ? 1.1 : 1 / 1.1), cadrage.current.offset);
  };

  const confirm = () => {
    if (!img || busy) return;
    setBusy(true);
    // Rendu final : même cadrage, mais à la résolution de sortie.
    const out = document.createElement("canvas");
    out.width = SORTIE_L;
    out.height = SORTIE_H;
    const c = out.getContext("2d");
    if (!c) { setBusy(false); return; }
    const k = SORTIE_L / VUE_L;
    const s = baseScale * zoom * k;
    const w = img.width * s;
    const h = img.height * s;
    c.drawImage(img, (SORTIE_L - w) / 2 + offset.x * k, (SORTIE_H - h) / 2 + offset.y * k, w, h);
    out.toBlob(
      (blob) => {
        setBusy(false);
        if (blob) onCropped(new File([blob], nom, { type: "image/jpeg" }));
      },
      "image/jpeg",
      0.9,
    );
  };

  return (
    <div
      onClick={onCancel}
      // Cette boîte est en `fixed` : dans l'arbre React elle est souvent voisine
      // du panneau qui l'a ouverte, jamais dedans. Les fermetures « au clic en
      // dehors » doivent pouvoir la reconnaître, sans quoi chaque clic dedans
      // referme ce qui l'a ouverte.
      data-overlay="true"
      style={{
        position: "fixed", inset: 0, background: "rgba(0,0,0,0.5)",
        // Au-dessus de tout le reste : le recadreur s'ouvre DEPUIS une boîte
        // modale — édition d'une voix, panneau de compte — et se serait
        // retrouvé derrière elle. Le plan le plus haut employé ailleurs est
        // 10002, celui du sélecteur d'emoji.
        zIndex: 11000,
        display: "flex", alignItems: "center", justifyContent: "center",
      }}
    >
      <div
        onClick={(e) => e.stopPropagation()}
        style={{
          background: "var(--color-surface-container)", borderRadius: 16, padding: 20,
          display: "flex", flexDirection: "column", gap: 14, alignItems: "center",
        }}
      >
        <div style={{ fontSize: 14, fontWeight: 600, color: "var(--color-on-surface)", alignSelf: "flex-start" }}>
          {t("cropper.title")}
        </div>

        <div
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={onPointerUp}
          onWheel={onWheel}
          style={{
            position: "relative", width: VUE_L, height: VUE_H, overflow: "hidden",
            borderRadius: round && format === "portrait" ? "50%" : 12, cursor: "grab", touchAction: "none",
            background: "var(--color-surface-container-high)",
            border: "2px solid var(--color-primary)",
          }}
        >
          <canvas ref={canvasRef} width={VUE_L} height={VUE_H} style={{ display: "block", pointerEvents: "none" }} />
        </div>

        <input
          type="range"
          min={1}
          max={MAX_ZOOM}
          step={0.01}
          value={zoom}
          onChange={(e) => cadrer(Number(e.target.value), cadrage.current.offset)}
          style={{ width: VUE_L }}
        />
        <div style={{ fontSize: 11, color: "var(--color-on-surface-variant)" }}>{t(SUR_ANDROID ? "cropper.hintTouch" : "cropper.hint")}</div>

        <div style={{ display: "flex", gap: 8, alignSelf: "flex-end" }}>
          <button
            type="button"
            onClick={onCancel}
            style={{
              padding: "8px 16px", borderRadius: 10, border: "none", cursor: "pointer", fontSize: 13,
              fontFamily: "inherit", background: "var(--color-surface-container-highest)", color: "var(--color-on-surface)",
            }}
          >{t("auth.cancel")}</button>
          <button
            type="button"
            onClick={confirm}
            disabled={!img || busy}
            style={{
              padding: "8px 16px", borderRadius: 10, border: "none", cursor: img && !busy ? "pointer" : "default",
              fontSize: 13, fontWeight: 600, fontFamily: "inherit",
              background: "var(--color-primary)", color: "var(--color-on-primary)", opacity: img && !busy ? 1 : 0.5,
            }}
          >{t("cropper.confirm")}</button>
        </div>
      </div>
    </div>
  );
}
