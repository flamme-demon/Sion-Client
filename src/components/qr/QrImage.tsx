import { useEffect, useState } from "react";
import * as core from "../../services/matrixCore";

/**
 * QR code drawn by Sion (`qr_svg` command): text (sign-in of a phone) or base64
 * bytes (Matrix verification QR code). Always black on white, whatever the
 * theme: that is what cameras read best.
 */
export function QrImage({ texte, octetsBase64, taille = 220, alt }: {
  texte?: string;
  octetsBase64?: string;
  taille?: number;
  alt: string;
}) {
  const cle = texte ?? octetsBase64 ?? "";
  // Picture tied to its source: a new content never shows the old QR code.
  const [image, setImage] = useState<{ cle: string; url: string | null; erreur?: string } | null>(null);
  const url = image?.cle === cle ? image.url : null;
  const erreur = image?.cle === cle ? image.erreur : undefined;

  useEffect(() => {
    let actif = true;
    const source = texte !== undefined ? { texte } : octetsBase64 !== undefined ? { octetsBase64 } : null;
    if (!source) return;
    core.qrSvg(source)
      .then((svg) => {
        if (actif) setImage({ cle: texte ?? octetsBase64 ?? "", url: `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}` });
      })
      .catch((e: unknown) => {
        if (actif) setImage({ cle: texte ?? octetsBase64 ?? "", url: null, erreur: String(e) });
      });
    return () => { actif = false; };
  }, [texte, octetsBase64]);

  return (
    // Fixed width limited by `max-width`: a `min(…, 100%)` collapsed to 0 in a
    // container that takes the size of its content.
    <div style={{
      width: taille, maxWidth: "100%", aspectRatio: "1", borderRadius: 12, background: "#fff", // theme-exempt: QR code, black on white
      display: "flex", alignItems: "center", justifyContent: "center", flexShrink: 0,
      color: "#b3261e", fontSize: 12, textAlign: "center", padding: erreur ? 12 : 0, boxSizing: "border-box", // theme-exempt: on a white background
    }}>
      {url && <img src={url} alt={alt} style={{ display: "block", width: "100%", height: "100%", borderRadius: 12 }} />}
      {erreur}
    </div>
  );
}
