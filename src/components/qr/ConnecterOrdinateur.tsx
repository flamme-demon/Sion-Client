import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import * as core from "../../services/matrixCore";
import { useAuthStore } from "../../stores/useAuthStore";
import { openExternalUrl } from "../../utils/openExternal";
import { Icone, Refus, type NomIcone } from "../entree/pieces";
import { ScannerQr } from "./ScannerQr";

type Ecran = "scan" | core.SuiviAutorisation | { type: "fini" } | { type: "echec"; texte: string };

/**
 * Starts of a Matrix sign-in QR code (MSC4388, then MSC4108): any other is
 * refused at once, without closing the camera. The core checks the rest.
 */
const PREFIXES = ["IO_ELEMENT_MSC4388", "MATRIX"].map((p) => [...p].map((c) => c.charCodeAt(0)));

const ERREURS: Record<string, string> = {
  M_SION_QR_ILLISIBLE: "unreadable",
  M_SION_QR_NON_VERIFIE: "unverified",
  M_SION_QR_SERVEUR: "server",
  M_SION_QR_EXPIRE: "expired",
  M_SION_QR_REFUSE: "refused",
};

function Bouton({ nom, faire, second = false }: { nom: string; faire: () => void; second?: boolean }) {
  return <button type="button" className="sion-entree-bouton" data-second={second || undefined} onClick={faire}>{nom}</button>;
}

/**
 * "Connect a computer": the phone scans the QR code shown by Sion on the
 * computer, displays a code to type there, then opens the page of the server
 * where to accept. The computer also receives the keys: it is verified at once.
 * The exchange is in `sion-matrix/src/connexion_qr.rs`.
 */
export function ConnecterOrdinateur({ onFermer }: { onFermer: () => void }) {
  const { t } = useTranslation();
  const utilisateur = useAuthStore((s) => s.credentials?.userId);
  const serveur = utilisateur?.split(":").slice(1).join(":") ?? "";
  const [ecran, setEcran] = useState<Ecran>("scan");
  // Only the current attempt speaks to the screen: an older one that ends stays
  // silent.
  const essai = useRef(0);
  const ferme = useRef(false);

  // Closing this screen, in any way, stops the exchange.
  useEffect(() => {
    ferme.current = false;
    return () => {
      ferme.current = true;
      if (essai.current > 0) void core.annulerAutorisation().catch(() => {});
    };
  }, []);

  const autoriser = async (octets: number[]) => {
    const numero = ++essai.current;
    const actif = () => !ferme.current && essai.current === numero;
    setEcran({ type: "rencontre" });
    const arreter = await core.surAutorisation((suivi) => {
      if (!actif() || suivi.type === "repos") return;
      setEcran(suivi);
      // The address carries the code of the computer: it is not logged.
      if (suivi.type === "page") openExternalUrl(suivi.url);
    });
    try {
      if (!actif()) return;
      await core.autoriserParQr(octets);
      if (actif()) setEcran({ type: "fini" });
    } catch (e) {
      if (!actif()) return;
      const code = String(e).match(/M_[A-Z_]+/)?.[0] ?? "";
      if (code === "M_SION_ANNULEE") { onFermer(); return; }
      console.warn("[Sion] ordinateur non connecté :", e);
      setEcran({ type: "echec", texte: t(`connectPc.error.${ERREURS[code] ?? "failed"}`, { server: serveur }) });
    } finally {
      arreter();
    }
  };

  const recommencer = () => {
    essai.current = 0;
    setEcran("scan");
  };

  if (ecran === "scan") {
    return (
      <ScannerQr
        titre={t("connectPc.title")}
        aide={<>{t("connectPc.scanText")}<br /><strong>{t("connectPc.scanWarning")}</strong></>}
        onLu={({ octets }) => {
          if (!PREFIXES.some((p) => p.every((c, i) => octets[i] === c))) return t("connectPc.error.unreadable");
          void autoriser(octets);
          return null;
        }}
        // The scanner also closes after a reading: the exchange goes on.
        onFermer={() => { if (essai.current === 0) onFermer(); }}
      />
    );
  }

  const annuler = <button type="button" className="sion-entree-lien" onClick={onFermer}>{t("common.cancel")}</button>;
  const tete = (icone: NomIcone, titre: string, texte?: string) => (
    <div className="sion-ordi-tete" role="status">
      <span className="sion-ordi-pastille"><Icone nom={icone} taille={30} /></span>
      <h1>{titre}</h1>
      {texte && <p className="sion-entree-doux">{texte}</p>}
    </div>
  );

  let contenu;
  switch (ecran.type) {
    case "code":
      contenu = (
        <>
          {tete("qr", t("connectPc.codeTitle"))}
          <output className="sion-ordi-code" aria-label={[...ecran.code].join(" ")}>{ecran.code}</output>
          <p className="sion-entree-doux">{t("connectPc.codeText", { server: serveur })}</p>
          {annuler}
        </>
      );
      break;
    case "page":
      contenu = (
        <>
          {tete("globe", t("connectPc.pageTitle"), t("connectPc.pageText", { server: serveur }))}
          <Bouton nom={t("connectPc.reopen")} faire={() => openExternalUrl(ecran.url)} />
          {annuler}
        </>
      );
      break;
    case "fini":
      contenu = <>{tete("coche", t("connectPc.doneTitle"), t("connectPc.doneText"))}<Bouton nom={t("connectPc.close")} faire={onFermer} /></>;
      break;
    case "echec":
      contenu = (
        <>
          <h1>{t("connectPc.error.title")}</h1>
          <Refus texte={ecran.texte} />
          <Bouton nom={t("connectPc.retry")} faire={recommencer} />
          <Bouton nom={t("common.close")} second faire={onFermer} />
        </>
      );
      break;
    default:
      contenu = <>{tete("sablier", t(ecran.type === "finalisation" ? "connectPc.keys" : "connectPc.meeting"))}{annuler}</>;
  }
  return createPortal(
    <div className="sion-entree sion-ordi" data-overlay="true" role="dialog" aria-modal="true" aria-label={t("connectPc.title")}>
      <main className="sion-entree-principal"><div className="sion-entree-colonne">{contenu}</div></main>
    </div>,
    document.body,
  );
}
