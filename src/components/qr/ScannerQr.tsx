import { useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import jsQR from "jsqr";
import { CloseIcon } from "../icons";
import { ordreCameras } from "../../utils/cameras";

export interface QrLu {
  texte: string;
  octets: number[];
}

/**
 * Side of the analysed picture: jsQR decodes in pure JS, a larger picture would
 * slow it down for nothing (the QR code takes the centre of the view).
 */
const COTE_ANALYSE = 640;
const INTERVALLE_MS = 120;
/** Without a picture after this delay, the camera is mute: try the next one. */
const DELAI_IMAGE_MS = 4000;

/**
 * QR code scanner: rear camera + jsQR decoding, in pure JavaScript, without any
 * Google service (neither ML Kit nor `BarcodeDetector`, which the Android
 * WebView lacks anyway). `onLu` returns `null` when the QR code is accepted
 * (the scanner closes), otherwise the message to show while scanning goes on.
 */
export function ScannerQr({ titre, aide, onLu, onFermer }: {
  titre: string;
  aide?: ReactNode;
  onLu: (lu: QrLu) => string | null | Promise<string | null>;
  onFermer: () => void;
}) {
  const { t } = useTranslation();
  const videoRef = useRef<HTMLVideoElement>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [occupe, setOccupe] = useState(false);
  const [plusieurs, setPlusieurs] = useState(false);
  const changerRef = useRef<() => void>(() => {});
  const onLuRef = useRef(onLu);
  const onFermerRef = useRef(onFermer);
  useEffect(() => {
    onLuRef.current = onLu;
    onFermerRef.current = onFermer;
  });

  useEffect(() => {
    let flux: MediaStream | null = null;
    let minuteur: ReturnType<typeof setTimeout> | undefined;
    let garde: ReturnType<typeof setTimeout> | undefined;
    let fini = false;
    // Cameras in the order of the attempts, the current one, automatic attempts
    // made.
    let ordre: string[] = [];
    let rang = 0;
    let essais = 0;
    // The same refused QR code is not reported again at each picture.
    let dernierRefus = "";
    const toile = document.createElement("canvas");
    const contexte = toile.getContext("2d", { willReadFrequently: true });

    const erreurCamera = (e: unknown) => {
      if (fini) return;
      const nom = (e as { name?: string })?.name;
      setMessage(nom === "NotAllowedError" ? t("qr.cameraDenied") : t("qr.cameraError"));
    };

    const imageRecue = () => {
      const v = videoRef.current;
      return !!v && v.readyState >= 2 && v.videoWidth > 0 && v.currentTime > 0;
    };

    // Mute camera: the next one, each at most once.
    const essayerSuivante = () => {
      if (fini) return;
      if (ordre.length > 1 && essais < ordre.length) {
        essais += 1;
        void suivante();
      } else {
        setMessage(t("qr.noCameraImage"));
      }
    };

    const brancher = async (deviceId?: string) => {
      clearTimeout(garde);
      flux?.getTracks().forEach((p) => p.stop());
      flux = null;
      // Without a given camera (first opening, for the permission and the
      // labels): the default one. On some phones, "rear camera" opened a mute
      // one, and `getUserMedia` NEVER answered.
      const demande = navigator.mediaDevices.getUserMedia({
        video: deviceId ? { deviceId: { exact: deviceId }, width: { ideal: 1280 }, height: { ideal: 720 } } : true,
        audio: false,
      });
      // A given camera has a time limit (the first one waits for the answer to
      // the permission request).
      const f = deviceId
        ? await Promise.race([demande, new Promise<null>((r) => setTimeout(() => r(null), DELAI_IMAGE_MS))])
        : await demande;
      if (!f) {
        void demande.then((tard) => tard.getTracks().forEach((p) => p.stop())).catch(() => {});
        essayerSuivante();
        return;
      }
      if (fini) { f.getTracks().forEach((p) => p.stop()); return; }
      flux = f;
      const video = videoRef.current;
      if (video) {
        video.srcObject = f;
        void video.play().catch(() => {});
      }
      garde = setTimeout(() => { if (!imageRecue()) essayerSuivante(); }, DELAI_IMAGE_MS);
    };

    const suivante = async () => {
      if (ordre.length < 2) return;
      rang = (rang + 1) % ordre.length;
      setMessage(null);
      await brancher(ordre[rang]).catch(erreurCamera);
    };
    changerRef.current = () => { essais = 0; void suivante(); };

    const analyser = async () => {
      if (fini) return;
      const video = videoRef.current;
      if (video && contexte && video.readyState >= 2 && video.videoWidth > 0) {
        const echelle = Math.min(1, COTE_ANALYSE / Math.max(video.videoWidth, video.videoHeight));
        const l = Math.round(video.videoWidth * echelle);
        const h = Math.round(video.videoHeight * echelle);
        toile.width = l;
        toile.height = h;
        contexte.drawImage(video, 0, 0, l, h);
        const code = jsQR(contexte.getImageData(0, 0, l, h).data, l, h, { inversionAttempts: "dontInvert" });
        // Compared by its bytes: a binary QR code (verification, sign-in of a
        // computer) may have no readable text.
        const empreinte = code?.binaryData.join() ?? "";
        if (code && empreinte && empreinte !== dernierRefus) {
          setOccupe(true);
          const refus = await Promise.resolve(onLuRef.current({ texte: code.data, octets: code.binaryData }))
            .catch((e: unknown) => String(e));
          if (fini) return;
          setOccupe(false);
          if (refus === null) {
            fini = true;
            onFermerRef.current();
            return;
          }
          dernierRefus = empreinte;
          setMessage(refus);
        }
      }
      minuteur = setTimeout(() => void analyser(), INTERVALLE_MS);
    };

    // Read through a function: `flux` changes in `brancher`, out of reach of
    // the type narrowing of TypeScript.
    const fluxOuvert = (): MediaStream | null => flux;

    const cameras = async () =>
      (await navigator.mediaDevices.enumerateDevices()).filter((d) => d.kind === "videoinput");

    (async () => {
      if (!navigator.mediaDevices?.getUserMedia) throw new Error("getUserMedia indisponible");
      // The labels of the cameras are only given once the camera is allowed:
      // without them, a first "rear camera" opening.
      let liste = await cameras();
      let actuelle: string | undefined;
      if (!liste.some((c) => c.label)) {
        await brancher();
        if (fini) return;
        actuelle = fluxOuvert()?.getVideoTracks()[0]?.getSettings().deviceId;
        liste = await cameras();
      }
      ordre = ordreCameras(liste);
      setPlusieurs(ordre.length > 1);
      // The main one first; opened again if it is not the one already open.
      rang = 0;
      if (ordre.length > 0 && ordre[0] !== actuelle) await brancher(ordre[0]);
      else if (ordre.length === 0 && !fluxOuvert()) await brancher();
      void analyser();
    })().catch(erreurCamera);

    return () => {
      fini = true;
      clearTimeout(minuteur);
      clearTimeout(garde);
      flux?.getTracks().forEach((p) => p.stop());
    };
  }, [t]);

  return createPortal(
    <div
      data-overlay
      style={{
        position: "fixed", inset: 0, zIndex: 10000, background: "#000", // theme-exempt: camera view
        display: "flex", flexDirection: "column",
      }}
    >
      <video
        ref={videoRef}
        muted
        playsInline
        style={{ position: "absolute", inset: 0, width: "100%", height: "100%", objectFit: "cover" }}
      />
      {/* Aiming frame */}
      <div style={{
        position: "absolute", left: "50%", top: "50%", width: "min(70vw, 70vh, 320px)", aspectRatio: "1",
        transform: "translate(-50%, -50%)", borderRadius: 24,
        boxShadow: "0 0 0 100vmax rgba(0,0,0,0.45)", border: "3px solid rgba(255,255,255,0.9)",
      }} />
      <div style={{
        position: "relative", display: "flex", alignItems: "center", gap: 12,
        padding: "calc(env(safe-area-inset-top, 0px) + 16px) 16px 16px", color: "#fff", // theme-exempt: over the picture
      }}>
        <span style={{ flex: 1, fontSize: 16, fontWeight: 600 }}>{titre}</span>
        <button
          onClick={onFermer}
          aria-label={t("common.cancel")}
          style={{
            width: 40, height: 40, borderRadius: 20, border: "none", cursor: "pointer",
            background: "rgba(255,255,255,0.15)", color: "#fff", // theme-exempt: over the picture
            display: "flex", alignItems: "center", justifyContent: "center",
          }}
        >
          <CloseIcon />
        </button>
      </div>
      <div style={{ flex: 1 }} />
      <div style={{
        position: "relative", padding: "16px 20px calc(env(safe-area-inset-bottom, 0px) + 24px)",
        color: "#fff", textAlign: "center", fontSize: 14, lineHeight: 1.45, // theme-exempt: over the picture
      }}>
        {message
          ? <div style={{ background: "rgba(179,38,30,0.85)", borderRadius: 12, padding: "10px 14px" }}>{message}</div>
          : occupe ? t("qr.reading") : aide}
        {plusieurs && (
          <button
            onClick={() => changerRef.current()}
            style={{
              marginTop: 12, padding: "10px 18px", borderRadius: 20, border: "none", cursor: "pointer",
              background: "rgba(255,255,255,0.15)", color: "#fff", fontSize: 14, fontFamily: "inherit", // theme-exempt: over the picture
            }}
          >
            {t("qr.switchCamera")}
          </button>
        )}
      </div>
    </div>,
    document.body,
  );
}
