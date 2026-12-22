import { useEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { useAuthStore } from "../../stores/useAuthStore";
import * as matrixService from "../../services/matrixService";
import { moteurRust } from "../../services/moteur";
import { ImageCropper } from "../chat/ImageCropper";
import { PencilIcon, PlusIcon } from "../icons";
import { IdentifiantCopiable } from "./IdentifiantCopiable";
import "./AccountPopover.css";

/** Ma fiche, modifiable sur place : bannière, photo, nom, identifiant. Les
 *  images partent dès le recadrage ; le nom, quand le parent l'enregistre. */
export function CarteMonProfil({ nom, onNom, apresNom }: { nom: string; onNom: (nom: string) => void; apresNom?: ReactNode }) {
  const { t } = useTranslation();
  const moi = useAuthStore((s) => s.credentials?.userId ?? "");
  const photo = useAuthStore((s) => s.credentials?.avatarUrl);
  const [banniere, setBanniere] = useState<string | null>(null);
  const [recadrage, setRecadrage] = useState<{ format: "portrait" | "banniere"; fichier: File } | null>(null);
  const [occupe, setOccupe] = useState<"portrait" | "banniere" | null>(null);
  const [erreur, setErreur] = useState("");
  const champPhoto = useRef<HTMLInputElement>(null);
  const champBanniere = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!moi || !moteurRust()) return;
    let actif = true;
    void import("../../services/matrixCore").then((core) => core.banniere(moi)).then((u) => { if (actif) setBanniere(u); }).catch(() => {});
    return () => { actif = false; };
  }, [moi]);

  const envoyer = async (format: "portrait" | "banniere", fichier: File | null) => {
    setRecadrage(null);
    setOccupe(format);
    setErreur("");
    try {
      if (format === "banniere") {
        const core = await import("../../services/matrixCore");
        setBanniere(await core.changerBanniere(fichier));
      } else if (fichier) {
        useAuthStore.getState().updateCredentials({ avatarUrl: await matrixService.setAvatar(fichier) });
      }
    } catch (e) {
      console.warn("[Sion] image de profil non changée :", e);
      setErreur(t(format === "banniere" ? "account.bannerError" : "settings.errorProfile"));
    } finally {
      setOccupe(null);
    }
  };
  const choisir = (format: "portrait" | "banniere") => (e: React.ChangeEvent<HTMLInputElement>) => {
    const fichier = e.target.files?.[0];
    e.target.value = "";
    if (fichier) setRecadrage({ format, fichier });
  };

  return (
    <section className="sion-compte-carte" aria-label={t("account.profileSection")}>
      {recadrage && (
        <ImageCropper file={recadrage.fichier} format={recadrage.format} onCancel={() => setRecadrage(null)} onCropped={(f) => void envoyer(recadrage.format, f)} />
      )}
      <input ref={champPhoto} type="file" accept="image/*" hidden onChange={choisir("portrait")} />
      <input ref={champBanniere} type="file" accept="image/*" hidden onChange={choisir("banniere")} />
      <div className="sion-compte-banniere" data-occupe={occupe === "banniere" || undefined}>
        {banniere ? (
          <>
            <img src={banniere} alt="" onError={() => setBanniere(null)} />
            <div>
              <button type="button" aria-label={t("account.bannerChange")} disabled={!!occupe} onClick={() => champBanniere.current?.click()}>{t("account.changeBanner")}</button>
              <button type="button" aria-label={t("account.bannerRemove")} disabled={!!occupe} onClick={() => void envoyer("banniere", null)}>{t("account.removeBannerShort")}</button>
            </div>
          </>
        ) : moteurRust() && (
          <button type="button" className="sion-compte-banniere-vide" disabled={!!occupe} onClick={() => champBanniere.current?.click()}>
            <PlusIcon />{t("account.addBanner")}
          </button>
        )}
      </div>
      <div className="sion-compte-identite">
        <button type="button" className="sion-compte-photo" data-occupe={occupe === "portrait" || undefined} aria-label={t("settings.changeAvatar")} disabled={!!occupe} onClick={() => champPhoto.current?.click()}>
          {photo ? <img src={photo} alt="" /> : (Array.from(nom.replace(/^@/, ""))[0] ?? "?").toUpperCase()}
          <span><PencilIcon style={{ width: 11, height: 11 }} /></span>
        </button>
        <div className="sion-compte-nom">
          <input aria-label={t("settings.displayName")} value={nom} onChange={(e) => onNom(e.target.value)} enterKeyHint="done" />
          {apresNom || <PencilIcon style={{ width: 14, height: 14 }} />}
        </div>
        <IdentifiantCopiable id={moi} />
        {erreur && <p role="alert" className="sion-compte-erreur">{erreur}</p>}
      </div>
    </section>
  );
}
