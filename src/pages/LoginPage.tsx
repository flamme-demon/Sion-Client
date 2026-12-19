import { useState, useEffect, useCallback, useRef } from "react";
import { useTranslation } from "react-i18next";
import i18n from "../i18n";
import { useAuthStore } from "../stores/useAuthStore";
import { useMatrixStore } from "../stores/useMatrixStore";
import { useSettingsStore } from "../stores/useSettingsStore";
import { EyeIcon, EyeOffIcon } from "../components/icons";
import { moteurRust } from "../services/moteur";
import { lireConnexionQr, type ConnexionQr } from "../services/connexionQr";
import { ScannerQr, type QrLu } from "../components/qr/ScannerQr";
import { SUR_ANDROID } from "../utils/plateforme";
import { terminerDemarrage } from "../services/demarrage";
import { jetonInscriptionValide, type Invitation } from "../services/matrixCore";
import { lireTexteInvitation, ouvrirEspaceInvitation, retenirEspaceInvitation, useInvitationStore } from "../services/invitationEntrante";

/** `https://sionchat.fr/` → `sionchat.fr` : le nom que porte une invitation. */
const nomServeur = (adresse: string) => adresse.trim().replace(/^https?:\/\//i, "").replace(/\/+$/, "").toLowerCase();

type AuthMode = "login" | "register";

export function LoginPage() {
  useEffect(terminerDemarrage, []);
  const { t } = useTranslation();
  const { login, loginJeton, register, isLoading, error, clearError, fetchRegistrationFlows, registrationFlows, inscription, isLoadingFlows, keyringUnavailable, restoreSession } = useAuthStore();
  // Mobile sign-in using a QR code displayed by another device.
  const [scanConnexion, setScanConnexion] = useState(false);
  const [connexionQr, setConnexionQr] = useState<ConnexionQr | null>(null);
  const lireQrConnexion = ({ texte }: QrLu): string | null => {
    const lue = lireConnexionQr(texte);
    if (!lue) return t("qr.notLoginCode");
    setConnexionQr(lue);
    setHomeserver(lue.serveur);
    clearError();
    void loginJeton(lue.serveur, lue.jeton).catch(() => setConnexionQr(null));
    return null;
  };

  const [mode, setMode] = useState<AuthMode>("login");
  const [homeserver, setHomeserver] = useState(
    () => localStorage.getItem("sion_last_homeserver") || "https://",
  );
  const [username, setUsername] = useState(() => {
    const saved = localStorage.getItem("sion_last_username") || "";
    // Strip Matrix format (@user:server) to show just the username
    if (saved.startsWith("@") && saved.includes(":")) return saved.slice(1, saved.indexOf(":"));
    return saved;
  });
  const [password, setPassword] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [regToken, setRegToken] = useState("");
  const [captchaResponse, setCaptchaResponse] = useState("");
  const captchaRef = useRef<HTMLDivElement>(null);

  // Mode d'inscription : toutes les suites du serveur, même règle que
  // l'ordinateur (sion-matrix/src/inscription.rs).
  const requiredStages = inscription?.etapes ?? [];
  const regime = inscription?.regime;
  const unreachable = inscription !== null && !inscription.joignable;
  const needsToken = regime === "jeton";
  const needsCaptcha = requiredStages.includes("m.login.recaptcha");
  const isDisabled = inscription !== null && (unreachable || regime === "fermee" || regime === "nonPrise");
  const captchaSiteKey = (registrationFlows?.params as Record<string, Record<string, string>>)?.["m.login.recaptcha"]?.public_key;

  // Invitation à créer un compte : lien ouvert par Android, QR code scanné ou
  // lien collé dans le champ du token. Elle vaut tant que le serveur saisi
  // est le sien.
  const [invitation, setInvitation] = useState<Invitation | null>(null);
  const [scanInvitation, setScanInvitation] = useState(false);
  const [invitationErreur, setInvitationErreur] = useState<string | null>(null);
  // Échéance jugée à la réception : la page ne reste pas ouverte des jours.
  const [invitationEchue, setInvitationEchue] = useState(false);
  const invitationActive = invitation && nomServeur(homeserver) === invitation.serveur ? invitation : null;
  const invitationUsee = !!invitationActive && (invitationEchue || (regime === "fermee" && !unreachable));
  const appliquerInvitation = useCallback((lue: Invitation) => {
    setMode("register");
    setHomeserver(`https://${lue.serveur}`);
    setRegToken(lue.jeton);
    setInvitation(lue);
    setInvitationEchue(!!lue.expire && lue.expire * 1000 <= Date.now());
    setInvitationErreur(null);
    clearError();
  }, [clearError]);
  // Invitations ouvertes par Android, reçues avant ou pendant l'affichage.
  useEffect(() => {
    const prendre = (lue: Invitation | null) => {
      if (!lue) return;
      useInvitationStore.getState().oublier();
      appliquerInvitation(lue);
    };
    queueMicrotask(() => prendre(useInvitationStore.getState().invitation));
    return useInvitationStore.subscribe((etat) => prendre(etat.invitation));
  }, [appliquerInvitation]);
  const lireQrInvitation = async ({ texte }: QrLu): Promise<string | null> => {
    const lue = await lireTexteInvitation(texte);
    if (!lue) return t("auth.notInvitationCode");
    appliquerInvitation(lue);
    return null;
  };
  // Un lien entier collé dans le champ du token remplit le serveur aussi.
  const changerToken = (valeur: string) => {
    setRegToken(valeur);
    setInvitationErreur(null);
    if (!/inscription/i.test(valeur)) return;
    void lireTexteInvitation(valeur).then((lue) => { if (lue) appliquerInvitation(lue); });
  };
  const dateInvitation = invitationActive?.expire
    ? new Date(invitationActive.expire * 1000).toLocaleDateString(i18n.language, { day: "numeric", month: "long" })
    : null;

  // Fetch flows when switching to register mode or changing homeserver
  const fetchFlowsDebounceRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const fetchFlows = useCallback(() => {
    if (mode !== "register") return;
    const hs = homeserver.trim();
    if (!hs || hs === "https://" || !hs.startsWith("http")) return;

    clearTimeout(fetchFlowsDebounceRef.current);
    fetchFlowsDebounceRef.current = setTimeout(() => {
      fetchRegistrationFlows(hs);
    }, 500);
  }, [mode, homeserver, fetchRegistrationFlows]);

  useEffect(() => {
    fetchFlows();
    return () => clearTimeout(fetchFlowsDebounceRef.current);
  }, [fetchFlows]);

  // Load reCAPTCHA script when needed
  useEffect(() => {
    if (!needsCaptcha || !captchaSiteKey) return;
    if (document.getElementById("recaptcha-script")) return;

    const script = document.createElement("script");
    script.id = "recaptcha-script";
    script.src = "https://www.google.com/recaptcha/api.js";
    script.async = true;
    script.defer = true;
    document.head.appendChild(script);

    script.onload = () => {
      if (captchaRef.current && (window as unknown as Record<string, unknown>).grecaptcha) {
        const grecaptcha = (window as unknown as Record<string, { render: (el: HTMLElement, opts: Record<string, unknown>) => void }>).grecaptcha;
        grecaptcha.render(captchaRef.current, {
          sitekey: captchaSiteKey,
          callback: (response: string) => setCaptchaResponse(response),
          theme: "dark",
        });
      }
    };
  }, [needsCaptcha, captchaSiteKey]);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    clearError();
    try {
      if (mode === "register") {
        // Le token est vérifié avant de créer le compte (comme l'ordinateur).
        if (needsToken && moteurRust()) {
          const valable = await jetonInscriptionValide(homeserver, regToken.trim()).catch(() => null);
          if (valable === false) {
            setInvitationErreur(invitationActive ? t("auth.invitationSpent") : t("auth.errorInvalidToken"));
            return;
          }
        }
        await register(
          homeserver, username, password,
          displayName || undefined,
          needsToken ? regToken.trim() : undefined,
          needsCaptcha ? captchaResponse : undefined,
        );
        const compte = useAuthStore.getState();
        retenirEspaceInvitation(invitationActive, compte.credentials?.userId);
        // Serveur sans validation déjà synchronisé : l'espace s'ouvre tout de suite.
        if (compte.credentials && !compte.isSuspended && useMatrixStore.getState().connectionStatus === "connected") {
          void ouvrirEspaceInvitation(compte.credentials.userId);
        }
      } else {
        await login(homeserver, username, password);
      }
    } catch {
      // Error is already set in the store
    }
  };

  const switchMode = (newMode: AuthMode) => {
    setMode(newMode);
    clearError();
  };

  const styles = {
    container: {
      display: "flex",
      alignItems: "center",
      justifyContent: "center",
      minHeight: "100dvh",
      width: "100%",
      background: "var(--color-surface)",
      fontFamily: "inherit",
      padding: "16px",
    } as React.CSSProperties,
    card: {
      width: "100%",
      maxWidth: 420,
      background: "var(--color-surface-container-low)",
      borderRadius: 28,
      padding: "40px 24px 32px 24px",
      boxShadow: "0 2px 16px rgba(0,0,0,0.18)",
    } as React.CSSProperties,
    logo: {
      textAlign: "center" as const,
      marginBottom: 32,
    },
    logoImage: {
      display: "block",
      width: "min(100%, 300px)",
      height: "auto",
      margin: "0 auto",
    },
    logoSub: {
      fontSize: 13,
      color: "var(--color-on-surface-variant)",
      marginTop: 4,
    },
    segmented: {
      display: "flex",
      gap: 0,
      marginBottom: 24,
      borderRadius: 20,
      background: "var(--color-surface-container)",
      padding: 4,
    },
    segmentBtn: (active: boolean) => ({
      flex: 1,
      padding: "10px 0",
      border: "none",
      cursor: "pointer",
      borderRadius: 16,
      fontSize: 14,
      fontWeight: 600,
      fontFamily: "inherit",
      transition: "all 200ms",
      background: active ? "var(--color-secondary-container)" : "transparent",
      color: active ? "var(--color-on-secondary-container)" : "var(--color-on-surface-variant)",
    }) as React.CSSProperties,
    fieldGroup: {
      marginBottom: 16,
    },
    label: {
      display: "block",
      fontSize: 12,
      fontWeight: 500,
      color: "var(--color-on-surface-variant)",
      marginBottom: 6,
      paddingLeft: 4,
    },
    input: {
      width: "100%",
      padding: "14px 16px",
      border: "none",
      outline: "none",
      fontSize: 14,
      fontFamily: "inherit",
      color: "var(--color-on-surface)",
      background: "var(--color-surface-container-high)",
      borderRadius: "12px 12px 4px 4px",
      boxSizing: "border-box" as const,
      transition: "background 200ms",
    } as React.CSSProperties,
    inputPassword: {
      width: "100%",
      padding: "14px 48px 14px 16px",
      border: "none",
      outline: "none",
      fontSize: 14,
      fontFamily: "inherit",
      color: "var(--color-on-surface)",
      background: "var(--color-surface-container-high)",
      borderRadius: "12px 12px 4px 4px",
      boxSizing: "border-box" as const,
    } as React.CSSProperties,
    passwordWrap: {
      position: "relative" as const,
    },
    eyeBtn: {
      position: "absolute" as const,
      right: 8,
      top: "50%",
      transform: "translateY(-50%)",
      background: "transparent",
      border: "none",
      cursor: "pointer",
      padding: 8,
      borderRadius: 12,
      display: "flex",
      color: "var(--color-on-surface-variant)",
    },
    submitBtn: {
      width: "100%",
      padding: "16px 0",
      border: "none",
      cursor: "pointer",
      borderRadius: 28,
      fontSize: 15,
      fontWeight: 600,
      fontFamily: "inherit",
      background: "var(--color-primary)",
      color: "var(--color-on-primary)",
      marginTop: 8,
      transition: "opacity 200ms",
      opacity: isLoading ? 0.7 : 1,
    } as React.CSSProperties,
    noticeBox: {
      background: "var(--color-primary-container)",
      color: "var(--color-on-primary-container)",
      borderRadius: 16,
      padding: "12px 16px",
      fontSize: 13,
      lineHeight: 1.45,
      marginBottom: 16,
    },
    errorBox: {
      background: "var(--color-error-container)",
      color: "var(--color-on-error-container)",
      borderRadius: 16,
      padding: "12px 16px",
      fontSize: 13,
      marginBottom: 16,
    },
    spinner: {
      display: "inline-block",
      width: 18,
      height: 18,
      border: "2px solid var(--color-on-primary)",
      borderTopColor: "transparent",
      borderRadius: "50%",
      animation: "spin 0.6s linear infinite",
      verticalAlign: "middle",
      marginRight: 8,
    },
  };

  return (
    <div style={styles.container}>
      <style>{`
        @keyframes spin { to { transform: rotate(360deg); } }
        input::placeholder { color: var(--color-outline); }
      `}</style>
      <div style={styles.card}>
        <div style={{ display: 'flex', justifyContent: 'flex-end', marginBottom: -8 }}>
          <select
            value={useSettingsStore.getState().language || i18n.language?.slice(0, 2)}
            onChange={(e) => { useSettingsStore.getState().setLanguage(e.target.value); }}
            style={{ border: 'none', color: 'var(--color-on-surface-variant)', fontSize: 12, cursor: 'pointer', fontFamily: 'inherit' }}
          >
            <option value="">AUTO</option>
            <option value="fr">FR</option>
            <option value="en">EN</option>
          </select>
        </div>
        <div style={styles.logo}>
          <img src="/branding/logo-texte.webp" alt="Sion" width="720" height="240" style={styles.logoImage} />
          <div style={styles.logoSub}>{t("app.subtitle")}</div>
        </div>

        <div style={styles.segmented}>
          <button style={styles.segmentBtn(mode === "login")} onClick={() => switchMode("login")}>
            {t("auth.login")}
          </button>
          <button style={styles.segmentBtn(mode === "register")} onClick={() => switchMode("register")}>
            {t("auth.register")}
          </button>
        </div>

        {connexionQr && isLoading && (
          <div style={styles.noticeBox}>{t("qr.loggingInAs", { user: connexionQr.utilisateur })}</div>
        )}
        {SUR_ANDROID && moteurRust() && mode === "login" && (
          <>
            <button
              type="button"
              style={{ ...styles.submitBtn, marginTop: 0, marginBottom: 8 }}
              disabled={isLoading}
              onClick={() => { clearError(); setScanConnexion(true); }}
            >
              {t("qr.scanLogin")}
            </button>
            <div style={{ fontSize: 12, lineHeight: 1.45, color: "var(--color-on-surface-variant)", textAlign: "center", marginBottom: 20 }}>
              {t("qr.scanLoginHint")}
            </div>
          </>
        )}
        {scanInvitation && (
          <ScannerQr
            titre={t("auth.scanInvitation")}
            aide={t("auth.scanInvitationHelp")}
            onLu={lireQrInvitation}
            onFermer={() => setScanInvitation(false)}
          />
        )}
        {scanConnexion && (
          <ScannerQr
            titre={t("qr.scanLogin")}
            aide={t("qr.scanLoginHelp")}
            onLu={lireQrConnexion}
            onFermer={() => setScanConnexion(false)}
          />
        )}
        {error && <div style={styles.errorBox}>{error}</div>}
        {keyringUnavailable && (
          <button type="button" style={{ ...styles.submitBtn, marginBottom: 16, opacity: isLoading ? 0.6 : 1 }} disabled={isLoading} onClick={() => void restoreSession()}>
            {t("auth.retryKeyring")}
          </button>
        )}

        <form onSubmit={handleSubmit} autoComplete={SUR_ANDROID ? "on" : "off"}>
          <div style={styles.fieldGroup}>
            <label style={styles.label}>{t("auth.homeserver")}</label>
            <input
              style={styles.input}
              type="url"
              value={homeserver}
              onChange={(e) => setHomeserver(e.target.value)}
              placeholder="https://zion.matrix.org"
              required
            />
          </div>

          <div style={styles.fieldGroup}>
            <label style={styles.label}>{t("auth.username")}</label>
            <input
              style={styles.input}
              type="text"
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              placeholder="neo"
              required
              // Le clavier du téléphone mettrait une majuscule que le serveur refuse.
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
              // Use standard field metadata for Android password-manager autofill.
              autoComplete={SUR_ANDROID ? "username" : "off"}
              name={SUR_ANDROID ? "username" : "sion-identity"}
            />
          </div>

          <div style={styles.fieldGroup}>
            <label style={styles.label}>{t("auth.password")}</label>
            <div style={styles.passwordWrap}>
              <input
                style={{
                  ...styles.inputPassword,
                  ...(!showPassword && !SUR_ANDROID ? { WebkitTextSecurity: 'disc' as never } : {}),
                }}
                // Android autofill requires a real password input, not masked text.
                type={SUR_ANDROID && !showPassword ? "password" : "text"}
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                required
                autoComplete={SUR_ANDROID ? "current-password" : "off"}
                name={SUR_ANDROID ? "password" : "sion-key"}
              />
              <button type="button" style={styles.eyeBtn} onClick={() => setShowPassword(!showPassword)}>
                {showPassword ? <EyeOffIcon /> : <EyeIcon />}
              </button>
            </div>
          </div>

          {mode === "register" && (
            <>
              <div style={styles.fieldGroup}>
                <label style={styles.label}>{t("auth.displayName")}</label>
                <input
                  style={styles.input}
                  type="text"
                  value={displayName}
                  onChange={(e) => setDisplayName(e.target.value)}
                  placeholder="Trinity"
                />
              </div>

              {isLoadingFlows && (
                <div style={{ ...styles.fieldGroup, color: "var(--color-on-surface-variant)", fontSize: 13 }}>
                  {t("auth.detectingFlows")}
                </div>
              )}

              {invitationActive && !invitationUsee && (
                <div style={styles.noticeBox}>
                  {dateInvitation
                    ? t("auth.invitationUntil", { server: invitationActive.serveur, date: dateInvitation })
                    : t("auth.invitationOnce", { server: invitationActive.serveur })}
                </div>
              )}

              {invitationUsee ? (
                <div style={styles.errorBox}>
                  <strong>{t("auth.invitationSpent")}</strong>
                  <div>{t("auth.invitationSpentHint", { server: invitationActive?.serveur ?? "" })}</div>
                </div>
              ) : isDisabled && (
                <div style={styles.errorBox}>
                  {unreachable
                    ? t("auth.errorServerUnreachable")
                    : regime === "nonPrise"
                      ? t("auth.registrationUnsupported")
                      : t("auth.errorRegistrationDisabled")}
                </div>
              )}

              {needsToken && !invitationUsee && (
                <div style={styles.fieldGroup}>
                  <label style={styles.label}>{t("auth.registrationToken")}</label>
                  <input
                    style={styles.input}
                    type="text"
                    value={regToken}
                    onChange={(e) => changerToken(e.target.value)}
                    placeholder={t("auth.registrationTokenOrLink")}
                    autoCapitalize="off"
                    autoCorrect="off"
                    spellCheck={false}
                    required
                  />
                  {!invitationActive && (
                    <div style={{ fontSize: 12, lineHeight: 1.45, color: "var(--color-on-surface-variant)", margin: "8px 4px 0" }}>
                      {t("auth.invitationNeeded")}
                    </div>
                  )}
                  {SUR_ANDROID && moteurRust() && !invitationActive && (
                    <button
                      type="button"
                      style={{ ...styles.submitBtn, marginTop: 12, background: "var(--color-secondary-container)", color: "var(--color-on-secondary-container)" }}
                      onClick={() => { clearError(); setScanInvitation(true); }}
                    >
                      {t("auth.scanInvitation")}
                    </button>
                  )}
                </div>
              )}

              {invitationErreur && <div style={styles.errorBox}>{invitationErreur}</div>}

              {needsCaptcha && captchaSiteKey && (
                <div style={{ ...styles.fieldGroup, display: "flex", justifyContent: "center" }}>
                  <div ref={captchaRef} />
                </div>
              )}
            </>
          )}

          <button
            type="submit"
            style={styles.submitBtn}
            disabled={isLoading || (mode === "register" && (isDisabled || invitationUsee || isLoadingFlows))}
          >
            {isLoading && <span style={styles.spinner} />}
            {isLoading
              ? mode === "register"
                ? t("auth.registering")
                : t("auth.loggingIn")
              : mode === "register"
                ? t("auth.registerButton")
                : t("auth.loginButton")}
          </button>
        </form>
      </div>
    </div>
  );
}
