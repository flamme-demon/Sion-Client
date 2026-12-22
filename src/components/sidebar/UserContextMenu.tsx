import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { useLiveKitStore } from "../../stores/useLiveKitStore";
import { useAdminStore } from "../../stores/useAdminStore";
import { useAppStore, type UserContextMenuState } from "../../stores/useAppStore";
import { checkUserSuspended, suspendUser } from "../../services/adminService";
import * as matrixService from "../../services/matrixService";
import { moteurRust } from "../../services/moteur";
import { useAuthStore } from "../../stores/useAuthStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import { useEntreMembresStore, rafraichirIgnores } from "../../stores/useEntreMembresStore";
import { useSettingsStore } from "../../stores/useSettingsStore";
import { EVENEMENT_FERMER_MENU, ouvertALInstant } from "../../utils/menuContextuel";
import { fermerFeuilleMobile } from "../layout/panneaux";
import { Icone, type NomIcone } from "../entree/pieces";
import { SignalBarsIcon } from "../icons";
import { UserAvatar } from "./UserAvatar";
import { IdentifiantCopiable } from "./IdentifiantCopiable";
import "./UserContextMenu.css";

type Confirmation = "vocal" | "expulser" | "bannir" | "suspendre";

/** Titre, phrase et bouton de chaque action à confirmer. */
const CONFIRMATIONS: Record<Confirmation, { titre: string; texte: string; bouton: string }> = {
  vocal: { titre: "contextMenu.kickTitle", texte: "contextMenu.kickConfirm", bouton: "contextMenu.kickVoice" },
  expulser: { titre: "contextMenu.kickRoom", texte: "contextMenu.kickRoomConfirm", bouton: "contextMenu.kickRoomShort" },
  bannir: { titre: "contextMenu.ban", texte: "contextMenu.banConfirm", bouton: "contextMenu.banShort" },
  suspendre: { titre: "contextMenu.suspend", texte: "contextMenu.suspendConfirm", bouton: "contextMenu.suspendShort" },
};

/**
 * Carte de profil d'un membre, en feuille qui monte du bas : bannière, photo,
 * nom et identifiant, boutons rapides, volume, salons en commun, puis la
 * modération. Mêmes informations et mêmes droits que sur l'ordinateur
 * (`sion-gpui/src/ui/member_menu.rs`).
 */
export function UserContextMenu({ userId: identite, userName, avatarUrl, salon, onClose }: UserContextMenuState & { onClose: () => void }) {
  const { t } = useTranslation();
  // Identité LiveKit (@user:server:deviceId) → compte Matrix (@user:server).
  const personne = identite.match(/^(@[^:]+:[^:]+)/)?.[1] || identite;
  const salonActif = useAppStore((s) => s.activeChannel);
  const salonConnecte = useAppStore((s) => s.connectedVoiceChannel);
  const cible = salon || salonActif;
  const channels = useMatrixStore((s) => s.channels);
  const versionCache = useMatrixStore((s) => s.pinnedVersion);
  const moi = useAuthStore((s) => s.credentials?.userId) ?? matrixService.getMatrixClient()?.getUserId();
  const estMoi = personne === moi;

  // ── Vocal : pair de notre session, sinon déclaré dans le salon visé.
  const pair = useLiveKitStore((s) => s.participants.find((p) => p.identity === personne || p.identity.startsWith(personne + ":")));
  const salonVocal = pair && salonConnecte
    ? salonConnecte
    : channels.find((c) => c.id === cible && c.hasVoice && c.voiceUsers.some((u) => u.id === personne))?.id;

  // ── Droits, dans le salon où l'action s'applique.
  const niveaux = (id: string | undefined) => id
    ? [matrixService.getUserPowerLevel(id), matrixService.getMemberPowerLevel(id, personne)]
    : [0, 0];
  const [monNiveau, sonNiveau] = niveaux(cible);
  const role = sonNiveau >= 100 ? "admin" : sonNiveau >= 50 ? "moderator" : "user";
  // Expulsion et bannissement Matrix : niveau strictement supérieur.
  const peutModerer = !estMoi && monNiveau >= 50 && monNiveau > sonNiveau;
  const peutChangerRole = !estMoi && monNiveau >= 100 && monNiveau > sonNiveau;
  // Sortir du vocal n'est qu'un signal Sion (com.sion.voice_kick) : un admin
  // peut en sortir un autre, et le niveau infini d'un créateur de salon
  // (v12) compte pour 100.
  const [monNiveauVocal, sonNiveauVocal] = niveaux(salonVocal);
  const peutSortir = !estMoi && !!salonVocal && monNiveauVocal >= 50 && monNiveauVocal >= Math.min(sonNiveauVocal, 100);
  const adminServeur = useAdminStore((s) => s.isAdmin) && !estMoi;

  // Même visibilité que dans la liste des membres : administrateurs du salon.
  const version = useMemo(() => {
    void versionCache;
    if (!cible || monNiveau < 100) return undefined;
    return matrixService.getRoomClientVersions(cible).find((v) => v.userId === personne);
  }, [cible, personne, monNiveau, versionCache]);
  const membre = useMemo(() => {
    void versionCache;
    return cible ? matrixService.getRoomMembers(cible).find((m) => m.userId === personne) : undefined;
  }, [cible, personne, versionCache]);
  const enLigne = !!salonVocal || membre?.presence === "online" || membre?.presence === "unavailable";

  const [banniere, setBanniere] = useState<string | null>(null);
  const [enCommun, setEnCommun] = useState<string[]>([]);
  const ignore = useEntreMembresStore((s) => s.ignores.includes(personne));
  useEffect(() => {
    if (!moteurRust()) return;
    let actif = true;
    void import("../../services/matrixCore").then((core) => {
      void core.banniere(personne).then((b) => { if (actif) setBanniere(b); }).catch(() => {});
      if (!estMoi) void core.salonsEnCommun(personne).then((s) => { if (actif) setEnCommun(s); }).catch(() => {});
    });
    return () => { actif = false; };
  }, [personne, estMoi]);
  // Salons partagés, hors MP et soundboard, dans l'ordre de la barre latérale.
  const salonsEnCommun = channels.filter((c) => enCommun.includes(c.id) && !c.isDM && !c.isSoundboard);

  const [suspendu, setSuspendu] = useState<boolean | null>(null);
  useEffect(() => {
    if (!adminServeur) return;
    let actif = true;
    checkUserSuspended(personne).then((r) => { if (actif) setSuspendu(r.suspended); }).catch(() => {});
    return () => { actif = false; };
  }, [adminServeur, personne]);

  // Écoute de cette personne, réglée pour soi (tous ses appareils).
  const reglage = useSettingsStore((s) => s.volumesParticipants[personne]);
  const reglerVolume = useSettingsStore((s) => s.setVolumeParticipant);
  const volume = reglage?.volume ?? 1;
  const coupe = reglage?.coupe ?? false;

  const [ouvert, setOuvert] = useState<"salons" | "moderation" | null>(null);
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);
  const [raison, setRaison] = useState("");
  const [occupe, setOccupe] = useState(false);
  const [erreur, setErreur] = useState("");
  const feuille = useRef<HTMLElement>(null);

  // La personne a quitté le vocal entre-temps : plus rien à confirmer.
  const demande = confirmation === "vocal" && !salonVocal ? null : confirmation;

  useEffect(() => { feuille.current?.focus({ preventScroll: true }); }, []);
  // Échap ferme ; le Retour du téléphone revient d'abord à la carte.
  useEffect(() => {
    const touche = (e: KeyboardEvent) => { if (e.key === "Escape") onClose(); };
    const retour = (e: Event) => {
      if (!confirmation) return;
      e.preventDefault();
      setConfirmation(null);
    };
    window.addEventListener("keydown", touche);
    window.addEventListener(EVENEMENT_FERMER_MENU, retour);
    return () => {
      window.removeEventListener("keydown", touche);
      window.removeEventListener(EVENEMENT_FERMER_MENU, retour);
    };
  }, [onClose, confirmation]);

  /** Une action à la fois ; la carte se ferme quand elle a réussi. */
  const agir = async (action: () => Promise<unknown>) => {
    if (occupe) return;
    setOccupe(true);
    setErreur("");
    try {
      await action();
      onClose();
    } catch (e) {
      console.error("[Sion] action sur un membre :", e);
      setErreur(t("contextMenu.actionFailed"));
    } finally {
      setOccupe(false);
    }
  };
  const ouvrirSalon = (id: string, vocal: boolean) => {
    fermerFeuilleMobile();
    useAppStore.getState().setActiveChannel(id, vocal);
  };
  const ecrire = () => agir(async () => ouvrirSalon(await matrixService.createOrGetDMRoom(personne), false));
  // Le poke part toujours dans le message privé, jamais dans le salon affiché.
  const poke = () => agir(async () => matrixService.sendPoke(await matrixService.createOrGetDMRoom(personne)));
  const basculerIgnore = () => agir(async () => {
    const core = await import("../../services/matrixCore");
    await (ignore ? core.nePlusIgnorer(personne) : core.ignorer(personne));
    await rafraichirIgnores();
  });
  const sortirDuVocal = async () => {
    const compte = useAuthStore.getState().credentials;
    const contenu = {
      kicked_user: personne,
      kicked_by: moi ?? "",
      kicked_by_name: compte?.displayName || moi || "",
      reason: raison.trim(),
    };
    if (moteurRust()) {
      const core = await import("../../services/matrixCore");
      await core.envoyerEvenement(salonVocal!, "com.sion.voice_kick", contenu);
    } else {
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      await matrixService.getMatrixClient()?.sendEvent(salonVocal!, "com.sion.voice_kick" as any, contenu);
    }
  };
  const confirmer = () => agir(async () => {
    const motif = raison.trim() || undefined;
    if (demande === "vocal") await sortirDuVocal();
    else if (demande === "expulser") await matrixService.kickUser(cible, personne, motif);
    else if (demande === "bannir") await matrixService.banUser(cible, personne, motif);
    else await suspendUser(personne, true);
  });
  const demander = (c: Confirmation) => { setRaison(""); setErreur(""); setConfirmation(c); };

  const rapide = (icone: NomIcone, nom: string, faire: () => void, plus?: { actif?: boolean; titre?: string; sortie?: boolean }) => (
    <button type="button" disabled={occupe} onClick={faire} aria-pressed={plus?.actif} aria-label={plus?.titre} data-sortie={plus?.sortie || undefined}>
      <Icone nom={icone} taille={20} />{nom}
    </button>
  );
  const ligne = (icone: NomIcone, nom: string, faire: () => void, plus?: { danger?: boolean; aide?: string; section?: "salons" | "moderation" }) => (
    <button type="button" className="sion-membre-ligne" disabled={occupe} onClick={faire} data-danger={plus?.danger || undefined}
      aria-expanded={plus?.section ? ouvert === plus.section : undefined}>
      <Icone nom={icone} taille={20} />
      <span>{nom}{plus?.aide && <small>{plus.aide}</small>}</span>
      {plus?.section && <Icone nom="chevron" taille={18} />}
    </button>
  );
  const deplier = (section: "salons" | "moderation") => () => setOuvert((o) => (o === section ? null : section));

  const nomRole = { admin: t("contextMenu.roleAdmin"), moderator: t("contextMenu.roleModerator"), user: t("contextMenu.roleUser") };
  const moderation = peutModerer || peutChangerRole || (adminServeur && suspendu !== null);

  const carte = (
    <>
      <div className="sion-membre-bandeau" data-image={!!banniere || undefined}>
        {banniere && <img src={banniere} alt="" onError={() => setBanniere(null)} />}
      </div>
      <div className="sion-membre-entete">
        <span className="sion-membre-photo">
          <UserAvatar name={userName} size="md" speaking={false} avatarUrl={membre?.avatarUrl ?? avatarUrl} presence={enLigne ? "online" : undefined} presenceLabel={enLigne ? t("members.groups.online") : undefined} />
        </span>
        <span className="sion-membre-role" data-role={role}>{nomRole[role]}</span>
      </div>
      <div className="sion-membre-noms">
        <h2>{userName}</h2>
        <IdentifiantCopiable id={personne} />
        {(salonVocal || version) && (
          <div className="sion-membre-puces">
            {salonVocal && (
              <span>
                {pair?.connectionQuality && pair.connectionQuality !== "unknown"
                  ? <SignalBarsIcon quality={pair.connectionQuality} size={14} />
                  : <Icone nom="casque" taille={14} />}
                {t("members.groups.voice")}
              </span>
            )}
            {version && (
              <span data-version-client>
                <Icone nom="ecran" taille={14} />
                {`Sion ${version.version}${version.os && version.os !== "?" ? ` · ${version.os}` : ""}`}
              </span>
            )}
          </div>
        )}
      </div>

      {!estMoi && (
        <div className="sion-membre-rapides">
          {rapide("message", t("contextMenu.message"), () => void ecrire())}
          {rapide("eclair", "Poke", () => void poke())}
          {rapide(coupe ? "muet" : "son", t(coupe ? "contextMenu.unmute" : "contextMenu.mute"),
            () => reglerVolume(personne, { volume, coupe: !coupe }),
            { actif: coupe, titre: t(coupe ? "contextMenu.unmuteForMe" : "contextMenu.muteForMe") })}
          {moteurRust() && rapide("oeilBarre", t(ignore ? "contextMenu.ignored" : "contextMenu.ignore"), () => void basculerIgnore(),
            { actif: ignore, titre: t(ignore ? "contextMenu.unignore" : "contextMenu.ignore") })}
          {peutSortir && rapide("sortie", t("contextMenu.kickVoice"), () => demander("vocal"), { titre: t("contextMenu.kickTitle"), sortie: true })}
        </div>
      )}

      {/* Volume pour soi : en vocal, ou quand un réglage existe déjà. */}
      {!estMoi && (salonVocal || reglage) && (
        <div className="sion-membre-volume">
          <Icone nom="son" taille={18} />
          <input type="range" min={0} max={200} step={5} value={Math.round(volume * 100)} disabled={coupe} aria-label={t("contextMenu.volume")}
            onChange={(e) => reglerVolume(personne, { volume: Number(e.target.value) / 100, coupe: false })}
            onDoubleClick={() => reglerVolume(personne, { volume: 1, coupe: false })} />
          <span>{coupe ? t("contextMenu.mutedForMe") : `${Math.round(volume * 100)} %`}</span>
        </div>
      )}

      {(salonsEnCommun.length > 0 || moderation) && (
        <div className="sion-membre-lignes">
          {salonsEnCommun.length > 0 && ligne("diese", t("contextMenu.mutualRooms", { count: salonsEnCommun.length }), deplier("salons"), { section: "salons" })}
          {ouvert === "salons" && (
            <div className="sion-membre-salons">
              {salonsEnCommun.map((c) => (
                <button key={c.id} type="button" onClick={() => { ouvrirSalon(c.id, c.hasVoice); onClose(); }}>{c.hasVoice ? "🔊" : "#"} {c.name}</button>
              ))}
            </div>
          )}
          {moderation && ligne("bouclier", t("contextMenu.moderation"), deplier("moderation"), { section: "moderation" })}
          {moderation && ouvert === "moderation" && (
            <div className="sion-membre-moderation">
              {peutModerer && ligne("exclure", t("contextMenu.kickRoom"), () => demander("expulser"))}
              {peutModerer && ligne("interdit", t("contextMenu.ban"), () => demander("bannir"), { danger: true })}
              {peutChangerRole && (
                <fieldset className="sion-membre-role-choix">
                  <legend>{t("contextMenu.changeRole")}</legend>
                  <div>
                    {(["user", "moderator"] as const).map((r) => (
                      <button key={r} type="button" aria-pressed={role === r} disabled={occupe || role === r}
                        onClick={() => void agir(() => matrixService.setUserPowerLevel(cible, personne, r === "moderator" ? 50 : 0))}>
                        {nomRole[r]}
                      </button>
                    ))}
                  </div>
                </fieldset>
              )}
              {adminServeur && suspendu !== null && (suspendu
                ? ligne("pause", t("contextMenu.unsuspend"), () => void agir(() => suspendUser(personne, false)), { aide: t("contextMenu.suspendHint") })
                : ligne("pause", t("contextMenu.suspend"), () => demander("suspendre"), { danger: true, aide: t("contextMenu.suspendHint") }))}
            </div>
          )}
        </div>
      )}
    </>
  );

  return createPortal(
    // Ouverte par un appui long : le doigt relevé ne doit pas la refermer.
    <div className="sion-membre-voile" data-overlay onClick={(e) => { if (e.target === e.currentTarget && !ouvertALInstant()) onClose(); }}>
      <section ref={feuille} tabIndex={-1} className="sion-membre-feuille" role="dialog" aria-modal="true" aria-label={userName} style={{ outline: "none" }}>
        {demande ? (
          <div className="sion-membre-confirmation">
            <h2>{t(CONFIRMATIONS[demande].titre)}</h2>
            <p>{t(CONFIRMATIONS[demande].texte, { name: userName })}</p>
            {demande !== "suspendre" && (
              <input value={raison} onChange={(e) => setRaison(e.target.value)} enterKeyHint="done"
                aria-label={t("contextMenu.reason")} placeholder={t("contextMenu.reason")} />
            )}
            <div>
              <button type="button" onClick={() => setConfirmation(null)}>{t("auth.cancel")}</button>
              <button type="button" data-danger disabled={occupe} onClick={() => void confirmer()}>{t(CONFIRMATIONS[demande].bouton)}</button>
            </div>
          </div>
        ) : carte}
        {erreur && <p role="alert" className="sion-membre-erreur">{erreur}</p>}
      </section>
    </div>,
    document.body,
  );
}
