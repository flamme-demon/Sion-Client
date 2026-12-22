import { useTranslation } from "react-i18next";
import { useRef, useState, useEffect } from "react";
import { useAuthStore } from "../../stores/useAuthStore";
import { useAppStore } from "../../stores/useAppStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import * as matrixService from "../../services/matrixService";
import { CarteMonProfil } from "./CarteMonProfil";
import { LigneCompte } from "./LigneCompte";
import { ArrowLeftIcon, PhoneIcon } from "../icons";
import { useIsMobile } from "../../hooks/useIsMobile";
import { SIDEBAR_RAIL_WIDTH } from "../../stores/useLayoutStore";
import { Deconnexion, Ignores, SuppressionCompte } from "./SectionsCompteRust";
import { moteurRust } from "../../services/moteur";
import { SUR_ANDROID } from "../../utils/plateforme";
import { ConnexionTelephoneModal } from "../qr/ConnexionTelephoneModal";
import { ConnecterOrdinateur } from "../qr/ConnecterOrdinateur";
import { Icone, ReglesMotDePasse } from "../entree/pieces";
import { usePageCompte } from "../../hooks/usePageCompte";
import { codeErreur, motDePasseAccepte, phraseErreur, POLITIQUE_SION } from "../../services/entree";
import { politiqueMotDePasse } from "../../services/matrixCore";
import "./AccountPopover.css";

export function AccountPopover({ compact = false }: { compact?: boolean }) {
  const { t } = useTranslation();
  const credentials = useAuthStore((s) => s.credentials);
  const updateCredentials = useAuthStore((s) => s.updateCredentials);
  const showAccountPanel = useAppStore((s) => s.showAccountPanel);
  const toggleAccountPanel = useAppStore((s) => s.toggleAccountPanel);

  const [displayName, setDisplayName] = useState(credentials?.displayName || "");
  const [savingProfile, setSavingProfile] = useState(false);
  const [profileMsg, setProfileMsg] = useState<{ type: "success" | "error"; text: string } | null>(null);
  const [showPasswordForm, setShowPasswordForm] = useState(false);
  const [currentPassword, setCurrentPassword] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [savingPassword, setSavingPassword] = useState(false);
  const [passwordMsg, setPasswordMsg] = useState<{ type: "success" | "error"; text: string } | null>(null);
  const [regenerating, setRegenerating] = useState(false);
  const [regenerateError, setRegenerateError] = useState<string | null>(null);
  const [confirmRegenerate, setConfirmRegenerate] = useState(false);
  const [showSessions, setShowSessions] = useState(false);
  const [sessions, setSessions] = useState<{ device_id: string; display_name?: string; last_seen_ts?: number; last_seen_ip?: string }[]>([]);
  const [loadingSessions, setLoadingSessions] = useState(false);
  const [deletingSessionId, setDeletingSessionId] = useState<string | null>(null);
  const [deletePasswordFor, setDeletePasswordFor] = useState<string | null>(null);
  const [deletePassword, setDeletePassword] = useState("");
  const [sessionMsg, setSessionMsg] = useState<{ type: "success" | "error"; text: string } | null>(null);
  const [connexionTelephone, setConnexionTelephone] = useState(false);
  const [connexionOrdinateur, setConnexionOrdinateur] = useState(false);
  const [politique, setPolitique] = useState(POLITIQUE_SION);
  const ouvrirPage = usePageCompte();
  const needsVerification = useMatrixStore((s) => s.needsVerification);
  const popoverRef = useRef<HTMLDivElement>(null);

  const isMobile = useIsMobile();
  const nameChanged = !!displayName.trim() && displayName.trim() !== (credentials?.displayName || "");

  // Reset state when opening
  useEffect(() => {
    if (showAccountPanel) {
      setDisplayName(credentials?.displayName || "");
      setProfileMsg(null);
      setPasswordMsg(null);
      setShowPasswordForm(false);
      setCurrentPassword("");
      setNewPassword("");
      setShowSessions(false);
      setSessionMsg(null);
    }
  }, [showAccountPanel, credentials?.displayName]);

  // Moteur Rust : pas de client JS, l'appareil est celui de la session. Sans
  // cela, l'appareil courant n'était pas reconnu — ni marqué, ni protégé :
  // on pouvait le supprimer soi-même (2.0 beta 2).
  const currentDeviceId = credentials?.deviceId || matrixService.getMatrixClient()?.getDeviceId();

  const loadSessions = async () => {
    setLoadingSessions(true);
    setSessionMsg(null);
    try {
      const result = await matrixService.getDevices();
      // Cet appareil d'abord ; le tri garde l'ordre du serveur pour les autres.
      setSessions([...(result.devices || [])].sort((a, b) => Number(b.device_id === currentDeviceId) - Number(a.device_id === currentDeviceId)));
    } catch {
      setSessionMsg({ type: "error", text: t("settings.errorDeleteSession") });
    } finally {
      setLoadingSessions(false);
    }
  };

  const handleDeleteSession = async (deviceId: string) => {
    if (!deletePassword || deletingSessionId) return;
    setDeletingSessionId(deviceId);
    setSessionMsg(null);
    try {
      await matrixService.deleteDevice(deviceId, deletePassword);
      setSessionMsg({ type: "success", text: t("settings.sessionDeleted") });
      setDeletePasswordFor(null);
      setDeletePassword("");
      await loadSessions();
    } catch {
      setSessionMsg({ type: "error", text: t("settings.errorDeleteSession") });
    } finally {
      setDeletingSessionId(null);
    }
  };

  // Close on click outside
  useEffect(() => {
    if (!showAccountPanel) return;
    function handleClick(e: MouseEvent) {
      const target = e.target as Element | null;
      // Le recadreur est rendu en `fixed`, à côté du panneau et non dedans :
      // `contains` le voyait donc comme l'extérieur, et le moindre clic à
      // l'intérieur — « Utiliser » compris — refermait le panneau. Sur
      // « Utiliser » le mal était double, la fermeture devançant le rendu
      // asynchrone du recadrage, qui n'était jamais appliqué.
      if (target?.closest?.("[data-overlay]")) return;
      if (popoverRef.current && !popoverRef.current.contains(target as Node)) {
        toggleAccountPanel();
      }
    }
    document.addEventListener("mousedown", handleClick);
    return () => document.removeEventListener("mousedown", handleClick);
  }, [showAccountPanel, toggleAccountPanel]);

  if (!showAccountPanel) return null;

  const handleSaveDisplayName = async () => {
    if (!nameChanged || savingProfile) return;
    setSavingProfile(true);
    setProfileMsg(null);
    try {
      await matrixService.setDisplayName(displayName.trim());
      updateCredentials({ displayName: displayName.trim() });
      setProfileMsg({ type: "success", text: t("settings.profileSaved") });
    } catch {
      setProfileMsg({ type: "error", text: t("settings.errorProfile") });
    } finally {
      setSavingProfile(false);
    }
  };

  const handleChangePassword = async () => {
    if (!currentPassword || !motDePasseAccepte(politique, newPassword) || savingPassword) return;
    setSavingPassword(true);
    setPasswordMsg(null);
    try {
      await matrixService.changePassword(currentPassword, newPassword);
      setPasswordMsg({ type: "success", text: t("settings.passwordChanged") });
      setCurrentPassword("");
      setNewPassword("");
      setShowPasswordForm(false);
    } catch (e) {
      // Règle du serveur en clair ; sinon, c'est le mot de passe actuel.
      const regle = /^M_(PASSWORD_|WEAK_PASSWORD)/.test(codeErreur(e) ?? "") ? phraseErreur(e, "", false) : null;
      setPasswordMsg({ type: "error", text: regle ?? t("settings.errorPassword") });
    } finally {
      setSavingPassword(false);
    }
  };

  const basculerMotDePasse = async () => {
    setPasswordMsg(null);
    if (ouvrirPage) {
      await ouvrirPage("profil")
        .then(() => setPasswordMsg({ type: "success", text: t("entry.accountPageOpened") }))
        .catch(() => setPasswordMsg({ type: "error", text: t("settings.errorPassword") }));
      return;
    }
    setShowPasswordForm(!showPasswordForm);
    if (!showPasswordForm && moteurRust()) await politiqueMotDePasse().then(setPolitique).catch(() => {});
  };

  const demanderSuppression = async (deviceId: string) => {
    setSessionMsg(null);
    if (!ouvrirPage) {
      setDeletePasswordFor(deviceId);
      setDeletePassword("");
      return;
    }
    await ouvrirPage("supprimerAppareil", deviceId)
      .then(() => setSessionMsg({ type: "success", text: t("entry.accountPageOpened") }))
      .catch(() => setSessionMsg({ type: "error", text: t("settings.errorDeleteSession") }));
  };

  const inputStyle: React.CSSProperties = {
    width: '100%',
    padding: '8px 12px',
    borderRadius: 12,
    border: '1px solid var(--color-outline-variant)',
    background: 'var(--color-surface-container-high)',
    color: 'var(--color-on-surface)',
    fontSize: 13,
    fontFamily: 'inherit',
    outline: 'none',
    boxSizing: 'border-box',
  };

  return (
    <div
      ref={popoverRef}
      style={isMobile ? {
        position: 'fixed',
        inset: 0,
        paddingTop: 'env(safe-area-inset-top, 0px)',
        overflowY: 'auto',
        background: 'var(--color-surface-container-low)',
        zIndex: 200,
        display: 'flex',
        flexDirection: 'column',
        gap: 12,
      } : compact ? {
        // Rail : le panneau s'ancre juste à droite du rail — calé sur la
        // largeur du rail il ferait 72px, inutilisable.
        position: 'fixed',
        left: SIDEBAR_RAIL_WIDTH + 8,
        bottom: 16,
        width: 320,
        maxHeight: 'calc(100dvh - 80px - env(safe-area-inset-top, 0px))',
        overflowY: 'auto',
        background: 'var(--color-surface-container)',
        borderRadius: 16,
        padding: 16,
        boxShadow: '0 8px 32px rgba(0,0,0,0.4)',
        zIndex: 100,
        display: 'flex',
        flexDirection: 'column',
        gap: 12,
      } : {
        position: 'absolute',
        bottom: '100%',
        left: 0,
        right: 0,
        marginBottom: 8,
        maxHeight: 'calc(100dvh - 80px - env(safe-area-inset-top, 0px))',
        overflowY: 'auto',
        background: 'var(--color-surface-container)',
        borderRadius: 16,
        padding: 16,
        boxShadow: '0 8px 32px rgba(0,0,0,0.4)',
        zIndex: 100,
        display: 'flex',
        flexDirection: 'column',
        gap: 12,
      }}
    >
      {/* Header */}
      <div style={{
        display: 'flex', alignItems: 'center', gap: 10,
        padding: isMobile ? '16px 16px 0' : 0,
      }}>
        {isMobile && (
          <button onClick={toggleAccountPanel} style={{ padding: 8, borderRadius: 12, border: 'none', cursor: 'pointer', background: 'transparent', color: 'var(--color-on-surface)', display: 'flex', alignItems: 'center' }}>
            <ArrowLeftIcon />
          </button>
        )}
        <div style={{ fontWeight: 600, fontSize: isMobile ? 16 : 12, color: 'var(--color-on-surface)', textTransform: isMobile ? 'none' as const : 'uppercase' as const, letterSpacing: isMobile ? undefined : '0.05em' }}>
          {t("settings.account")}
        </div>
      </div>
      {isMobile && <div style={{ padding: '0 16px' }}><div style={{ height: 1, background: 'var(--color-outline-variant)' }} /></div>}
      {/* Content wrapper for mobile padding */}
      <div style={{ padding: isMobile ? '0 16px 16px' : 0, display: 'flex', flexDirection: 'column', gap: 12 }}>

      {moteurRust() && !SUR_ANDROID && (
        <button
          type="button"
          className="sion-account-phone"
          onClick={() => setConnexionTelephone(true)}
          aria-label={t("qr.connectPhoneTitle")}
          aria-describedby="sion-account-phone-hint"
        >
          <span className="sion-account-phone-icon" aria-hidden="true"><PhoneIcon size={26} /></span>
          <span className="sion-account-phone-content">
            <strong>{t("qr.phoneCardTitle")}</strong>
            <span id="sion-account-phone-hint" className="sion-account-phone-hint">{t("qr.phoneCardHint")}</span>
            <span className="sion-account-phone-action">
              {t("qr.phoneCardAction")}
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m9 5 7 7-7 7" /></svg>
            </span>
          </span>
        </button>
      )}
      {moteurRust() && SUR_ANDROID && (
        <button type="button" className="sion-account-phone" onClick={() => setConnexionOrdinateur(true)}>
          <span className="sion-account-phone-icon" aria-hidden="true"><Icone nom="qr" taille={26} /></span>
          <span className="sion-account-phone-content">
            <strong>{t("connectPc.row")}</strong>
            <span className="sion-account-phone-hint">{t("connectPc.rowText")}</span>
          </span>
        </button>
      )}
      {connexionOrdinateur && <ConnecterOrdinateur onFermer={() => setConnexionOrdinateur(false)} />}
      {connexionTelephone && (
        <ConnexionTelephoneModal
          onFermer={() => setConnexionTelephone(false)}
          onVerification={() => { setConnexionTelephone(false); toggleAccountPanel(); }}
        />
      )}

      <CarteMonProfil
        nom={displayName}
        onNom={(nom) => { setDisplayName(nom); setProfileMsg(null); }}
        apresNom={nameChanged && (
          <button type="button" className="sion-compte-enregistrer" onClick={handleSaveDisplayName} disabled={savingProfile}>
            {savingProfile ? t("settings.saving") : t("settings.saveProfile")}
          </button>
        )}
      />
      {profileMsg && (
        <div role="status" style={{ fontSize: 12, color: profileMsg.type === "success" ? 'var(--color-green)' : 'var(--color-error)' }}>
          {profileMsg.text}
        </div>
      )}

      <section className="sion-compte-groupe" aria-label={t("account.securitySection")}>
      <h2>{t("account.securitySection")}</h2>
      <div className="sion-compte-liste">
      <LigneCompte icone="cadenas" titre={t("account.password")} ouvert={showPasswordForm} onClick={() => void basculerMotDePasse()} />
      {showPasswordForm && (
        <div className="sion-compte-contenu">
          <input
            type="password"
            placeholder={t("settings.currentPassword")}
            value={currentPassword}
            onChange={(e) => setCurrentPassword(e.target.value)}
            style={inputStyle}
          />
          <input
            type="password"
            placeholder={t("settings.newPassword")}
            value={newPassword}
            onChange={(e) => setNewPassword(e.target.value)}
            style={inputStyle}
          />
          <ReglesMotDePasse politique={politique} motDePasse={newPassword} />
          <button
            onClick={handleChangePassword}
            disabled={savingPassword || !currentPassword || !motDePasseAccepte(politique, newPassword)}
            style={{
              padding: '8px 16px',
              borderRadius: 20,
              border: 'none',
              background: 'var(--color-primary)',
              color: 'var(--color-on-primary)',
              fontSize: 13,
              fontFamily: 'inherit',
              fontWeight: 600,
              cursor: (savingPassword || !currentPassword || !motDePasseAccepte(politique, newPassword)) ? 'default' : 'pointer',
              opacity: (savingPassword || !currentPassword || !motDePasseAccepte(politique, newPassword)) ? 0.5 : 1,
            }}
          >
            {savingPassword ? t("settings.saving") : t("settings.changePassword")}
          </button>
        </div>
      )}
      {/* Hors du formulaire, que la réussite referme. */}
      {passwordMsg && (
        <div role="status" className="sion-compte-note" style={{ color: passwordMsg.type === "success" ? 'var(--color-green)' : 'var(--color-error)' }}>
          {passwordMsg.text}
        </div>
      )}

      {/* Nouvelle clé : seulement depuis un appareil vérifié. */}
      {!needsVerification && (
        <LigneCompte icone="cle" titre={t("account.recoveryKey")} aide={t("account.recoveryShort")} ouvert={confirmRegenerate}
          onClick={() => { setConfirmRegenerate(!confirmRegenerate); setRegenerateError(null); }} />
      )}
      {!needsVerification && confirmRegenerate && (
        <div className="sion-compte-contenu">
          <div style={{ fontSize: 12, color: 'var(--color-error)', fontWeight: 600 }}>
            {t("auth.regenerateKeyWarningTitle")}
          </div>
          <div style={{ fontSize: 11, color: 'var(--color-on-surface-variant)', lineHeight: 1.5 }}>
            {t("auth.regenerateKeyWarning")}
          </div>
          <div style={{ display: 'flex', gap: 8 }}>
            <button
              onClick={() => { setConfirmRegenerate(false); }}
              style={{
                flex: 1,
                padding: '6px 12px',
                borderRadius: 20,
                border: '1px solid var(--color-outline-variant)',
                background: 'transparent',
                color: 'var(--color-on-surface)',
                fontSize: 12,
                fontFamily: 'inherit',
                cursor: 'pointer',
              }}
            >
              {t("auth.cancel")}
            </button>
            <button
              onClick={async () => {
                if (regenerating) return;
                setRegenerating(true);
                setRegenerateError(null);
                try {
                  const key = await matrixService.regenerateRecoveryKey();
                  useMatrixStore.setState({ bootstrapStep: "showRecoveryKey", generatedRecoveryKey: key });
                  setConfirmRegenerate(false);
                } catch (err) {
                  console.error("[Sion] Regenerate recovery key failed:", err);
                  setRegenerateError(t("auth.errorRegenerateKey"));
                } finally {
                  setRegenerating(false);
                }
              }}
              disabled={regenerating}
              style={{
                flex: 1,
                padding: '6px 12px',
                borderRadius: 20,
                border: 'none',
                background: 'var(--color-error)',
                color: 'var(--color-on-error)',
                fontSize: 12,
                fontFamily: 'inherit',
                fontWeight: 600,
                cursor: regenerating ? 'default' : 'pointer',
                opacity: regenerating ? 0.7 : 1,
              }}
            >
              {regenerating ? t("auth.regenerating") : t("auth.regenerateKeyConfirm")}
            </button>
          </div>
        </div>
      )}
      {regenerateError && (
        <div role="alert" className="sion-compte-note" style={{ color: 'var(--color-error)' }}>{regenerateError}</div>
      )}

      <LigneCompte icone="ecran" titre={t("account.devicesRow")} ouvert={showSessions} onClick={() => {
        const next = !showSessions;
        setShowSessions(next);
        setSessionMsg(null);
        setDeletePasswordFor(null);
        setDeletePassword("");
        if (next) loadSessions();
      }} />
      {showSessions && (
        <div className="sion-compte-contenu">
          {loadingSessions ? (
            <div style={{ fontSize: 12, color: 'var(--color-on-surface-variant)', textAlign: 'center', padding: 8 }}>
              {t("settings.loadingSessions")}
            </div>
          ) : (
            sessions.map((device) => {
              const isCurrent = device.device_id === currentDeviceId;
              const isDeleting = deletingSessionId === device.device_id;
              const showPasswordInput = deletePasswordFor === device.device_id;
              return (
                <div
                  key={device.device_id}
                  style={{
                    padding: '8px 10px',
                    borderRadius: 10,
                    background: 'var(--color-surface-container-high)',
                    border: isCurrent ? '1px solid var(--color-primary)' : '1px solid transparent',
                    display: 'flex',
                    flexDirection: 'column',
                    gap: 4,
                  }}
                >
                  <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
                    <div style={{ display: 'flex', alignItems: 'center', gap: 6, minWidth: 0 }}>
                      <span title={device.display_name || device.device_id} style={{ fontSize: 12, fontWeight: 500, color: 'var(--color-on-surface)', overflowWrap: 'anywhere' }}>
                        {device.display_name || device.device_id}
                      </span>
                      {isCurrent && (
                        <span style={{
                          fontSize: 9,
                          fontWeight: 600,
                          padding: '1px 6px',
                          borderRadius: 8,
                          background: 'var(--color-primary)',
                          color: 'var(--color-on-primary)',
                          whiteSpace: 'nowrap',
                        }}>
                          {t("settings.currentSession")}
                        </span>
                      )}
                    </div>
                    {!isCurrent && !showPasswordInput && (
                      <button
                        onClick={() => void demanderSuppression(device.device_id)}
                        title={t("settings.deleteSession")}
                        aria-label={t("settings.deleteSession")}
                        style={{
                          background: 'none',
                          border: 'none',
                          color: 'var(--color-error)',
                          cursor: 'pointer',
                          padding: '2px 4px',
                          fontSize: 14,
                          lineHeight: 1,
                          flexShrink: 0,
                        }}
                      >
                        🗑
                      </button>
                    )}
                  </div>
                  {device.last_seen_ts && (
                    <div style={{ fontSize: 10, color: 'var(--color-on-surface-variant)' }}>
                      {t("settings.lastSeen")}: {new Date(device.last_seen_ts).toLocaleString()}
                    </div>
                  )}
                  {showPasswordInput && (
                    <div style={{ display: 'flex', flexDirection: 'column', gap: 6, marginTop: 4 }}>
                      <div style={{ fontSize: 11, color: 'var(--color-on-surface-variant)' }}>
                        {t("settings.deleteSessionConfirm")}
                      </div>
                      <input
                        type="password"
                        placeholder={t("settings.deleteSessionPassword")}
                        value={deletePassword}
                        onChange={(e) => setDeletePassword(e.target.value)}
                        onKeyDown={(e) => { if (e.key === "Enter") handleDeleteSession(device.device_id); }}
                        style={{
                          width: '100%',
                          padding: '6px 10px',
                          borderRadius: 10,
                          border: '1px solid var(--color-outline-variant)',
                          background: 'var(--color-surface-container)',
                          color: 'var(--color-on-surface)',
                          fontSize: 12,
                          fontFamily: 'inherit',
                          outline: 'none',
                          boxSizing: 'border-box',
                        }}
                        autoFocus
                      />
                      <div style={{ display: 'flex', gap: 6 }}>
                        <button
                          onClick={() => { setDeletePasswordFor(null); setDeletePassword(""); }}
                          style={{
                            flex: 1,
                            padding: '5px 10px',
                            borderRadius: 16,
                            border: '1px solid var(--color-outline-variant)',
                            background: 'transparent',
                            color: 'var(--color-on-surface)',
                            fontSize: 11,
                            fontFamily: 'inherit',
                            cursor: 'pointer',
                          }}
                        >
                          {t("auth.cancel")}
                        </button>
                        <button
                          onClick={() => handleDeleteSession(device.device_id)}
                          disabled={!deletePassword || isDeleting}
                          style={{
                            flex: 1,
                            padding: '5px 10px',
                            borderRadius: 16,
                            border: 'none',
                            background: 'var(--color-error)',
                            color: 'var(--color-on-error)',
                            fontSize: 11,
                            fontFamily: 'inherit',
                            fontWeight: 600,
                            cursor: (!deletePassword || isDeleting) ? 'default' : 'pointer',
                            opacity: (!deletePassword || isDeleting) ? 0.5 : 1,
                          }}
                        >
                          {isDeleting ? t("settings.deletingSession") : t("settings.deleteSession")}
                        </button>
                      </div>
                    </div>
                  )}
                </div>
              );
            })
          )}
          {!loadingSessions && !sessionMsg && sessions.every((d) => d.device_id === currentDeviceId) && (
            <div style={{ fontSize: 12, color: 'var(--color-on-surface-variant)', textAlign: 'center', padding: 8 }}>
              {t("settings.noOtherSessions")}
            </div>
          )}
          {sessionMsg && (
            <div style={{
              fontSize: 11,
              color: sessionMsg.type === "success" ? 'var(--color-green)' : 'var(--color-error)',
            }}>
              {sessionMsg.text}
            </div>
          )}
        </div>
      )}
      {moteurRust() && <Ignores />}
      </div>
      </section>
      <div className="sion-compte-liste"><Deconnexion /></div>
      {moteurRust() && <SuppressionCompte />}
      </div>{/* end content wrapper */}
    </div>
  );
}
